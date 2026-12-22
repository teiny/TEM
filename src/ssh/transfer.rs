//! A batch works against a snapshot of both directories. Only complete files
//! are published, and no operation grants permission to overwrite a destination.
use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use async_channel::{Receiver, Sender};
use russh_sftp::{
    client::{RawSftpSession, error::Error},
    protocol::{FileAttributes, OpenFlags, SftpHandle, StatusCode},
};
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
}

#[derive(Debug)]
pub(crate) enum TransferEvent {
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
            io::ErrorKind::AlreadyExists => Self::Exists,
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
    batch: Batch,
    events: &Sender<TransferEvent>,
    cancel: &Receiver<()>,
) -> bool {
    let mut reusable = true;
    let base = batch.remote.trim_end_matches('/');
    for (index, name) in batch.names.iter().enumerate() {
        let item = Item {
            client,
            events,
            cancel,
            index,
        };
        let result = if item.cancelled() {
            Err(TransferError::Cancelled)
        } else if !batch.remote.starts_with('/') || !valid_name(name) {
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
    events: &'a Sender<TransferEvent>,
    cancel: &'a Receiver<()>,
    index: usize,
}

impl Item<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.is_closed() || !self.cancel.is_empty() || self.events.is_closed()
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
    ) -> Result<(), TransferError> {
        let mut offset = 0u64;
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
                return Ok(());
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

    async fn ensure_absent(&self, target: &str) -> Result<(), TransferError> {
        match self.client.lstat(target).await {
            Ok(_) => Err(TransferError::Exists),
            Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    async fn upload(&self, local: &Path, base: &str, remote: &str) -> Result<(), TransferError> {
        if !fs::symlink_metadata(local).await?.is_file() {
            return Err(TransferError::NotFile);
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(windows)]
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
        let mut input = options.open(local).await?;
        let meta = input.metadata().await?;
        if !meta.is_file() {
            return Err(TransferError::NotFile);
        }
        let total = Some(meta.len());
        self.progress(0, total).await?;
        self.ensure_absent(remote).await?;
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
            copied?;
            closed?;
            self.ensure_absent(remote).await?;
            if self.cancelled() {
                return Err(TransferError::Cancelled);
            }
            // SFTP v3 RENAME refuses existing targets. posix-rename would replace them.
            match self.client.rename(&temp, remote).await {
                Ok(_) => Ok(()),
                Err(Error::Status(status))
                    if !matches!(
                        status.status_code,
                        StatusCode::ConnectionLost | StatusCode::NoConnection
                    ) =>
                {
                    Err(Error::Status(status).into())
                }
                Err(_) => Err(TransferError::Uncertain),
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
        match fs::symlink_metadata(&local).await {
            Ok(_) => return Err(TransferError::Exists),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let attrs = self.client.lstat(remote).await?.attrs;
        if !attrs.is_regular() {
            return Err(TransferError::NotFile);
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
        copied?;
        closed?;
        flushed?;
        if self.cancelled() {
            return Err(TransferError::Cancelled);
        }
        spawn_blocking(move || temp.persist_noclobber(local))
            .await
            .map_err(|_| TransferError::Uncertain)?
            .map_err(|error| error.error.into())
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
