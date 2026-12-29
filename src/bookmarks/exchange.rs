//! Parse a selected JSON file into a proposed merge. Only the caller can commit it.
mod electerm;
#[cfg(test)]
mod tests;

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    hash::Hash,
    io::{Read, Write},
    path::Path,
};

use anyhow::{Result, ensure};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

use super::store::{Book, Bookmark};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ITEMS: usize = 20_000;
const MAX_GROUPS: usize = 4_096;

#[derive(Default)]
pub(super) struct Preview {
    pub items: Vec<Bookmark>,
    pub groups: Vec<String>,
    pub skipped: usize,
    pub duplicates: usize,
    pub electerm: bool,
}

// A renamed bookmark is still the same connection. Preserve distinct routes,
// remote starting directories, key paths and per-bookmark terminal settings.
fn identity(item: &Bookmark) -> impl Eq + Hash + '_ {
    (
        &item.group,
        &item.address,
        &item.username,
        &item.directory,
        item.terminal,
        &item.key_path,
        item.jump
            .as_ref()
            .map(|j| (&j.address, &j.username, &j.key_path)),
    )
}

// Reuse the next suffix rather than starting at 2 for every identical label.
#[derive(Default)]
struct Names(HashMap<String, usize>);

impl Names {
    fn unique(&mut self, name: &str) -> String {
        let mut n = self.0.get(name).copied().unwrap_or(1);
        loop {
            let label = if n == 1 {
                name.to_owned()
            } else {
                format!("{name} ({n})")
            };
            n += 1;
            if !self.0.contains_key(&label) {
                self.0.insert(name.to_owned(), n);
                self.0.entry(label.clone()).or_insert(2);
                return label;
            }
        }
    }
}

fn limits(groups: &[String], items: &[Bookmark]) -> Result<()> {
    ensure!(
        groups.len() <= MAX_GROUPS && items.len() <= MAX_ITEMS,
        "Too many bookmarks or groups"
    );
    ensure!(
        !groups.is_empty() || !items.is_empty(),
        "No supported bookmarks or groups"
    );
    Ok(())
}

pub(super) fn preview(path: &Path, book: &Book) -> Result<Preview> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && meta.len() <= MAX_BYTES as u64,
        "Invalid bookmark file"
    );
    // Electerm exports may contain credentials. Do not include source values
    // or parser diagnostics in errors, and discard the buffer after conversion.
    let mut bytes = Zeroizing::new(Vec::new());
    File::open(path)?
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "Bookmark file too large");
    let input = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let mut result = match Book::decode(input) {
        Ok((groups, items)) => Preview {
            groups,
            items,
            ..Default::default()
        },
        Err(_) => electerm::parse(input)?,
    };
    limits(&result.groups, &result.items)?;

    let existing: HashSet<_> = book.groups().iter().collect();
    result.groups.retain(|group| !existing.contains(group));
    let mut names = HashMap::<&str, Names>::new();
    for item in book.items() {
        names
            .entry(&item.group)
            .or_default()
            .0
            .insert(item.name.clone(), 2);
    }
    let incoming = std::mem::take(&mut result.items);
    let mut seen: HashSet<_> = book.items().iter().map(identity).collect();
    for item in &incoming {
        if !seen.insert(identity(item)) {
            result.duplicates += 1;
            continue;
        }
        let mut added = item.clone();
        added.name = names.entry(&item.group).or_default().unique(&item.name);
        result.items.push(added);
    }
    Ok(result)
}

pub(super) fn export(path: &Path, book: &Book) -> Result<()> {
    limits(book.groups(), book.items())?;
    let bytes = book.encode()?;
    ensure!(bytes.len() <= MAX_BYTES, "Bookmark backup too large");
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}
