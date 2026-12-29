//! Iterative traversal. Selected roots already have queue rows. Every new row
//! is announced before any progress, decision or result can refer to it.
use super::*;
use crate::ssh::files;
use std::collections::VecDeque;

const MAX_DEPTH: usize = 64;
const TREE_BYTES: usize = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Directory,
    File,
    Skip,
    Invalid,
}

pub(super) struct Entry {
    pub path: String,
    kind: Kind,
}

pub(super) struct Pending {
    entries: VecDeque<Entry>,
    index: usize,
    remaining: usize,
}

impl Pending {
    pub(super) fn new(batch: &Batch) -> Self {
        let mut directories = vec![false; batch.names.len()];
        for &index in &batch.folders {
            if let Some(directory) = directories.get_mut(index) {
                *directory = true;
            }
        }
        let valid = batch.remote.starts_with('/')
            && (!batch.document
                || (batch.parents.is_empty()
                    && batch.names.len() == 1
                    && batch.folders.is_empty()
                    && batch.conflict == Conflict::Ask))
            && batch.parents.len() <= MAX_DEPTH
            && batch.parents.iter().all(|part| valid_name(part))
            && (batch.parents.is_empty() || (batch.names.len() == 1 && batch.folders.is_empty()))
            && (batch.verify.is_none() || (batch.names.len() == 1 && batch.folders.is_empty()));
        let parent = batch.parents.join("/");
        let entries = batch
            .names
            .iter()
            .zip(directories)
            .map(|(name, folder)| {
                let kind = if !valid || !valid_name(name) {
                    Kind::Invalid
                } else if folder {
                    Kind::Directory
                } else {
                    Kind::File
                };
                Entry {
                    path: if parent.is_empty() {
                        name.clone()
                    } else {
                        format!("{parent}/{name}")
                    },
                    kind,
                }
            })
            .collect();
        Self {
            entries,
            index: 0,
            remaining: TREE_BYTES,
        }
    }

    pub(super) fn next(&mut self) -> Option<(usize, Entry)> {
        let entry = self.entries.pop_front()?;
        let index = self.index;
        self.index += 1;
        Some((index, entry))
    }

    async fn append(
        &mut self,
        item: &Item<'_>,
        path: &str,
        mut contents: Contents,
    ) -> Result<(), TransferError> {
        if contents.children.len() > 1 {
            contents = spawn_blocking(move || {
                contents
                    .children
                    .sort_unstable_by(|a, b| a.path.cmp(&b.path));
                contents
            })
            .await
            .map_err(|_| TransferError::Other)?;
        }
        let mut previous = None;
        for child in contents.children {
            if item.cancelled() {
                return Err(TransferError::Cancelled);
            }
            if !valid_name(&child.path) || previous.as_ref() == Some(&child.path) {
                contents.invalid = true;
                continue;
            }
            let index = self.index + self.entries.len();
            if index >= MAX_ENTRIES {
                return Err(TransferError::TooLarge);
            }
            let len = path.len() + 1 + child.path.len();
            self.remaining = self
                .remaining
                .checked_sub(len + size_of::<Entry>())
                .ok_or(TransferError::TooLarge)?;
            let relative = format!("{path}/{}", child.path);
            previous = Some(child.path);
            item.events
                .send(TransferEvent::Discovered {
                    index,
                    path: relative.clone(),
                    directory: child.kind == Kind::Directory,
                })
                .await
                .map_err(|_| TransferError::Cancelled)?;
            self.entries.push_back(Entry {
                path: relative,
                kind: child.kind,
            });
        }
        if contents.invalid {
            // Keep valid siblings, but never claim the entire directory was read.
            return Err(TransferError::InvalidName);
        }
        Ok(())
    }
}

#[derive(Default)]
struct Contents {
    children: Vec<Entry>,
    invalid: bool,
}

