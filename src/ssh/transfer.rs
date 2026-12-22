//! Each file is staged in its destination directory. An overwrite decision
//! belongs to exactly one attempt, never the rest of the batch or a retry.
mod verify;

use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use async_channel::{Receiver, Sender};
use russh_sftp::{
    client::{RawSftpSession, error::Error},
    protocol::{FileAttributes, OpenFlags, SftpHandle, StatusCode},
};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    task::spawn_blocking,
};

use super::FileError;

const CHUNK: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Upload,
    Download,
}

pub(crate) struct Batch {
    pub direction: Direction,
    pub local: PathBuf,
    pub remote: String,
    pub names: Vec<String>,
    /// A single, read-only check against the bytes sent on a previous attempt.
    pub verify: Option<[u8; 32]>,
}

#[derive(Debug)]
pub(crate) enum TransferEvent {
    Conflict {
        index: usize,
        reply: Sender<bool>,
    },
    Committing {
        index: usize,
        digest: [u8; 32],
    },
    Verifying {
        index: usize,
    },
    Progress {
        index: usize,
        bytes: u64,
        total: Option<u64>,
    },
    Finished {
        index: usize,
        result: Result<(), TransferError>,
    },
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum TransferError {
    Exists,
    Changed,
    Unsupported,
    InvalidName,
    NotFile,
    PermissionDenied,
    Disconnected,
    Timeout,
    Cancelled,
    Uncertain,
    Other,
}

impl From<io::Error> for TransferError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::AlreadyExists => Self::Changed,
            io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            io::ErrorKind::TimedOut => Self::Timeout,
            _ => Self::Other,
        }
    }
}

impl From<Error> for TransferError {
    fn from(error: Error) -> Self {
        match FileError::from(error) {
            FileError::PermissionDenied => Self::PermissionDenied,
            FileError::Disconnected => Self::Disconnected,
            FileError::Timeout => Self::Timeout,
            _ => Self::Other,
        }
    }
}

// Both endpoints must see one ordinary filename. In particular a Windows
// drive prefix, alternate data stream or DOS device is not a destination.
fn valid_name(name: &str) -> bool {
    if matches!(name, "" | "." | "..")
        || name.contains(['/', '\\', ':'])
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return false;
    }
    if cfg!(windows) {
        let device = name
            .split('.')
            .next()
            .unwrap()
            .trim_end_matches(' ')
            .to_ascii_uppercase();
        if name.ends_with(['.', ' '])
            || name.contains(['<', '>', '"', '|', '?', '*'])
            || matches!(
                device.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || device
                .strip_prefix("COM")
                .or_else(|| device.strip_prefix("LPT"))
                .is_some_and(|digit| digit.chars().count() == 1 && "0123456789¹²³".contains(digit))
        {
            return false;
        }
    }
    true
}

/// Returns whether the file channel can be reused by another batch.
pub(super) async fn run(
    client: &RawSftpSession,
    posix_rename: bool,
    batch: Batch,
    events: &Sender<TransferEvent>,
    cancel: &Receiver<()>,
) -> bool {
    let mut reusable = true;
    let base = batch.remote.trim_end_matches('/');
    for (index, name) in batch.names.iter().enumerate() {
        let item = Item {
            client,
            posix_rename,
            events,
            cancel,
            index,
        };
        let valid = batch.remote.starts_with('/') && valid_name(name);
        let result = if let Some(digest) = batch.verify {
            if valid && batch.names.len() == 1 {
                item.verify(
                    batch.direction,
                    &batch.local.join(name),
                    &format!("{base}/{name}"),
                    digest,
                )
                .await
            } else {
                Err(TransferError::Uncertain)
            }
        } else if item.cancelled() {
            Err(TransferError::Cancelled)
        } else if !valid {
            Err(TransferError::InvalidName)
        } else {
            let local = batch.local.join(name);
            let remote = format!("{base}/{name}");
            match batch.direction {
                Direction::Upload => item.upload(&local, base, &remote).await,
                Direction::Download => item.download(&batch.local, local, &remote).await,
            }
        };
        if matches!(
            result,
            Err(TransferError::Disconnected | TransferError::Timeout | TransferError::Uncertain)
        ) {
            reusable = false;
        }
        if events
            .send(TransferEvent::Finished { index, result })
            .await
            .is_err()
        {
            break;
        }
    }
    reusable
}

struct Item<'a> {
    client: &'a RawSftpSession,
    posix_rename: bool,
    events: &'a Sender<TransferEvent>,
    cancel: &'a Receiver<()>,
    index: usize,
}

