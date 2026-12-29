use super::*;
use tempfile::tempdir;

const PASSWORD: &str = "synthetic master phrase 中文";
const BEFORE: &[u8] = br#"{"account":"synthetic-user","password":"synthetic-password"}"#;
const AFTER: &[u8] = b"new synthetic credentials";

#[test]
fn copy_alone_unlocks_and_rewrites_use_a_new_nonce() {
    let dir = tempdir().unwrap();
    let other = tempdir().unwrap();
    let path = dir.path().join("vault.tem");
    let copy = other.path().join("renamed.tem");
    let vault = VaultFile::create(path.clone(), PASSWORD, BEFORE).unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    let initial = fs::read(&path).unwrap();
    for secret in [
        PASSWORD.as_bytes(),
        b"synthetic-user",
        b"synthetic-password",
    ] {
        assert!(!initial.windows(secret.len()).any(|part| part == secret));
    }
    assert!(VaultFile::create(path.clone(), PASSWORD, AFTER).is_err());
    assert_eq!(fs::read(&path).unwrap(), initial);
    fs::copy(&path, &copy).unwrap();
    drop(vault);
    drop(dir);

    assert!(VaultFile::open(copy.clone(), "wrong password").is_err());
    assert_eq!(fs::read(&copy).unwrap(), initial);
    let (moved, plaintext) = VaultFile::open(copy.clone(), PASSWORD).unwrap();
    assert_eq!(plaintext.as_slice(), BEFORE);
    moved.replace(&plaintext, BEFORE).unwrap();
    let saved = fs::read(&copy).unwrap();
    assert_eq!(saved[..SALT_END], initial[..SALT_END]);
    assert_ne!(saved[SALT_END..HEADER_LEN], initial[SALT_END..HEADER_LEN]);
    assert_ne!(saved[HEADER_LEN..], initial[HEADER_LEN..]);
    moved.replace(BEFORE, AFTER).unwrap();
    assert_eq!(moved.read().unwrap().as_slice(), AFTER);
    drop(moved);
    let (_, reopened) = VaultFile::open(copy, PASSWORD).unwrap();
    assert_eq!(reopened.as_slice(), AFTER);
}

#[test]
fn parallel_writers_cannot_overwrite_the_accepted_snapshot() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    let vault = VaultFile::create(path.clone(), PASSWORD, BEFORE).unwrap();
    let held = open_regular(&path.with_added_extension("lock"), true).unwrap();
    held.try_lock().unwrap();
    assert!(vault.replace(BEFORE, AFTER).is_err());
    drop(held);

    let alternate = b"another synthetic record";
    let winner: &[u8] = std::thread::scope(|scope| {
        let first = scope.spawn(|| vault.replace(BEFORE, AFTER));
        let second = scope.spawn(|| vault.replace(BEFORE, alternate));
        match (first.join().unwrap(), second.join().unwrap()) {
            (Ok(()), Err(_)) => AFTER,
            (Err(_), Ok(())) => alternate.as_slice(),
            _ => panic!("Only one writer should commit"),
        }
    });
    let accepted = fs::read(&path).unwrap();
    assert!(vault.replace(BEFORE, b"stale").is_err());
    assert_eq!(fs::read(&path).unwrap(), accepted);
    assert_eq!(vault.read().unwrap().as_slice(), winner);

    fs::remove_file(&path).unwrap();
    assert!(vault.replace(winner, AFTER).is_err());
    assert!(!path.exists());
}

#[test]
fn malformed_tampered_and_oversized_vaults_are_never_rewritten() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    assert!(VaultFile::create(path.clone(), "  ", BEFORE).is_err());
    assert!(!path.exists());
    assert!(VaultFile::open(dir.path().to_owned(), PASSWORD).is_err());
    let vault = VaultFile::create(path.clone(), PASSWORD, BEFORE).unwrap();
    let valid = fs::read(&path).unwrap();
    for offset in [
        0,
        FORMAT.len() - 1,
        SALT_END - 1,
        HEADER_LEN - 1,
        HEADER_LEN,
        valid.len() - 1,
    ] {
        let mut damaged = valid.clone();
        damaged[offset] ^= 1;
        fs::write(&path, &damaged).unwrap();
        assert!(vault.read().is_err());
        assert!(vault.replace(BEFORE, AFTER).is_err());
        assert_eq!(fs::read(&path).unwrap(), damaged);
    }
    fs::write(&path, &valid[..HEADER_LEN + TAG_LEN - 1]).unwrap();
    assert!(VaultFile::open(path.clone(), PASSWORD).is_err());
    let size = (MAX_BYTES + HEADER_LEN + TAG_LEN + 1) as u64;
    File::create(&path).unwrap().set_len(size).unwrap();
    assert!(VaultFile::open(path.clone(), PASSWORD).is_err());
    assert!(vault.replace(BEFORE, AFTER).is_err());
    assert_eq!(fs::metadata(&path).unwrap().len(), size);
}

#[cfg(any(unix, windows))]
#[test]
fn vault_and_lock_links_are_rejected() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;

    let dir = tempdir().unwrap();
    let path = dir.path().join("vault");
    let target = dir.path().join("other");
    let vault = VaultFile::create(path.clone(), PASSWORD, BEFORE).unwrap();
    fs::rename(&path, &target).unwrap();
    let linked = symlink(&target, &path);
    // Windows may require Developer Mode or the Create symbolic links privilege.
    #[cfg(windows)]
    if linked
        .as_ref()
        .is_err_and(|e| e.raw_os_error() == Some(1314))
    {
        return;
    }
    linked.unwrap();
    assert!(VaultFile::open(path.clone(), PASSWORD).is_err());
    assert!(vault.read().is_err());
    assert!(VaultFile::create(path.clone(), PASSWORD, AFTER).is_err());
    fs::remove_file(&path).unwrap();
    fs::rename(&target, &path).unwrap();
    symlink(&path, path.with_added_extension("lock")).unwrap();
    assert!(vault.replace(BEFORE, AFTER).is_err());
    assert_eq!(vault.read().unwrap().as_slice(), BEFORE);
}