fn reparse(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

pub(super) fn regular(meta: &std::fs::Metadata) -> bool {
    meta.is_file() && !reparse(meta)
}

fn directory(meta: &std::fs::Metadata) -> Result<(), TransferError> {
    if meta.is_dir() && !reparse(meta) {
        Ok(())
    } else {
        Err(TransferError::NotDirectory)
    }
}

// On a case-insensitive destination, "Data" and "data" can resolve to the
// same object. Never merge two different source names into one destination.
pub(super) async fn check_spelling(path: &Path) -> Result<(), TransferError> {
    if fs::canonicalize(path).await?.file_name() != path.file_name() {
        return Err(TransferError::NameCollision);
    }
    Ok(())
}

pub(super) fn check_local(root: &Path, parent: &str) -> Result<(), TransferError> {
    let mut path = root.to_owned();
    for part in parent.split_terminator('/') {
        path.push(part);
        directory(&std::fs::symlink_metadata(&path)?)?;
    }
    Ok(())
}

impl Item<'_> {
    pub(super) async fn local_parents(&self) -> Result<(), TransferError> {
        if self.parent.is_empty() {
            return Ok(());
        }
        let root = self.batch.local.clone();
        let parent = self.parent.to_owned();
        spawn_blocking(move || check_local(&root, &parent))
            .await
            .map_err(|_| TransferError::Other)?
    }

    pub(super) async fn remote_parents(&self) -> Result<(), TransferError> {
        let mut path = self.batch.remote.trim_end_matches('/').to_owned();
        for part in self.parent.split_terminator('/') {
            // Also used to guard removal of a staging file after cancellation.
            path.push('/');
            path.push_str(part);
            if !self.client.lstat(&path).await?.attrs.is_dir() {
                return Err(TransferError::NotDirectory);
            }
        }
        Ok(())
    }

    pub(super) async fn process(
        &self,
        entry: &Entry,
        pending: &mut Pending,
    ) -> Result<(), TransferError> {
        if self.cancelled() {
            return Err(TransferError::Cancelled);
        }
        match entry.kind {
            Kind::Invalid => return Err(TransferError::InvalidName),
            Kind::Skip => return Err(TransferError::Skipped),
            _ => {}
        }
        let batch = self.batch;
        let local = batch.local.join(if batch.document {
            Batch::DOCUMENT
        } else {
            &entry.path
        });
        let base = batch.remote.trim_end_matches('/');
        let remote = format!("{base}/{}", entry.path);
        // A read-only check only needs the original destination. Its source
        // may have been removed or changed in the meantime.
        if let Some(digest) = batch.verify {
            match batch.direction {
                Direction::Upload => self.remote_parents().await?,
                Direction::Download => self.local_parents().await?,
            }
            return self.verify(batch.direction, &local, &remote, digest).await;
        }
        self.local_parents().await?;
        self.remote_parents().await?;
        if self.cancelled() {
            return Err(TransferError::Cancelled);
        }
        if entry.kind == Kind::Directory {
            if entry.path.split('/').count() > MAX_DEPTH {
                return Err(TransferError::TooLarge);
            }
            let contents = match batch.direction {
                Direction::Upload => {
                    let children = self.local_contents(&local).await?;
                    self.ensure_remote(&remote).await?;
                    children
                }
                Direction::Download => {
                    // A blocked READDIR may never return. On cancellation run()
                    // retires the entire SFTP channel, leaving the PTY intact.
                    let children = tokio::select! {
                        biased;
                        _ = self.cancel.recv() => {
                            self.cancel.close();
                            return Err(TransferError::Cancelled);
                        }
                        _ = self.events.closed() => return Err(TransferError::Cancelled),
                        result = self.remote_contents(&remote) => result?,
                    };
                    self.ensure_local(&local).await?;
                    children
                }
            };
            return pending.append(self, &entry.path, contents).await;
        }
        let (local, remote) = if batch.conflict == Conflict::Rename {
            let path = self.unused_path(&entry.path).await?;
            if path != entry.path {
                self.events
                    .send(TransferEvent::Renamed {
                        index: self.index,
                        path: path.clone(),
                    })
                    .await
                    .map_err(|_| TransferError::Cancelled)?;
            }
            match batch.direction {
                Direction::Upload => (local, format!("{base}/{path}")),
                Direction::Download => (batch.local.join(path), remote),
            }
        } else {
            (local, remote)
        };
        match batch.direction {
            Direction::Upload => {
                let (parent, _) = remote.rsplit_once('/').ok_or(TransferError::InvalidName)?;
                self.upload(&local, parent, &remote).await
            }
            Direction::Download => {
                self.download(&batch.local.join(self.parent), local, &remote)
                    .await
            }
        }
    }

    // Probe the destination only. The ordinary no-clobber commit still checks
    // that the selected name has not appeared while the copy was running.
    async fn unused_path(&self, original: &str) -> Result<String, TransferError> {
        let (dir, name) = original.split_at(original.rfind('/').map_or(0, |p| p + 1));
        let (stem, ext) = name.split_at(name.rfind('.').filter(|&p| p != 0).unwrap_or(name.len()));
        for n in 0..=1000 {
            if self.cancelled() {
                return Err(TransferError::Cancelled);
            }
            let path = if n == 0 {
                original.to_owned()
            } else {
                format!("{dir}{stem} ({n}){ext}")
            };
            match self.batch.direction {
                Direction::Upload => {
                    let base = self.batch.remote.trim_end_matches('/');
                    match self.client.lstat(format!("{base}/{path}")).await {
                        Ok(_) => {}
                        Err(Error::Status(s)) if s.status_code == StatusCode::NoSuchFile => {
                            return Ok(path);
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
                Direction::Download => {
                    match fs::symlink_metadata(self.batch.local.join(&path)).await {
                        Ok(_) => {}
                        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(path),
                        Err(error) => return Err(error.into()),
                    }
                }
            }
        }
        Err(TransferError::Exists)
    }

    async fn local_contents(&self, path: &Path) -> Result<Contents, TransferError> {
        directory(&fs::symlink_metadata(path).await?)?;
        let mut reader = fs::read_dir(path).await?;
        let mut contents = Contents::default();
        let mut budget = TREE_BYTES;
        while let Some(entry) = reader.next_entry().await? {
            if self.cancelled() {
                return Err(TransferError::Cancelled);
            }
            let Ok(name) = entry.file_name().into_string() else {
                contents.invalid = true;
                continue;
            };
            budget = budget
                .checked_sub(size_of::<Entry>() + name.len())
                .ok_or(TransferError::TooLarge)?;
            if contents.children.len() >= MAX_ENTRIES {
                return Err(TransferError::TooLarge);
            }
            // If metadata is unavailable, still queue the file. The ordinary
            // open will report a failure on its own row, without losing siblings.
            let kind = match fs::symlink_metadata(entry.path()).await {
                Ok(m) if reparse(&m) => Kind::Skip,
                Ok(m) if m.is_dir() => Kind::Directory,
                Ok(m) if !m.is_file() => Kind::Skip,
                _ => Kind::File,
            };
            contents.children.push(Entry { path: name, kind });
        }
        Ok(contents)
    }

    async fn remote_contents(&self, path: &str) -> Result<Contents, TransferError> {
        if !self.client.lstat(path).await?.attrs.is_dir() {
            return Err(TransferError::NotDirectory);
        }
        let listing = tokio::time::timeout(
            Duration::from_secs(30),
            files::read_directory(self.client, path.to_owned()),
        )
        .await
        .map_err(|_| TransferError::Timeout)?
        .map_err(|error| match error {
            FileError::PermissionDenied => TransferError::PermissionDenied,
            FileError::Timeout => TransferError::Timeout,
            FileError::Disconnected => TransferError::Disconnected,
            FileError::TooLarge => TransferError::TooLarge,
            FileError::NotDirectory => TransferError::NotDirectory,
            _ => TransferError::Other,
        })?;
        let children = listing
            .entries
            .into_iter()
            .map(|entry| Entry {
                path: entry.name,
                kind: if entry.symlink {
                    Kind::Skip
                } else if entry.directory {
                    Kind::Directory
                } else if entry.regular {
                    Kind::File
                } else {
                    Kind::Skip
                },
            })
            .collect();
        Ok(Contents {
            children,
            invalid: listing.skipped > 0,
        })
    }

    async fn ensure_local(&self, path: &Path) -> Result<(), TransferError> {
        self.local_parents().await?;
        if self.cancelled() {
            return Err(TransferError::Cancelled);
        }
        match fs::create_dir(path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                directory(&fs::symlink_metadata(path).await?)?;
                check_spelling(path).await
            }
            Err(e) => Err(e.into()),
        }
    }

    async fn ensure_remote(&self, path: &str) -> Result<(), TransferError> {
        self.remote_parents().await?;
        if self.cancelled() {
            return Err(TransferError::Cancelled);
        }
        match self.client.lstat(path).await {
            Ok(info) if info.attrs.is_dir() => Ok(()),
            Ok(_) => Err(TransferError::NotDirectory),
            Err(Error::Status(s)) if s.status_code == StatusCode::NoSuchFile => {
                if self.cancelled() {
                    return Err(TransferError::Cancelled);
                }
                self.client
                    .mkdir(
                        path,
                        FileAttributes {
                            permissions: Some(0o700),
                            ..Default::default()
                        },
                    )
                    .await?;
                Ok(())
            }
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_retry_requires_individual_components_and_a_single_file() {
        let mut batch = Batch {
            document: false,
            conflict: Conflict::Ask,
            direction: Direction::Download,
            local: PathBuf::from("downloads"),
            remote: "/work".into(),
            names: vec!["报告.txt".into()],
            parents: vec!["文件夹".into()],
            folders: Vec::new(),
            verify: None,
        };
        let first = |batch: &Batch| Pending::new(batch).next().unwrap().1;
        assert_eq!(first(&batch).path, "文件夹/报告.txt");
        assert!(first(&batch).kind == Kind::File);
        for invalid in ["", "..", "a/b", r"a\b", "C:"] {
            batch.parents = vec![invalid.into()];
            assert!(first(&batch).kind == Kind::Invalid);
        }
        batch.parents = vec!["a".into(); MAX_DEPTH + 1];
        assert!(first(&batch).kind == Kind::Invalid);
        batch.parents = vec!["a".into()];
        batch.folders.push(0);
        assert!(first(&batch).kind == Kind::Invalid);
        batch.folders.clear();
        batch.names.push("other".into());
        assert!(first(&batch).kind == Kind::Invalid);
    }
}
