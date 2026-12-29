use super::super::store::{Bookmark, JumpBookmark};
use super::*;
use russh::keys::{Algorithm, ssh_key::LineEnding};
use serde_json::Value;

mod restore;

fn key() -> PrivateKey {
    PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap()
}

fn add_bookmark(root: &Path, host_key: &Path, jump_key: &Path) -> Book {
    let mut book = Book::open(root.join("bookmarks.json")).unwrap();
    book.append(
        vec!["空组".into()],
        vec![Bookmark {
            name: "QA".into(),
            address: "host.test:2222".into(),
            username: "user".into(),
            key_path: Some(host_key.to_owned()),
            group: "team/test".into(),
            directory: "/srv/app".into(),
            terminal: crate::bookmarks::terminal::TerminalOverrides {
                keepalive: Some(0),
                bell: Some(crate::preferences::interaction::Bell::Visual),
                ..Default::default()
            },
            jump: Some(JumpBookmark {
                address: "gateway.test".into(),
                username: "jump".into(),
                key_path: Some(jump_key.to_owned()),
            }),
        }],
    )
    .unwrap();
    book
}

#[test]
fn export_includes_only_tem_data_and_explicitly_selected_keys() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("TEM");
    let output = dir.path().join("protected.temvault");
    let selected = dir.path().join("跳板机");
    let omitted = dir.path().join("unselected");
    key().write_openssh_file(&selected, LineEnding::LF).unwrap();
    let book = add_bookmark(&root, &omitted, &selected);
    fs::write(root.join("language"), b"en").unwrap();
    let trusted = root.join("host-keys");
    fs::create_dir(&trusted).unwrap();
    let filename = format!("{}.pub", "a3".repeat(32));
    let public = key().public_key().to_openssh().unwrap();
    fs::write(trusted.join(&filename), format!("{public}\n")).unwrap();
    fs::write(trusted.join(format!("{}.pub", "A".repeat(64))), &public).unwrap();
    fs::write(
        trusted.join(format!("{}.pub", "b".repeat(64))),
        format!("{public} comment\n"),
    )
    .unwrap();
    fs::write(
        trusted.join(format!("{}.pub", "c".repeat(64))),
        format!("{public}\n{public}"),
    )
    .unwrap();
    for name in [
        "session.log",
        "history",
        "bookmarks.lock",
        "old-backup",
        "host-keys/debug.pub",
    ] {
        fs::write(root.join(name), b"never include this").unwrap();
    }
    let vault =
        CredentialsVault::create(root.join("credentials.temvault"), "vault test password").unwrap();
    vault.set("gateway", "jump", "secret test value").unwrap();
    vault.set("target", "user", "口令\n\"test").unwrap();
    assert!(export(&root, &output, "test", &[], None).is_err());
    assert!(export(dir.path(), &output, "test", &[], Some(&vault)).is_err());
    assert!(!output.exists());
    let password = "portable data password";
    export(
        &root,
        &output,
        password,
        std::slice::from_ref(&selected),
        Some(&vault),
    )
    .unwrap();
    assert!(export(&root, &output, password, &[], Some(&vault)).is_err());
    assert!(!String::from_utf8_lossy(&fs::read(&output).unwrap()).contains("secret test value"));
    let (_, bytes) = VaultFile::open(output, password).unwrap();
    assert!(
        !std::str::from_utf8(&bytes)
            .unwrap()
            .contains("never include this")
    );
    let data: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(data["format"], "tem-user-data");
    assert_eq!(data["version"], 2);
    assert_eq!(data["settings"]["language"], "en");
    assert_eq!(
        data["bookmarks"],
        serde_json::from_slice::<Value>(&book.encode().unwrap()).unwrap()
    );
    assert_eq!(data["host_keys"].as_object().unwrap().len(), 1);
    assert_eq!(data["host_keys"][&filename], public);
    assert_eq!(
        data["credentials"]["gateway"]["secret"],
        "secret test value"
    );
    assert_eq!(data["credentials"]["target"]["secret"], "口令\n\"test");
    assert_eq!(data["private_keys"].as_object().unwrap().len(), 1);
    assert!(
        data["private_keys"][selected.to_str().unwrap()] == fs::read_to_string(&selected).unwrap()
    );
}

#[test]
fn empty_profile_has_defaults_and_no_credentials_or_external_files() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("empty.temvault");
    export(dir.path(), &output, "test", &[], None).unwrap();
    let (_, bytes) = VaultFile::open(output, "test").unwrap();
    let data: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(data["settings"]["language"], "system");
    assert_eq!(data["settings"]["startup"], "welcome");
    assert_eq!(data["settings"]["appearance"]["scheme"], "auto");
    assert_eq!(data["settings"]["appearance"]["blink"], true);
    assert!(data["bookmarks"]["items"].as_array().unwrap().is_empty());
    assert!(data["host_keys"].as_object().unwrap().is_empty());
    assert!(data["credentials"].is_null());
    assert!(data["private_keys"].as_object().unwrap().is_empty());
}

#[test]
fn refuses_unreferenced_files_wrong_types_oversized_keys_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("TEM");
    let output = dir.path().join("invalid.temvault");
    let path = dir.path().join("key");
    let other = dir.path().join("unrelated");
    key().write_openssh_file(&other, LineEnding::LF).unwrap();
    let book = add_bookmark(&root, &path, &root);
    let rejected = |p: &PathBuf| {
        assert!(export(&root, &output, "test", std::slice::from_ref(p), None).is_err());
        assert!(!output.exists());
    };
    rejected(&other);
    rejected(&root);
    rejected(&path);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&other, &path).unwrap();
        rejected(&path);
        fs::remove_file(&path).unwrap();
    }
    fs::write(&path, b"plain text").unwrap();
    rejected(&path);
    fs::File::create(&path)
        .unwrap()
        .set_len(KEY_LIMIT + 1)
        .unwrap();
    rejected(&path);
    let mut bytes = Vec::new();
    keys::encode_pkcs8_pem_encrypted(&key(), b"fixture", 10_000, &mut bytes).unwrap();
    fs::write(&path, bytes).unwrap();
    assert_eq!(
        selected_keys(&book, &[path.clone(), path]).unwrap().len(),
        1
    );
}
