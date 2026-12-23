//! An explicit data inventory, never a recursive copy of the application directory.
mod restore;
#[cfg(test)]
mod tests;
mod transaction;

pub(super) use restore::Restore;
pub(super) use transaction::RollbackFailed;

use super::{
    store::Book,
    vault::CredentialsVault,
    vault_file::{MAX_BYTES as ARCHIVE_LIMIT, VaultFile, open_regular},
};
use anyhow::{Result, ensure};
use pkcs8::{EncryptedPrivateKeyInfoRef, der::pem::Decoder};
use russh::keys::{self, PrivateKey, PublicKey};
use serde::Serialize;
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, Metadata},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const KEY_LIMIT: u64 = 1024 * 1024;

#[derive(Serialize)]
struct Archive<'a> {
    format: &'static str,
    version: u8,
    language: &'static str,
    bookmarks: &'a RawValue,
    host_keys: BTreeMap<String, String>,
    credentials: Option<&'a RawValue>,
    private_keys: BTreeMap<&'a Path, Zeroizing<String>>,
}

fn metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

fn read_text(path: &Path, limit: u64) -> Result<Zeroizing<String>> {
    let valid = |m: &Metadata| m.is_file() && !link(m) && m.len() <= limit;
    ensure!(valid(&fs::symlink_metadata(path)?), "Invalid data file");
    let file = open_regular(path, false)?;
    let meta = file.metadata()?;
    ensure!(valid(&meta), "Invalid open file");
    let mut text = Zeroizing::new(String::with_capacity(meta.len() as usize + 1));
    file.take(meta.len() + 1).read_to_string(&mut text)?;
    ensure!(
        text.len() as u64 == meta.len(),
        "File changed during export"
    );
    Ok(text)
}

