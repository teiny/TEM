use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use super::terminal::TerminalOverrides;
use crate::ssh::Endpoint;

const VERSION: u8 = 1;

// Deliberately separate from the login form. Never serialize its credentials.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bookmark {
    pub name: String,
    pub address: String,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jump: Option<JumpBookmark>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub directory: String,
    #[serde(default, skip_serializing_if = "TerminalOverrides::is_empty")]
    pub terminal: TerminalOverrides,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct JumpBookmark {
    pub address: String,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_path: Option<PathBuf>,
}

impl Bookmark {
    pub(super) fn normalize(&mut self) -> Result<()> {
        self.terminal.validate()?;
        self.name = required(&self.name)?.to_owned();
        normalize_host(
            &mut self.address,
            &mut self.username,
            self.key_path.as_deref(),
        )?;
        if let Some(jump) = &mut self.jump {
            normalize_host(
                &mut jump.address,
                &mut jump.username,
                jump.key_path.as_deref(),
            )?;
        }
        if !self.group.is_empty() {
            validate_group(&self.group)?;
        }
        ensure!(
            self.directory.is_empty()
                || (self.directory.starts_with('/')
                    && !self.directory.chars().any(char::is_control)),
            "Invalid remote directory"
        );
        Ok(())
    }
}

fn required(value: &str) -> Result<&str> {
    ensure!(
        !value.trim().is_empty() && !value.chars().any(char::is_control),
        "Invalid bookmark field"
    );
    Ok(value.trim())
}

fn normalize_host(
    address: &mut String,
    username: &mut String,
    key_path: Option<&Path>,
) -> Result<()> {
    *address = Endpoint::parse(required(address)?)?.to_string();
    *username = required(username)?.to_owned();
    if let Some(path) = key_path {
        ensure!(path.is_absolute(), "Invalid key path");
    }
    Ok(())
}

pub(crate) fn local_key_path(path: &Path) -> bool {
    if !path.is_absolute()
        || path.file_name().is_none()
        || !path
            .to_str()
            .is_some_and(|p| !p.chars().any(char::is_control))
    {
        return false;
    }
    // A foreign or network path needs an explicit choice on this computer.
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    {
        true
    }
}

fn validate_group(path: &str) -> Result<()> {
    for (depth, part) in path.split('/').enumerate() {
        ensure!(
            depth < 32
                && !matches!(part.trim(), "" | "." | "..")
                && !part.chars().any(char::is_control),
            "Invalid group path"
        );
    }
    Ok(())
}

fn in_group(path: &str, parent: &str) -> bool {
    path == parent
        || path
            .strip_prefix(parent)
            .is_some_and(|rest| rest.starts_with('/'))
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    version: u8,
    pub(super) groups: Vec<String>,
    pub(super) items: Vec<Bookmark>,
}

impl Snapshot {
    fn normalize(&mut self) -> Result<()> {
        ensure!(self.version == VERSION, "Unsupported bookmark version");
        for group in &self.groups {
            validate_group(group)?;
        }
        for item in &mut self.items {
            item.normalize()?;
        }

        // Keep empty groups even when the last bookmark moves or is removed.
        let mut groups = BTreeSet::new();
        for path in self
            .groups
            .iter()
            .chain(self.items.iter().map(|item| &item.group))
        {
            let mut prefix = path.as_str();
            while !prefix.is_empty() && groups.insert(prefix) {
                let Some((parent, _)) = prefix.rsplit_once('/') else {
                    break;
                };
                prefix = parent;
            }
        }
        self.groups = groups.into_iter().map(String::from).collect();
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Book {
    file: PathBuf,
    data: Snapshot,
}

impl Book {
    pub(super) fn from_backup(file: PathBuf, mut data: Snapshot) -> Result<Self> {
        data.normalize()?;
        Ok(Self { file, data })
    }

    pub(super) fn directory(&self) -> &Path {
        self.file.parent().unwrap_or(Path::new("."))
    }

    pub(super) fn reload(&self) -> Result<Self> {
        Self::open(self.file.clone())
    }
    pub fn local() -> Result<Self> {
        Self::open(crate::profile::root()?.join("bookmarks.json"))
    }

    pub fn open(file: PathBuf) -> Result<Self> {
        let (groups, items) = match fs::symlink_metadata(&file) {
            Ok(meta) => {
                ensure!(meta.is_file(), "Invalid bookmark file");
                Self::decode(&fs::read(&file)?)?
            }
            Err(e) if e.kind() == ErrorKind::NotFound => (Vec::new(), Vec::new()),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            file,
            data: Snapshot {
                version: VERSION,
                groups,
                items,
            },
        })
    }

    pub(super) fn decode(bytes: &[u8]) -> Result<(Vec<String>, Vec<Bookmark>)> {
        // A legacy top-level array is upgraded in memory only, until the next save.
        let mut data = if bytes.trim_ascii_start().starts_with(b"[") {
            Snapshot {
                version: VERSION,
                groups: Vec::new(),
                items: serde_json::from_slice(bytes)?,
            }
        } else {
            serde_json::from_slice(bytes)?
        };
        data.normalize()?;
        Ok((data.groups, data.items))
    }

    pub(super) fn encode(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec_pretty(&self.data)?)
    }