impl Item<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.is_closed() || !self.cancel.is_empty() || self.events.is_closed()
    }

    async fn confirm(&self) -> Result<(), TransferError> {
        let (reply, decision) = async_channel::bounded(1);
        self.events
            .send(TransferEvent::Conflict {
                index: self.index,
                reply,
            })
            .await
            .map_err(|_| TransferError::Cancelled)?;
        tokio::select! {
            biased;
            _ = self.cancel.recv() => {
                self.cancel.close();
                Err(TransferError::Cancelled)
            }
            _ = self.events.closed() => Err(TransferError::Cancelled),
            answer = decision.recv() => match answer {
                Ok(true) => Ok(()),
                Ok(false) => Err(TransferError::Exists),
                Err(_) => Err(TransferError::Cancelled),
            }
        }
    }

    // Publish the proof to the UI before the very first operation that can
    // replace the destination. A dropped channel after this point is ambiguous.
    async fn committing(&self, digest: [u8; 32]) -> Result<(), TransferError> {
        self.events
            .send(TransferEvent::Committing {
                index: self.index,
                digest,
            })
            .await
            .map_err(|_| TransferError::Cancelled)?;
        if self.cancelled() {
            return Err(TransferError::Cancelled);
        }
        Ok(())
    }

    async fn progress(&self, bytes: u64, total: Option<u64>) -> Result<(), TransferError> {
        self.events
            .send(TransferEvent::Progress {
                index: self.index,
                bytes,
                total,
            })
            .await
            .map_err(|_| TransferError::Cancelled)?;
        if self.cancelled() {
            return Err(TransferError::Cancelled);
        }
        Ok(())
    }

    // Only race the copy, never the creation of a handle or the final commit.
    // A cancelled copy still has an opportunity to close and clean up.
    async fn copy(
        &self,
        direction: Direction,
        local: &mut fs::File,
        handle: &SftpHandle,
        total: Option<u64>,
    ) -> Result<[u8; 32], TransferError> {
        let mut offset = 0u64;
        let mut digest = Sha256::new();
        let mut last = Instant::now();
        let mut buffer = Vec::new();
        loop {
            let chunk = async {
                match direction {
                    Direction::Upload => {
                        buffer.resize(CHUNK, 0);
                        let count = local.read(&mut buffer).await?;
                        if count > 0 {
                            self.client
                                .write(handle, offset, buffer[..count].to_vec())
                                .await?;
                            digest.update(&buffer[..count]);
                        }
                        Ok(count)
                    }
                    Direction::Download => {
                        let data = match self.client.read(handle, offset, CHUNK as u32).await {
                            Ok(packet) => packet.data,
                            Err(Error::Status(status)) if status.status_code == StatusCode::Eof => {
                                return Ok(0);
                            }
                            Err(error) => return Err(error.into()),
                        };
                        if data.len() > CHUNK || (data.is_empty() && total != Some(offset)) {
                            return Err(TransferError::Other);
                        }
                        local.write_all(&data).await?;
                        digest.update(&data);
                        Ok(data.len())
                    }
                }
            };
            let len = tokio::select! {
                biased;
                _ = self.cancel.recv() => {
                    self.cancel.close();
                    return Err(TransferError::Cancelled);
                }
                _ = self.events.closed() => return Err(TransferError::Cancelled),
                result = chunk => result?,
            };
            if len == 0 {
                // Allow short reads, but never publish a truncated file.
                if let Some(size) = total {
                    if offset != size {
                        return Err(TransferError::Other);
                    }
                } else {
                    self.progress(offset, Some(offset)).await?;
                }
                return Ok(digest.finalize().into());
            }
            let first = offset == 0;
            offset = offset.checked_add(len as u64).ok_or(TransferError::Other)?;
            if total.is_some_and(|size| offset > size) {
                return Err(TransferError::Other);
            }
            if first || total == Some(offset) || last.elapsed() >= Duration::from_millis(80) {
                self.progress(offset, total).await?;
                last = Instant::now();
            }
        }
    }

    async fn remote_target(&self, target: &str) -> Result<Option<RemoteStamp>, TransferError> {
        match self.client.lstat(target).await {
            Ok(info) if info.attrs.is_regular() => Ok(Some(RemoteStamp {
                size: info.attrs.size,
                modified: info.attrs.mtime,
                permissions: info.attrs.permissions,
            })),
            Ok(_) => Err(TransferError::NotFile),
            Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    async fn open_local(local: &Path) -> Result<(fs::File, u64), TransferError> {
        if !fs::symlink_metadata(local).await?.is_file() {
            return Err(TransferError::NotFile);
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(windows)]
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
        let input = options.open(local).await?;
        let meta = input.metadata().await?;
        if !meta.is_file() {
            return Err(TransferError::NotFile);
        }
        Ok((input, meta.len()))
    }

    async fn upload(&self, local: &Path, base: &str, remote: &str) -> Result<(), TransferError> {
        let (mut input, len) = Self::open_local(local).await?;
        let total = Some(len);
        let original = self.remote_target(remote).await?;
        if original.is_some() {
            if !self.posix_rename {
                return Err(TransferError::Unsupported);
            }
            self.confirm().await?;
        }
        self.progress(0, total).await?;
        let temp = format!("{base}/.tem-{:032x}.part", rand::random::<u128>());
        let handle = self
            .client
            .open(
                &temp,
                OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
                FileAttributes {
                    permissions: Some(0o600),
                    ..Default::default()
                },
            )
            .await?
            .handle;
        let copied = self
            .copy(Direction::Upload, &mut input, &handle, total)
            .await;
        let closed = self.client.close(handle).await;
        let result = async {
            let digest = copied?;
            closed?;
            if self.remote_target(remote).await? != original {
                return Err(TransferError::Changed);
            }
            self.committing(digest).await?;
            // Never emulate replacement by removing the original first.
            let commit = if original.is_some() {
                self.client.posix_rename(&temp, remote).await
            } else {
                self.client.rename(&temp, remote).await
            };
            match commit {
                Ok(_) => Ok(()),
                Err(Error::Status(status)) if status.status_code == StatusCode::OpUnsupported => {
                    Err(TransferError::Unsupported)
                }
                Err(Error::Status(status))
                    if !matches!(
                        status.status_code,
                        StatusCode::ConnectionLost | StatusCode::NoConnection
                    ) =>
                {
                    Err(Error::Status(status).into())
                }
                Err(_) => self.verify(Direction::Upload, local, remote, digest).await,
            }
        }
        .await;
        if result.is_err() {
            let _ = self.client.remove(temp).await;
        }
        result
    }

    async fn download(
        &self,
        directory: &Path,
        local: PathBuf,
        remote: &str,
    ) -> Result<(), TransferError> {
        let original = local_stamp(fs::symlink_metadata(&local).await)?;
        let attrs = self.client.lstat(remote).await?.attrs;
        if !attrs.is_regular() {
            return Err(TransferError::NotFile);
        }
        if original.is_some() {
            self.confirm().await?;
        }
        self.progress(0, attrs.size).await?;
        let dir = directory.to_path_buf();
        let (file, temp) = spawn_blocking(move || NamedTempFile::new_in(dir))
            .await
            .map_err(|_| TransferError::Other)??
            .into_parts();
        let mut output = fs::File::from_std(file);
        let handle = self
            .client
            .open(remote, OpenFlags::READ, FileAttributes::default())
            .await?
            .handle;
        let copied = async {
            let opened = self.client.fstat(&handle).await?.attrs;
            if !opened.is_regular() {
                return Err(TransferError::NotFile);
            }
            let total = opened.size.or(attrs.size);
            if attrs.size.is_some() && attrs.size != total {
                return Err(TransferError::Other);
            }
            if total != attrs.size {
                self.progress(0, total).await?;
            }
            self.copy(Direction::Download, &mut output, &handle, total)
                .await
        }
        .await;
        let closed = self.client.close(handle).await;
        let flushed = output.flush().await;
        drop(output);
        let digest = copied?;
        closed?;
        flushed?;
        self.committing(digest).await?;
        let cancel = self.cancel.clone();
        spawn_blocking(move || {
            // Recheck here, after waiting for a blocking worker, immediately
            // before publishing the staged file.
            if local_stamp(std::fs::symlink_metadata(&local))? != original {
                return Err(TransferError::Changed);
            }
            if cancel.is_closed() || !cancel.is_empty() {
                return Err(TransferError::Cancelled);
            }
            if original.is_some() {
                temp.persist(local)
            } else {
                temp.persist_noclobber(local)
            }
            .map_err(|error| error.error.into())
        })
        .await
        .map_err(|_| TransferError::Uncertain)?
    }
}

// Catch changes reported by the filesystem between confirmation and commit.
// SFTP v3 doesn't provide a conditional replace against an inode/version.
#[derive(PartialEq)]
struct RemoteStamp {
    size: Option<u64>,
    modified: Option<u32>,
    permissions: Option<u32>,
}

#[derive(PartialEq)]
struct LocalStamp {
    size: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
}

fn local_stamp(
    metadata: io::Result<std::fs::Metadata>,
) -> Result<Option<LocalStamp>, TransferError> {
    match metadata {
        Ok(meta) if meta.is_file() => Ok(Some(LocalStamp {
            size: meta.len(),
            modified: meta.modified()?,
            created: meta.created().ok(),
        })),
        Ok(_) => Err(TransferError::NotFile),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_accepts_a_single_safe_component() {
        for name in [
            "",
            ".",
            "..",
            "../file",
            "a/b",
            r"..\file",
            r"C:\file",
            "a:b",
            "a\0b",
            "a\nb",
            "\u{202e}a",
        ] {
            assert!(!valid_name(name), "{name:?}");
        }
        for name in ["报告 2026.txt", "a.b", ".config", "é.txt", "empty"] {
            assert!(valid_name(name));
        }
    }

    #[test]
    #[cfg(windows)]
    fn windows_devices_and_normalized_aliases_are_blocked() {
        for name in [
            "con", "nul.", "cOn .txt", "aux.c", "com1.md", "LPT9", "COM²", "foo ", "foo.", "a*b",
        ] {
            assert!(!valid_name(name), "{name:?}");
        }
        assert!(valid_name("COM10.txt"));
    }
}
