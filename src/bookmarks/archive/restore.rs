//! Authenticate once. Confirmation consumes the exact in-memory preview,
//! never a second read of a possibly replaced archive.
use super::{KEY_LIMIT, VaultFile, host_key_name, private_key, transaction};
use crate::bookmarks::{
    store::{Book, Bookmark, Snapshot, local_key_path},
    vault::{RestoreRecords, unique_map},
};
use crate::preferences::{self, Language, Settings, Shell};
use anyhow::{Context, Result, ensure};
use russh::keys::PublicKey;
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup<'a> {
    format: &'a str,
    version: u8,
    language: Option<Language>,
    settings: Option<Settings>,
    bookmarks: Snapshot,
    #[serde(deserialize_with = "unique_map")]
    host_keys: BTreeMap<String, String>,
    // A required field. Explicit null means the source had no credential vault.
    #[serde(borrow)]
    credentials: &'a RawValue,
    #[serde(deserialize_with = "unique_map")]
    private_keys: BTreeMap<String, Zeroizing<String>>,
}

pub(crate) struct Restore {
    pub hosts: usize,
    pub groups: usize,
    pub credentials: usize,
    pub host_keys: usize,
    pub private_keys: usize,
    pub missing_keys: usize,
    pub has_vault: bool,
    pub existing: bool,
    pub settings: Settings,
    pub reset_shell: bool,
    pub reset_directory: bool,
    root: PathBuf,
    before: transaction::Inventory,
    original: Snapshot,
    trusted: BTreeMap<String, String>,
    records: Option<RestoreRecords>,
    // Never use a pathname supplied by an archive as a write destination.
    keys: BTreeMap<String, Zeroizing<String>>,
    external: Vec<String>,
    mapped: BTreeMap<usize, PathBuf>,
}

fn local_directory(path: &Path) -> bool {
    // Skip UNC and device paths supplied by another machine.
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return false;
        }
    }
    path.is_absolute() && path.is_dir()
}

fn visit_paths(
    items: &mut [Bookmark],
    mut visit: impl FnMut(&mut PathBuf) -> Result<()>,
) -> Result<()> {
    for item in items {
        if let Some(path) = item.key_path.as_mut() {
            visit(path)?;
        }
        if let Some(path) = item.jump.as_mut().and_then(|j| j.key_path.as_mut()) {
            visit(path)?;
        }
    }
    Ok(())
}

// Windows file pickers and v1 bookmarks may spell the same absolute
// path with different separators. Only compare these names for lookup.
// The original spelling still identifies a saved credential.
fn key_name(name: &str) -> String {
    if name.as_bytes().get(1) == Some(&b':') || name.starts_with(r"\\") {
        name.replace('\\', "/")
    } else {
        name.to_owned()
    }
}

impl Restore {
    pub(crate) fn preview(root: &Path, source: &Path, password: &str) -> Result<Self> {
        let (_, plaintext) = VaultFile::open(source.to_owned(), password)?;
        Self::decode(root, &plaintext)
    }

