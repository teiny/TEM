use std::{
    fmt::Write as _,
    fs,
    io::{ErrorKind, Write as _},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use russh::keys::PublicKey;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use super::Endpoint;

#[derive(Clone)]
pub(crate) struct HostStore {
    dir: PathBuf,
}

impl HostStore {
    pub(crate) fn local() -> Option<Self> {
        Some(Self::new(
            dirs::data_local_dir()?.join("TEM").join("host-keys"),
        ))
    }

    pub(crate) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub(super) fn path(&self, endpoint: &Endpoint) -> PathBuf {
        let mut name = String::with_capacity(68);
        for byte in Sha256::digest(endpoint.to_string().as_bytes()) {
            write!(name, "{byte:02x}").unwrap();
        }
        name.push_str(".pub");
        self.dir.join(name)
    }

    pub(super) fn load(&self, endpoint: &Endpoint) -> Result<Option<PublicKey>> {
        let _profile = self.profile_guard(false)?;
        match fs::symlink_metadata(&self.dir) {
            Ok(meta) => ensure!(meta.is_dir(), "Invalid SSH host key directory"),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).context("Cannot inspect SSH host key directory"),
        }

        let path = self.path(endpoint);
        match fs::symlink_metadata(&path) {
            Ok(meta) => ensure!(meta.is_file(), "Invalid SSH host key file for {endpoint}"),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).context("Cannot inspect SSH host key"),
        }

        // Once a record exists, a failed read must never become a first-use prompt.
        let text = fs::read_to_string(path).context("Cannot read SSH host key")?;
        let key = PublicKey::from_openssh(&text).context("Invalid stored SSH host key")?;
        ensure!(
            key.comment().is_empty() && text.lines().count() == 1,
            "Unexpected data in SSH host key file for {endpoint}"
        );
        Ok(Some(key))
    }

    fn profile_guard(&self, writing: bool) -> Result<Option<crate::profile::ProfileLock>> {
        let Some(root) = self
            .dir
            .parent()
            .filter(|_| self.dir.ends_with("host-keys"))
        else {
            return Ok(None);
        };
        if writing || root.join("profile.lock").try_exists()? {
            return crate::profile::shared(root).map(Some);
        }
        Ok(None)
    }

    pub(super) fn save(&self, endpoint: &Endpoint, key: &PublicKey) -> Result<()> {
        fs::create_dir_all(&self.dir).context("Cannot create SSH host key directory")?;
        let _profile = self.profile_guard(true)?;
        ensure!(
            fs::symlink_metadata(&self.dir)?.is_dir(),
            "Invalid SSH host key directory"
        );
        let mut file = NamedTempFile::new_in(&self.dir)?;
        let public = PublicKey::from(key.key_data().clone());
        writeln!(file, "{}", public.to_openssh()?)?;
        file.as_file().sync_all()?;

        // Another connection may have completed first-use confirmation meanwhile.
        match file.persist_noclobber(self.path(endpoint)) {
            Ok(_) => Ok(()),
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
                ensure!(
                    self.load(endpoint)?.as_ref() == Some(&public),
                    "A different SSH host key is already stored for {endpoint}"
                );
                Ok(())
            }
            Err(e) => Err(e.error).context("Cannot save SSH host key"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Barrier, thread};

    use russh::keys::{Algorithm, PrivateKey};

    use super::*;

    fn public_key() -> PublicKey {
        PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)
            .unwrap()
            .public_key()
            .clone()
    }

    #[test]
    fn lookup_is_read_only_and_trust_is_scoped_to_host_and_port() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("hosts");
        let store = HostStore::new(dir.clone());
        let endpoint = Endpoint::parse("example.com:22").unwrap();
        assert_eq!(store.load(&endpoint).unwrap(), None);
        assert!(!dir.exists());

        let key = public_key();
        store.save(&endpoint, &key).unwrap();
        let reopened = HostStore::new(dir);
        assert_eq!(reopened.load(&endpoint).unwrap(), Some(key.clone()));
        assert_eq!(
            fs::read_to_string(reopened.path(&endpoint)).unwrap(),
            format!("{}\n", key.to_openssh().unwrap())
        );
        for address in ["example.com:2222", "other.example.com:22", "[::1]:22"] {
            assert_eq!(
                reopened.load(&Endpoint::parse(address).unwrap()).unwrap(),
                None
            );
        }
    }

    #[test]
    fn restore_lock_prevents_recording_or_reading_half_replaced_trust() {
        let root = tempfile::tempdir().unwrap();
        let store = HostStore::new(root.path().join("host-keys"));
        let endpoint = Endpoint::parse("restore.example.org").unwrap();
        let key = public_key();
        let guard = crate::profile::exclusive(root.path()).unwrap();
        assert!(store.save(&endpoint, &key).is_err());
        assert!(store.load(&endpoint).is_err());
        assert!(!store.path(&endpoint).exists());
        drop(guard);
        store.save(&endpoint, &key).unwrap();
        assert_eq!(store.load(&endpoint).unwrap(), Some(key));
    }

    #[test]
    fn concurrent_first_use_cannot_replace_the_winning_key() {
        let temp = tempfile::tempdir().unwrap();
        let store = HostStore::new(temp.path().join("hosts"));
        let endpoint = Endpoint::parse("example.com:22").unwrap();
        let keys = [public_key(), public_key()];
        let gate = Barrier::new(2);
        let results = thread::scope(|scope| {
            let workers = keys.each_ref().map(|key| {
                let gate = &gate;
                let store = store.clone();
                let endpoint = &endpoint;
                scope.spawn(move || {
                    gate.wait();
                    store.save(endpoint, key)
                })
            });
            workers.map(|worker| worker.join().unwrap())
        });

        assert_ne!(results[0].is_ok(), results[1].is_ok());
        let winner = usize::from(results[1].is_ok());
        store.save(&endpoint, &keys[winner]).unwrap();
        assert!(store.save(&endpoint, &keys[1 - winner]).is_err());
        assert_eq!(store.load(&endpoint).unwrap().as_ref(), Some(&keys[winner]));
        assert_eq!(fs::read_dir(&store.dir).unwrap().count(), 1);
    }

    #[test]
    fn invalid_record_and_unusable_directory_fail_closed() {
        let temp = tempfile::tempdir().unwrap();
        let store = HostStore::new(temp.path().to_owned());
        let endpoint = Endpoint::parse("example.com:22").unwrap();
        let path = store.path(&endpoint);
        fs::write(&path, "broken").unwrap();
        let blocked = HostStore::new(path.clone());
        for target in [store, blocked] {
            assert!(target.load(&endpoint).is_err());
            assert!(target.save(&endpoint, &public_key()).is_err());
        }
        assert_eq!(fs::read_to_string(path).unwrap(), "broken");
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_is_not_an_unknown_host() {
        let temp = tempfile::tempdir().unwrap();
        let store = HostStore::new(temp.path().to_owned());
        let endpoint = Endpoint::parse("example.com:22").unwrap();
        let missing = temp.path().join("missing");
        std::os::unix::fs::symlink(&missing, store.path(&endpoint)).unwrap();
        assert!(store.load(&endpoint).is_err());
        assert!(store.save(&endpoint, &public_key()).is_err());
        assert!(!missing.exists());
    }
}
