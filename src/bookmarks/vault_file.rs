//! Portable credential storage. Version 1 is the authenticated header
//! (magic + version, 16-byte salt, 12-byte nonce), ciphertext, 16-byte tag.
//! KDF parameters are fixed by the version, never supplied by the input file.

use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use aes_gcm::{AeadInOut, Aes256Gcm, KeyInit};
use anyhow::{Context, Result, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::{TryRng, rngs::SysRng};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

const FORMAT: &[u8; 8] = b"TEMVLT\0\x01";
const SALT_END: usize = FORMAT.len() + 16;
const HEADER_LEN: usize = SALT_END + 12;
const TAG_LEN: usize = 16;
pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024;
type Header = [u8; HEADER_LEN];

pub(crate) struct VaultFile {
    path: PathBuf,
    salt: [u8; 16],
    // Keep the derived key in one heap allocation as the handle moves.
    key: Zeroizing<Box<[u8]>>,
}

impl VaultFile {
    pub(crate) fn create(path: PathBuf, password: &str, plaintext: &[u8]) -> Result<Self> {
        ensure!(plaintext.len() <= MAX_BYTES, "Vault too large");
        ensure!(
            fs::symlink_metadata(&path).is_err_and(|e| e.kind() == ErrorKind::NotFound),
            "Vault path already exists or is unavailable"
        );
        let mut salt = [0; 16];
        SysRng.try_fill_bytes(&mut salt)?;
        let vault = Self::derive(path, password, salt)?;
        // No sidecar files in an export directory. The final no-clobber
        // operation is authoritative even if the destination appeared meanwhile.
        vault.save(plaintext, false)?;
        Ok(vault)
    }

    pub(crate) fn open(path: PathBuf, password: &str) -> Result<(Self, Zeroizing<Vec<u8>>)> {
        let (header, data) = load(&path)?;
        let salt = header[FORMAT.len()..SALT_END].try_into()?;
        let vault = Self::derive(path, password, salt)?;
        let plaintext = vault.decrypt(&header, data)?;
        Ok((vault, plaintext))
    }

    pub(crate) fn read(&self) -> Result<Zeroizing<Vec<u8>>> {
        let (header, data) = load(&self.path)?;
        self.decrypt(&header, data)
    }

    pub(crate) fn replace(&self, expected: &[u8], plaintext: &[u8]) -> Result<()> {
        ensure!(plaintext.len() <= MAX_BYTES, "Vault too large");
        // A replacement changes the file identity. Lock a stable sibling
        // throughout the authenticated read, snapshot comparison and rename.
        let lock = open_regular(&self.path.with_added_extension("lock"), true)?;
        lock.try_lock()?;
        ensure!(self.read()?.as_slice() == expected, "Vault changed");
        self.save(plaintext, true)
    }

    fn derive(path: PathBuf, password: &str, salt: [u8; 16]) -> Result<Self> {
        ensure!(!password.trim().is_empty(), "Empty vault password");
        let params = Params::new(64 * 1024, 3, 1, Some(32))?;
        let mut key = Zeroizing::new(vec![0u8; 32].into_boxed_slice());
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(
            password.as_bytes(),
            &salt,
            &mut key,
        )?;
        Ok(Self { path, salt, key })
    }

    fn decrypt(&self, header: &Header, mut data: Zeroizing<Vec<u8>>) -> Result<Zeroizing<Vec<u8>>> {
        ensure!(
            header[FORMAT.len()..SALT_END] == self.salt,
            "Vault identity changed"
        );
        let nonce: [u8; 12] = header[SALT_END..].try_into()?;
        Aes256Gcm::new_from_slice(&self.key)?
            .decrypt_in_place(&nonce.into(), header, &mut *data)
            .context("Unable to unlock vault")?;
        Ok(data)
    }

    fn save(&self, plaintext: &[u8], replace: bool) -> Result<()> {
        let mut nonce = [0; 12];
        SysRng.try_fill_bytes(&mut nonce)?;
        let mut header = [0; HEADER_LEN];
        header[..FORMAT.len()].copy_from_slice(FORMAT);
        header[FORMAT.len()..SALT_END].copy_from_slice(&self.salt);
        header[SALT_END..].copy_from_slice(&nonce);

        // Reserve the tag up front so no plaintext allocation is abandoned
        // during in-place encryption. Only encrypted bytes reach the temp file.
        let mut data = Zeroizing::new(Vec::with_capacity(plaintext.len() + TAG_LEN));
        data.extend_from_slice(plaintext);
        Aes256Gcm::new_from_slice(&self.key)?.encrypt_in_place(
            &nonce.into(),
            &header,
            &mut *data,
        )?;
        let dir = self.path.parent().context("Invalid vault path")?;
        let mut temp = NamedTempFile::new_in(dir)?;
        temp.write_all(&header)?;
        temp.write_all(&data)?;
        temp.as_file().sync_all()?;
        if replace {
            temp.persist(&self.path).map_err(|e| e.error)?;
        } else {
            temp.persist_noclobber(&self.path).map_err(|e| e.error)?;
        }
        Ok(())
    }
}

pub(crate) fn open_regular(path: &Path, lock: bool) -> Result<File> {
    match fs::symlink_metadata(path) {
        Ok(meta) => ensure!(meta.is_file(), "Invalid vault file"),
        Err(e) if lock && e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut options = OpenOptions::new();
    options.read(true).write(lock).create(lock).truncate(false);
    // Also prevent following a link swapped in after the metadata check.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    ensure!(file.metadata()?.is_file(), "Invalid vault file");
    Ok(file)
}

fn load(path: &Path) -> Result<(Header, Zeroizing<Vec<u8>>)> {
    let mut file = open_regular(path, false)?;
    let size = usize::try_from(file.metadata()?.len())?;
    let overhead = HEADER_LEN + TAG_LEN;
    ensure!(
        (overhead..=overhead + MAX_BYTES).contains(&size),
        "Invalid vault size"
    );
    let mut header = [0; HEADER_LEN];
    file.read_exact(&mut header)?;
    ensure!(header.starts_with(FORMAT), "Unsupported vault format");
    let mut data = Zeroizing::new(vec![0; size - HEADER_LEN]);
    file.read_exact(&mut data)?;
    ensure!(file.read(&mut [0])? == 0, "Vault length changed");
    Ok((header, data))
}

#[cfg(test)]
mod tests;