    pub fn items(&self) -> &[Bookmark] {
        &self.data.items
    }

    pub fn groups(&self) -> &[String] {
        &self.data.groups
    }

    pub fn search(&self, query: &str) -> Vec<usize> {
        self.search_with(query, true, |item| item.name.clone())
    }

    pub(crate) fn search_with(
        &self,
        query: &str,
        include_address: bool,
        display_name: impl Fn(&Bookmark) -> String,
    ) -> Vec<usize> {
        let query = query.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        if terms.is_empty() {
            return (0..self.items().len()).collect();
        }
        self.items()
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let fields = [
                    display_name(item).to_lowercase(),
                    item.group.to_lowercase(),
                    item.username.to_lowercase(),
                    if include_address {
                        item.address.to_lowercase()
                    } else {
                        String::new()
                    },
                ];
                terms
                    .iter()
                    .all(|&term| fields.iter().any(|field| field.contains(term)))
            })
            .map(|(index, _)| index)
            .collect()
    }

    pub fn save(&mut self, index: Option<usize>, bookmark: Bookmark) -> Result<()> {
        let Some(index) = index else {
            return self.append(Vec::new(), vec![bookmark]);
        };
        let mut data = self.data.clone();
        *data.items.get_mut(index).context("Missing bookmark")? = bookmark;
        self.persist(data)
    }

    pub fn append(&mut self, groups: Vec<String>, items: Vec<Bookmark>) -> Result<()> {
        let mut data = self.data.clone();
        data.groups.extend(groups);
        data.items.extend(items);
        self.persist(data)
    }

    pub fn remove(&mut self, index: usize) -> Result<()> {
        ensure!(index < self.items().len(), "Missing bookmark");
        let mut data = self.data.clone();
        data.items.remove(index);
        self.persist(data)
    }

    pub fn add_group(&mut self, path: &str) -> Result<()> {
        ensure!(
            !self.groups().iter().any(|group| group == path),
            "Group exists"
        );
        self.append(vec![path.into()], Vec::new())
    }

    pub fn rename_group(&mut self, from: &str, to: &str) -> Result<()> {
        validate_group(to)?;
        ensure!(
            self.groups().iter().any(|group| group == from),
            "Missing group"
        );
        ensure!(
            !in_group(to, from) && !self.groups().iter().any(|group| group == to),
            "Invalid group destination"
        );
        let mut data = self.data.clone();
        for path in data
            .groups
            .iter_mut()
            .chain(data.items.iter_mut().map(|item| &mut item.group))
        {
            if in_group(path, from) {
                path.replace_range(..from.len(), to);
            }
        }
        self.persist(data)
    }

    pub fn remove_group(&mut self, path: &str) -> Result<()> {
        let index = self
            .groups()
            .iter()
            .position(|group| group == path)
            .context("Missing group")?;
        ensure!(
            !self
                .groups()
                .iter()
                .any(|group| group != path && in_group(group, path))
                && !self.items().iter().any(|item| item.group == path),
            "Group not empty"
        );
        let mut data = self.data.clone();
        data.groups.remove(index);
        self.persist(data)
    }

    fn persist(&mut self, mut data: Snapshot) -> Result<()> {
        data.normalize()?;
        let dir = self.file.parent().context("Invalid bookmark directory")?;
        fs::create_dir_all(dir)?;
        // The JSON file is replaced on save. Lock a stable sibling so another
        // TEM window cannot commit edits based on an obsolete row index.
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.file.with_extension("lock"))?;
        lock.try_lock()?;
        ensure!(
            Self::open(self.file.clone())?.data == self.data,
            "Bookmarks changed"
        );
        let next = Self {
            file: self.file.clone(),
            data,
        };
        let mut temp = NamedTempFile::new_in(dir)?;
        temp.write_all(&next.encode()?)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.file)?;
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