fn host_key_name(name: &str) -> bool {
    name.strip_suffix(".pub").is_some_and(|hash| {
        hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn host_keys(dir: &Path) -> Result<BTreeMap<String, String>> {
    let mut keys = BTreeMap::new();
    let Some(meta) = metadata(dir)? else {
        return Ok(keys);
    };
    ensure!(meta.is_dir() && !link(&meta), "Invalid host key directory");
    let mut total = 0;
    for item in fs::read_dir(dir)? {
        let item = item?;
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        if !host_key_name(&name) {
            continue;
        }
        let meta = item.metadata()?;
        if !meta.is_file() || link(&meta) || meta.len() > KEY_LIMIT {
            continue;
        }
        let text = read_text(&item.path(), KEY_LIMIT)?;
        let Ok(key) = PublicKey::from_openssh(&text) else {
            continue;
        };
        if !key.comment().is_empty() || text.lines().count() != 1 {
            continue;
        }
        // Serialize the parsed key, never arbitrary bytes next to a public key.
        let public = key.to_openssh()?;
        total += name.len() + public.len();
        ensure!(total <= ARCHIVE_LIMIT, "Too many host keys");
        keys.insert(name, public);
    }
    Ok(keys)
}

fn private_key(text: &str) -> bool {
    let text = text.trim();
    // Validate the key envelope without ever requesting or testing a passphrase.
    match text.lines().next() {
        Some("-----BEGIN OPENSSH PRIVATE KEY-----") => PrivateKey::from_openssh(text).is_ok(),
        Some("-----BEGIN ENCRYPTED PRIVATE KEY-----") => {
            // russh can write wider lines than the default PEM decoder expects.
            let Ok(mut decoder) = Decoder::new_detect_wrap(text.as_bytes()) else {
                return false;
            };
            let mut der = Zeroizing::new(vec![0; decoder.remaining_len()]);
            decoder.decode(&mut der).is_ok()
                && EncryptedPrivateKeyInfoRef::try_from(der.as_slice()).is_ok()
        }
        Some(line) if line.starts_with("PuTTY-User-Key-File-") => {
            PrivateKey::from_ppk(text, None).is_ok()
        }
        Some(
            line @ ("-----BEGIN RSA PRIVATE KEY-----"
            | "-----BEGIN EC PRIVATE KEY-----"
            | "-----BEGIN PRIVATE KEY-----"),
        ) => {
            text.ends_with(&line.replace("BEGIN", "END"))
                && text.matches("-----END ").count() == 1
                && matches!(
                    keys::decode_secret_key(text, None),
                    Ok(_) | Err(keys::Error::KeyIsEncrypted)
                )
        }
        _ => false,
    }
}

fn selected_keys<'a>(
    book: &'a Book,
    paths: &'a [PathBuf],
) -> Result<BTreeMap<&'a Path, Zeroizing<String>>> {
    let mut keys = BTreeMap::new();
    let referenced: HashSet<_> = book
        .items()
        .iter()
        .flat_map(|b| {
            [
                b.key_path.as_deref(),
                b.jump.as_ref().and_then(|j| j.key_path.as_deref()),
            ]
        })
        .flatten()
        .collect();
    let mut total = 0;
    // Restore owns these files and replaces them on the next import. A new
    // backup must remain portable even when no external keys were selected.
    let dir = book.directory().join("restored-keys");
    let managed = referenced.iter().copied().filter(|path| {
        path.parent() == Some(dir.as_path())
            && path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(transaction::managed_key)
    });
    for path in paths.iter().map(PathBuf::as_path).chain(managed) {
        ensure!(referenced.contains(path), "Unreferenced private key");
        if path.parent() == Some(dir.as_path()) {
            ensure!(
                metadata(&dir)?.is_some_and(|m| m.is_dir() && !link(&m)),
                "Invalid key directory"
            );
        }
        if keys.contains_key(path) {
            continue;
        }
        let text = read_text(path, KEY_LIMIT)?;
        ensure!(private_key(&text), "Invalid or unsupported private key");
        total += text.len();
        ensure!(total <= ARCHIVE_LIMIT, "Too many private keys");
        keys.insert(path, text);
    }
    Ok(keys)
}

// Size the plaintext once so growing a Vec cannot leave copies in freed allocations.
#[derive(Default)]
struct Measure(usize);

impl Write for Measure {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > ARCHIVE_LIMIT - self.0 {
            return Err(io::Error::other("Archive too large"));
        }
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn export(
    root: &Path,
    destination: &Path,
    password: &str,
    keys: &[PathBuf],
    vault: Option<&CredentialsVault>,
) -> Result<()> {
    ensure!(
        metadata(root)?.is_none_or(|m| m.is_dir() && !link(&m)),
        "Invalid data directory"
    );
    let _profile = root
        .exists()
        .then(|| crate::profile::shared(root))
        .transpose()?;
    let vault_path = root.join("credentials.temvault");
    if let Some(meta) = metadata(&vault_path)? {
        ensure!(
            meta.is_file() && !link(&meta) && vault.is_some(),
            "Unlock the credential vault first"
        );
    }
    if let Some(vault) = vault {
        ensure!(
            vault.path() == vault_path,
            "Credential vault belongs to another directory"
        );
    }
    let path = root.join("bookmarks.json");
    ensure!(
        metadata(&path)?
            .is_none_or(|m| m.is_file() && !link(&m) && m.len() <= ARCHIVE_LIMIT as u64),
        "Invalid bookmarks"
    );
    let book = Book::open(path)?;
    let bookmarks = Zeroizing::new(book.encode()?);
    let language = root.join("language");
    let language = if metadata(&language)?.is_none() {
        "zh-CN"
    } else {
        match read_text(&language, 32)?.trim() {
            "en" => "en",
            "zh-CN" => "zh-CN",
            _ => anyhow::bail!("Invalid language setting"),
        }
    };
    let credentials = vault.map(CredentialsVault::snapshot).transpose()?;
    let archive = Archive {
        format: "tem-user-data",
        version: 1,
        language,
        bookmarks: serde_json::from_slice(&bookmarks)?,
        host_keys: host_keys(&root.join("host-keys"))?,
        credentials: credentials
            .as_ref()
            .map(|data| serde_json::from_slice(data))
            .transpose()?,
        private_keys: selected_keys(&book, keys)?,
    };
    let mut size = Measure::default();
    serde_json::to_writer(&mut size, &archive)?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(size.0));
    serde_json::to_writer(&mut *bytes, &archive)?;
    VaultFile::create(destination.to_path_buf(), password, &bytes)?;
    Ok(())
}