    pub(super) fn decode(root: &Path, plaintext: &[u8]) -> Result<Self> {
        let backup: Backup<'_> = serde_json::from_slice(plaintext)?;
        ensure!(backup.format == "tem-user-data", "Unknown backup");
        let mut settings = match (backup.version, backup.language, backup.settings) {
            (1, Some(language @ (Language::Chinese | Language::English)), None) => Settings {
                language,
                ..Settings::default()
            },
            (2, None, Some(settings)) => settings,
            _ => anyhow::bail!("Unknown backup settings"),
        };
        settings.validate_paths()?;
        // A backup must never authorize launching an arbitrary local program.
        // Keep its path as a hint only, until the user picks a local executable.
        let reset_shell = match settings.shell {
            Shell::Default => false,
            Shell::Custom => true,
            shell => crate::pty::validate(&Settings {
                shell,
                ..Settings::default()
            })
            .is_err(),
        };
        if reset_shell {
            settings.shell = Shell::Default;
        }
        let reset_directory =
            !settings.directory.is_empty() && !local_directory(Path::new(&settings.directory));
        if reset_directory {
            settings.directory.clear();
        }
        let records = (backup.credentials.get() != "null")
            .then(|| RestoreRecords::decode(backup.credentials))
            .transpose()?;
        for (name, text) in &backup.host_keys {
            ensure!(
                host_key_name(name) && text.len() <= KEY_LIMIT as usize,
                "Invalid host key"
            );
            let key = PublicKey::from_openssh(text)?;
            ensure!(
                key.comment().is_empty() && key.to_openssh()? == *text,
                "Invalid host key data"
            );
        }

        // Validate foreign bookmarks with a local placeholder. Preserve the exact
        // source spelling for credential lookups, including Windows backslashes.
        let mut data = backup.bookmarks.clone();
        let mut bundled = BTreeMap::new();
        for (name, key) in backup.private_keys {
            ensure!(
                key.len() <= KEY_LIMIT as usize && private_key(&key),
                "Invalid private key"
            );
            ensure!(
                bundled.insert(key_name(&name), key).is_none(),
                "Ambiguous private key"
            );
        }
        let mut external = BTreeSet::new();
        let mut embedded = BTreeSet::new();
        visit_paths(&mut data.items, |path| {
            let name = path.to_str().context("Invalid key path")?;
            let windows = name.as_bytes();
            ensure!(
                !name.chars().any(char::is_control)
                    && (name.starts_with('/')
                        || name.starts_with(r"\\")
                        || (windows.len() >= 3
                            && windows[0].is_ascii_alphabetic()
                            && windows[1] == b':'
                            && matches!(windows[2], b'\\' | b'/'))),
                "Expected absolute source key path"
            );
            let lookup = key_name(name);
            if bundled.contains_key(&lookup) {
                embedded.insert(lookup);
            } else {
                external.insert(name.to_owned());
            }
            *path = root.join("key");
            Ok(())
        })?;
        ensure!(embedded.len() == bundled.len(), "Unreferenced key");
        let book = Book::from_backup(root.join("bookmarks.json"), data)?;
        let before = transaction::inventory(root)?;
        Ok(Self {
            hosts: book.items().len(),
            groups: book.groups().len(),
            credentials: records.as_ref().map_or(0, RestoreRecords::len),
            host_keys: backup.host_keys.len(),
            private_keys: bundled.len(),
            missing_keys: external.len(),
            has_vault: records.is_some(),
            existing: !before.is_empty(),
            settings,
            reset_shell,
            reset_directory,
            root: root.to_owned(),
            before,
            original: backup.bookmarks,
            trusted: backup.host_keys,
            records,
            keys: bundled,
            external: external.into_iter().collect(),
            mapped: BTreeMap::new(),
        })
    }

    pub(crate) fn missing_paths(&self) -> &[String] {
        &self.external
    }

    pub(crate) fn mapped_path(&self, index: usize) -> Option<&Path> {
        self.mapped.get(&index).map(PathBuf::as_path)
    }

    pub(crate) fn map_path(&mut self, index: usize, path: PathBuf) -> Result<()> {
        ensure!(
            index < self.external.len()
                && local_key_path(&path)
                && !path.starts_with(self.root.join("restored-keys")),
            "Invalid local path"
        );
        self.mapped.insert(index, path);
        Ok(())
    }

    pub(crate) fn path_requires_mapping(&self, index: usize) -> bool {
        !self.mapped.contains_key(&index)
            && self.external.get(index).is_some_and(|name| {
                !local_key_path(Path::new(name))
                    || Path::new(name).starts_with(self.root.join("restored-keys"))
            })
    }

    pub(crate) fn needs_mapping(&self) -> bool {
        (0..self.external.len()).any(|i| self.path_requires_mapping(i))
    }

    pub(crate) fn apply(mut self, master: &str) -> Result<Book> {
        ensure!(
            !self.needs_mapping(),
            "Choose local private key paths first"
        );
        ensure!(
            self.records.is_none() || (!master.trim().is_empty() && master.chars().count() >= 12),
            "New master password required"
        );
        let mut files = transaction::Staged::new(&self.root)?;
        let mut paths = BTreeMap::new();
        for (source, key) in &self.keys {
            let name = format!("key-{:032x}", rand::random::<u128>());
            files.write(&format!("restored-keys/{name}"), key.as_bytes())?;
            paths.insert(source.as_str(), self.root.join("restored-keys").join(name));
        }
        for (index, name) in self.external.iter().enumerate() {
            let path = self
                .mapped
                .remove(&index)
                .unwrap_or_else(|| PathBuf::from(name));
            paths.insert(name.as_str(), path);
        }
        let mut data = self.original.clone();
        visit_paths(&mut data.items, |path| {
            let original = path.to_str().context("Invalid key path")?;
            *path = paths
                .get(original)
                .or_else(|| paths.get(key_name(original).as_str()))
                .context("Missing key path")?
                .clone();
            Ok(())
        })?;
        let book = Book::from_backup(self.root.join("bookmarks.json"), data)?;
        if let Some(records) = self.records.as_mut() {
            records.remap(&self.original.items, book.items())?;
            files.vault(master, &records.encode()?)?;
        }
        for (name, public) in self.trusted {
            files.write(
                &format!("host-keys/{name}"),
                format!("{public}\n").as_bytes(),
            )?;
        }
        files.write(
            preferences::FILE,
            &serde_json::to_vec_pretty(&self.settings)?,
        )?;
        files.write("bookmarks.json", &book.encode()?)?;
        files.commit(&self.before)?;
        Ok(book)
    }
}
