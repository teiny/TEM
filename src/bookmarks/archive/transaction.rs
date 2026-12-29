//! Replace just the profile, leaving logs, user files and lock files in place.
//! Stage on the same volume and keep originals until every rename succeeds.
use super::{VaultFile, host_key_name, link, metadata, open_regular};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::TempDir;
use zeroize::Zeroizing;

pub(super) type Inventory = BTreeMap<PathBuf, [u8; 32]>;

#[derive(Debug)]
pub(crate) struct RollbackFailed;

impl std::fmt::Display for RollbackFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Could not roll back all profile changes")
    }
}

impl std::error::Error for RollbackFailed {}

fn directory(path: &Path) -> Result<bool> {
    let Some(meta) = metadata(path)? else {
        return Ok(false);
    };
    ensure!(meta.is_dir() && !link(&meta), "Invalid profile directory");
    Ok(true)
}

fn ensure_directory(path: &Path) -> Result<()> {
    if !directory(path)? {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(path)?;
        ensure!(directory(path)?, "Missing profile directory");
    }
    Ok(())
}

pub(super) fn managed_key(name: &str) -> bool {
    name.strip_prefix("key-")
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

pub(super) fn inventory(root: &Path) -> Result<Inventory> {
    let mut result = Inventory::new();
    if !directory(root)? {
        return Ok(result);
    }
    let mut buf = Zeroizing::new(vec![0u8; 32768]);
    let mut record = |relative: PathBuf| -> Result<()> {
        let path = root.join(&relative);
        if let Some(meta) = metadata(&path)? {
            ensure!(meta.is_file() && !link(&meta), "Invalid profile file");
            let mut input = open_regular(&path, false)?;
            let mut hash = Sha256::new();
            loop {
                let n = input.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
            }
            result.insert(relative, hash.finalize().into());
        }
        Ok(())
    };
    for name in [
        "bookmarks.json",
        "language",
        crate::preferences::FILE,
        "credentials.temvault",
    ] {
        record(name.into())?;
    }
    for folder in ["host-keys", "restored-keys"] {
        let dir = root.join(folder);
        if directory(&dir)? {
            for entry in fs::read_dir(dir)? {
                let Ok(name) = entry?.file_name().into_string() else {
                    continue;
                };
                if (folder == "host-keys" && host_key_name(&name))
                    || (folder == "restored-keys" && managed_key(&name))
                {
                    record(Path::new(folder).join(name))?;
                }
            }
        }
    }
    Ok(result)
}

pub(super) struct Staged {
    root: PathBuf,
    work: TempDir,
    files: Vec<PathBuf>,
}

impl Staged {
    pub(super) fn new(root: &Path) -> Result<Self> {
        ensure_directory(root)?;
        let work = tempfile::Builder::new()
            .prefix(".tem-restore-")
            .tempdir_in(root)?;
        Ok(Self {
            root: root.to_owned(),
            work,
            files: vec![],
        })
    }

    pub(super) fn write(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        let path = self.work.path().join(name);
        ensure_directory(path.parent().unwrap())?;
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options.open(&path)?;
        out.write_all(bytes)?;
        out.sync_all()?;
        self.files.push(name.into());
        Ok(())
    }

    pub(super) fn vault(&mut self, master: &str, bytes: &[u8]) -> Result<()> {
        let name = "credentials.temvault";
        VaultFile::create(self.work.path().join(name), master, bytes)?;
        self.files.push(name.into());
        Ok(())
    }

    pub(super) fn commit(self, before: &Inventory) -> Result<()> {
        let Self { root, work, files } = self;
        let _profile = crate::profile::exclusive(&root)?;
        let books = open_regular(&root.join("bookmarks.lock"), true)?;
        books.try_lock()?;
        let vault = open_regular(&root.join("credentials.temvault.lock"), true)?;
        vault.try_lock()?;
        ensure!(
            &inventory(&root)? == before,
            "Local profile changed since preview"
        );
        let old = work.path().join("original");
        for file in before.keys() {
            ensure_directory(old.join(file).parent().unwrap())?;
        }
        for file in &files {
            ensure_directory(root.join(file).parent().unwrap())?;
        }

        let mut moves = Vec::new();
        let mut move_file = |from: PathBuf, to: PathBuf| -> Result<()> {
            ensure!(metadata(&to)?.is_none(), "Destination exists");
            fs::rename(&from, &to)?;
            moves.push((from, to));
            Ok(())
        };
        let change = (|| -> Result<()> {
            for file in before.keys() {
                move_file(root.join(file), old.join(file))?;
            }
            for file in files {
                move_file(work.path().join(&file), root.join(file))?;
            }
            Ok(())
        })();
        if change.is_err() {
            let mut failed = false;
            for (from, to) in moves.into_iter().rev() {
                if !matches!(metadata(&from), Ok(None)) || fs::rename(to, from).is_err() {
                    failed = true;
                }
            }
            if failed {
                // Never discard an original if the filesystem also refused rollback.
                let _ = work.keep();
                return Err(RollbackFailed.into());
            }
        }
        change
    }
}
