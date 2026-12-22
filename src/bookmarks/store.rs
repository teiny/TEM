use std::{fs, io::ErrorKind, path::PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::ssh::Endpoint;

// Deliberately separate from the login form. Never serialize its credentials.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bookmark {
    pub name: String,
    pub address: String,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_path: Option<PathBuf>,
}

impl Bookmark {
    fn normalize(&mut self) -> Result<()> {
        for value in [&self.name, &self.address, &self.username] {
            ensure!(
                !value.trim().is_empty() && !value.chars().any(char::is_control),
                "Invalid bookmark field"
            );
        }
        self.name = self.name.trim().to_owned();
        self.address = Endpoint::parse(&self.address)?.to_string();
        self.username = self.username.trim().to_owned();
        if let Some(path) = &self.key_path {
            ensure!(path.is_absolute(), "Invalid key path");
        }
        Ok(())
    }
}

pub(crate) struct Book {
    file: PathBuf,
    items: Vec<Bookmark>,
}

impl Book {
    pub fn local() -> Result<Self> {
        let data = dirs::data_local_dir().context("No local application data directory")?;
        Self::open(data.join("TEM").join("bookmarks.json"))
    }

    pub fn open(file: PathBuf) -> Result<Self> {
        let mut items: Vec<Bookmark> = match fs::symlink_metadata(&file) {
            Ok(meta) => {
                ensure!(meta.is_file(), "Invalid bookmark file");
                serde_json::from_slice(&fs::read(&file)?)?
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        for item in &mut items {
            item.normalize()?;
        }
        Ok(Self { file, items })
    }

    pub fn items(&self) -> &[Bookmark] {
        &self.items
    }

    pub fn search(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                query.is_empty()
                    || [&item.name, &item.address, &item.username]
                        .iter()
                        .any(|field| field.to_lowercase().contains(&query))
            })
            .map(|(index, _)| index)
            .collect()
    }

    pub fn save(&mut self, index: Option<usize>, mut bookmark: Bookmark) -> Result<()> {
        bookmark.normalize()?;
        let mut items = self.items.clone();
        if let Some(index) = index {
            *items.get_mut(index).context("Missing bookmark")? = bookmark;
        } else {
            items.push(bookmark);
        }
        self.persist(items)
    }

    pub fn remove(&mut self, index: usize) -> Result<()> {
        ensure!(index < self.items.len(), "Missing bookmark");
        let mut items = self.items.clone();
        items.remove(index);
        self.persist(items)
    }

    fn persist(&mut self, items: Vec<Bookmark>) -> Result<()> {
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
            Self::open(self.file.clone())?.items == self.items,
            "Bookmarks changed"
        );
        let mut temp = NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut temp, &items)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.file)?;
        self.items = items;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Bookmark {
        Bookmark {
            name: "测试服务器".into(),
            address: "EXAMPLE.org".into(),
            username: "Alice".into(),
            key_path: None,
        }
    }

    #[test]
    fn search_and_edit_reopened_bookmarks_by_original_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("TEM/bookmarks.json");
        let mut book = Book::open(path.clone()).unwrap();
        book.save(None, example()).unwrap();
        let mut second = Bookmark {
            name: "部署 主机".into(),
            address: "[::1]:2222".into(),
            username: "ops".into(),
            key_path: Some(dir.path().join("私钥 path")),
        };
        book.save(None, second.clone()).unwrap();
        let mut book = Book::open(path.clone()).unwrap();
        assert_eq!(book.items()[0].address, "example.org:22");
        assert_eq!(book.search("EXAMPLE"), [0]);
        assert_eq!(book.search("部署"), [1]);
        assert_eq!(book.search("2222"), [1]);
        assert_eq!(book.search(" ALICE "), [0]);
        assert_eq!(book.search(""), [0, 1]);
        assert_eq!(book.items()[1], second);
        second.username = "deploy".into();
        book.save(Some(book.search("ops")[0]), second.clone())
            .unwrap();
        book.remove(0).unwrap();
        let mut book = Book::open(path.clone()).unwrap();
        assert_eq!(book.items(), &[second]);
        book.remove(0).unwrap();
        assert!(Book::open(path).unwrap().items().is_empty());
    }

    #[test]
    fn only_connection_metadata_and_the_key_path_are_written() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("key");
        fs::write(&key, b"secret fixture bytes").unwrap();
        let path = dir.path().join("bookmarks.json");
        let mut book = Book::open(path.clone()).unwrap();
        book.save(
            None,
            Bookmark {
                key_path: Some(key.clone()),
                ..example()
            },
        )
        .unwrap();
        let stored: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(
            stored,
            serde_json::json!([{
                "name": "测试服务器", "address": "example.org:22", "username": "Alice", "key_path": key
            }])
        );
    }

    #[test]
    fn stale_or_invalid_edits_never_replace_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bookmarks.json");
        let mut book = Book::open(path.clone()).unwrap();
        let mut other = Book::open(path.clone()).unwrap();
        book.save(None, example()).unwrap();
        let saved = fs::read(&path).unwrap();
        assert!(other.save(None, example()).is_err());
        assert!(other.items().is_empty());
        for invalid in [
            Bookmark {
                name: " ".into(),
                ..example()
            },
            Bookmark {
                username: "a\nb".into(),
                ..example()
            },
            Bookmark {
                address: "host:0".into(),
                ..example()
            },
        ] {
            assert!(book.save(Some(0), invalid).is_err());
        }
        assert_eq!(fs::read(&path).unwrap(), saved);
        fs::write(&path, b"[").unwrap();
        assert!(Book::open(path.clone()).is_err());
        assert!(book.remove(0).is_err());
        assert_eq!(fs::read(path).unwrap(), b"[");
        assert_eq!(book.items().len(), 1);
    }
}
