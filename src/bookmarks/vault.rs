//! The app holds the derived key only while unlocked. Reload, authenticate
//! and compare the current file for every edit, including credential removal.
use super::vault_file::VaultFile;
use anyhow::{Result, ensure};
use gpui::{App, Global, Task};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    collections::BTreeMap,
    fmt::{self, Write},
    marker::PhantomData,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

mod restore;
pub(super) use restore::RestoreRecords;

// V1 covers both endpoints. Keep the serialized order and spelling of paths
// identical for login and migration, even for a path from another platform.
#[derive(Serialize)]
pub(crate) enum Scope<'a> {
    Direct,
    Jump(&'a str, &'a str, Option<&'a Path>),
    Via(&'a str, &'a str, Option<&'a Path>),
}

impl Scope<'_> {
    pub(crate) fn slot(
        self,
        address: &str,
        username: &str,
        key: Option<&Path>,
    ) -> serde_json::Result<String> {
        let identity = serde_json::to_vec(&(address, username, key, self))?;
        let mut slot = String::from("tem://ssh/v1/");
        for byte in Sha256::digest(identity) {
            write!(&mut slot, "{byte:02x}").unwrap();
        }
        Ok(slot)
    }
}

// A duplicate entry must not silently replace a credential or a key.
pub(super) fn unique_map<'de, D, V>(deserializer: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    struct Unique<V>(PhantomData<V>);

    impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for Unique<V> {
        type Value = BTreeMap<String, V>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an object with unique keys")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((key, value)) = map.next_entry()? {
                if entries.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("Duplicate backup entry"));
                }
            }
            Ok(entries)
        }
    }

    deserializer.deserialize_map(Unique(PhantomData))
}

pub(crate) struct CredentialsVault {
    file: VaultFile,
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Credential {
    username: String,
    secret: Zeroizing<String>,
}

type Records = BTreeMap<String, Credential>;

struct Unlocked {
    vault: Arc<CredentialsVault>,
    last_input: Cell<Instant>,
    // Replacing or locking the vault cancels the old timer. The task itself
    // must not retain a second reference to the unlocked vault.
    _watch: Task<()>,
}
impl Global for Unlocked {}

fn expired(idle: Duration, minutes: u32) -> bool {
    minutes != 0 && idle >= Duration::from_secs(u64::from(minutes) * 60)
}

impl Unlocked {
    fn expired(&self, now: Instant) -> bool {
        expired(
            now.saturating_duration_since(self.last_input.get()),
            crate::preferences::network::current().lock_minutes,
        )
    }
}

pub(crate) fn active(cx: &App) -> Option<Arc<CredentialsVault>> {
    cx.try_global::<Unlocked>()
        .filter(|state| !state.expired(Instant::now()))
        .map(|state| Arc::clone(&state.vault))
}

fn lock(cx: &mut App) {
    if cx.has_global::<Unlocked>() {
        cx.remove_global::<Unlocked>();
        cx.refresh_windows();
    }
}

pub(crate) fn activity(cx: &mut App) {
    activity_at(Instant::now(), cx);
}

fn activity_at(now: Instant, cx: &mut App) {
    if let Some(state) = cx.try_global::<Unlocked>() {
        // The first event after waking from sleep must never revive an expired key.
        if state.expired(now) {
            lock(cx);
        } else {
            state.last_input.set(now);
        }
    }
}

#[cfg(all(test, windows))]
pub(crate) fn activity_after_idle_for_test(idle: Duration, cx: &mut App) {
    activity_at(Instant::now() + idle, cx);
}

pub(crate) fn activate(store: Option<CredentialsVault>, cx: &mut App) {
    let Some(vault) = store else {
        return lock(cx);
    };
    let watch = cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let locked = cx.update(|cx| {
                if cx
                    .try_global::<Unlocked>()
                    .is_none_or(|state| state.expired(Instant::now()))
                {
                    lock(cx);
                    return true;
                }
                false
            });
            if locked {
                break;
            }
        }
    });
    cx.set_global(Unlocked {
        vault: Arc::new(vault),
        last_input: Cell::new(Instant::now()),
        _watch: watch,
    });
}

impl CredentialsVault {
    pub(crate) fn create(path: PathBuf, password: &str) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let _profile = path.parent().map(crate::profile::shared).transpose()?;
        let file = VaultFile::create(path.clone(), password, b"{}")?;
        Ok(Self { path, file })
    }

    pub(super) fn open(path: PathBuf, password: &str) -> Result<Self> {
        let (file, bytes) = VaultFile::open(path.clone(), password)?;
        serde_json::from_slice::<Records>(&bytes)?;
        Ok(Self { file, path })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn snapshot(&self) -> Result<Zeroizing<Vec<u8>>> {
        let body = self.file.read()?;
        serde_json::from_slice::<Records>(&body)?;
        Ok(body)
    }

    pub(crate) fn get(&self, slot: &str) -> Result<Option<(String, Vec<u8>)>> {
        let bytes = self.file.read()?;
        let mut records: Records = serde_json::from_slice(&bytes)?;
        Ok(records
            .remove(slot)
            .map(|c| (c.username, c.secret.as_bytes().to_vec())))
    }

    fn edit(&self, update: impl FnOnce(&mut Records) -> Result<()>) -> Result<()> {
        let original = self.file.read()?;
        let mut records: Records = serde_json::from_slice(&original)?;
        update(&mut records)?;
        let mut bytes = Zeroizing::new(Vec::new());
        serde_json::to_writer(&mut *bytes, &records)?;
        self.file.replace(&original, &bytes)
    }

    pub(crate) fn set(&self, slot: &str, username: &str, password: &str) -> Result<()> {
        ensure!(
            !slot.is_empty() && !username.is_empty() && !password.is_empty(),
            "Empty credential"
        );
        self.edit(|records| {
            records.insert(
                slot.to_owned(),
                Credential {
                    username: username.to_owned(),
                    secret: Zeroizing::new(password.to_owned()),
                },
            );
            Ok(())
        })
    }

    pub(crate) fn forget(&self, slot: &str) -> Result<()> {
        self.edit(|records| {
            ensure!(records.remove(slot).is_some(), "No saved credential");
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vault_lock_respects_disabled_and_exact_idle_boundary() {
        for minutes in [5, 15, 30, 60] {
            let timeout = Duration::from_secs(u64::from(minutes) * 60);
            assert!(!expired(timeout - Duration::from_millis(1), minutes));
            assert!(expired(timeout, minutes));
            assert!(!expired(timeout, 0));
        }
    }

    #[test]
    fn saved_credentials_are_portable_and_scoped_and_can_be_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("credentials.temvault");
        let copy = dir.path().join("copy.temvault");
        let passphrase = "隔离测试 master phrase";
        let first = CredentialsVault::create(path.clone(), passphrase).unwrap();
        first
            .set("direct", "user", "sensitive-test-password")
            .unwrap();
        first.set("jump", "other", "密钥口令").unwrap();
        std::fs::copy(path, &copy).unwrap();
        let second = CredentialsVault::open(copy, passphrase).unwrap();
        assert_eq!(
            second.get("direct").unwrap().unwrap().1,
            b"sensitive-test-password"
        );
        assert!(second.get("other").unwrap().is_none());
        second.forget("direct").unwrap();
        assert!(second.get("direct").unwrap().is_none());
        assert!(first.get("direct").unwrap().is_some());
        assert_eq!(
            second.get("jump").unwrap().unwrap().1,
            "密钥口令".as_bytes()
        );
    }
}
