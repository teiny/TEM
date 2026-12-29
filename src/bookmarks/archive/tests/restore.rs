use super::*;
use crate::bookmarks::vault::Scope;
use crate::preferences::{self, ExitPolicy, Language, LastTab, Settings, Shell, Startup};
use serde_json::json;

const BACKUP: &str = "temporary backup 密码";
const MASTER: &str = "different target master";

fn blank() -> Value {
    json!({
        "version": 1, "format": "tem-user-data", "language": "zh-CN",
        "bookmarks": {"version":1, "items":[], "groups":[]},
        "credentials": null, "host_keys": {}, "private_keys": {}
    })
}

fn preview(root: &Path, data: &Value) -> Result<Restore> {
    Restore::decode(root, &serde_json::to_vec(data)?)
}

#[test]
fn encrypted_round_trip_rekeys_credentials_and_migrates_both_logins() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("source");
    let target = dir.path().join("target");
    let bundle = dir.path().join("backup.tem");
    let first = source.join("identity");
    let second = source.join("jump");
    let old = add_bookmark(&source, &first, &second);
    let b = &old.items()[0];
    let j = b.jump.as_ref().unwrap();
    let vault = CredentialsVault::create(source.join("credentials.temvault"), "original master")?;
    let slot =
        Scope::Via(&j.address, "jump", Some(&second)).slot(&b.address, "user", Some(&first))?;
    vault.set(&slot, "user", "private fixture passphrase")?;
    let identity = key();
    identity.write_openssh_file(&first, LineEnding::LF)?;
    let name = format!("{}.pub", "a".repeat(64));
    let public = key().public_key().to_openssh()?;
    fs::create_dir(source.join("host-keys"))?;
    fs::write(source.join("host-keys").join(&name), &public)?;
    let settings = Settings {
        language: Language::English,
        startup: Startup::Bookmarks,
        directory: dir.path().display().to_string(),
        shell: Shell::Custom,
        custom_shell: dir.path().join("外部程序").display().to_string(),
        exit: ExitPolicy::Always,
        last_tab: LastTab::Welcome,
        appearance: preferences::appearance::Appearance {
            theme: preferences::appearance::Theme::Light,
            scheme: preferences::appearance::Scheme::Dracula,
            font: "Test Mono".into(),
            size: 22,
            line_height: 150,
            zoom: 130,
            opacity: 80,
            blink: true,
            cursor: preferences::appearance::Cursor::Underline,
        },
        interaction: preferences::interaction::Interaction {
            copy_on_select: true,
            history: 8000,
            ..Default::default()
        },
        network: preferences::network::Network {
            connect_timeout: 20,
            lock_minutes: 5,
            hide_address: true,
            ..Default::default()
        },
        files: preferences::files::Files {
            remote: "/example".into(),
            hide_hidden: true,
            ..Default::default()
        },
        restore_session: true,
        ..Settings::default()
    };
    fs::write(
        source.join(preferences::FILE),
        serde_json::to_vec(&settings)?,
    )?;
    fs::write(source.join("session.log"), "ignored")?;
    export(
        &source,
        &bundle,
        BACKUP,
        std::slice::from_ref(&first),
        Some(&vault),
    )?;

    assert!(Restore::preview(&target, &bundle, "wrong password").is_err());
    let mut p = Restore::preview(&target, &bundle, BACKUP)?;
    assert!(!p.existing && p.has_vault && p.reset_shell && !p.reset_directory);
    let expected = Settings {
        shell: Shell::Default,
        ..settings
    };
    assert_eq!(p.settings, expected);
    assert_eq!(
        (
            p.hosts,
            p.groups,
            p.credentials,
            p.host_keys,
            p.private_keys,
            p.missing_keys
        ),
        (1, 3, 1, 1, 1, 1)
    );
    assert!(!target.exists());
    let replacement = dir.path().join("new-jump");
    key().write_openssh_file(&replacement, LineEnding::LF)?;
    let untouched = fs::read(&replacement)?;
    p.map_path(0, replacement.clone())?;
    // Neither replacing the selected file nor removing the source key after
    // preview can change the data applied on confirmation.
    let mut bytes = fs::read(&bundle)?;
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&bundle, bytes)?;
    assert!(Restore::preview(&target, &bundle, BACKUP).is_err());
    fs::remove_file(&first)?;
    let book = p.apply(MASTER)?;
    assert_eq!(book.groups(), old.groups());
    assert!(!target.join("session.log").exists());
    assert_eq!(preferences::read(&target)?, expected);
    assert_eq!(
        fs::read_to_string(target.join("host-keys").join(name))?.trim(),
        public
    );
    let current = &book.items()[0];
    assert_eq!(current.terminal, b.terminal);
    assert_eq!(current.terminal.keepalive, Some(0));
    let path = current.key_path.as_ref().unwrap();
    assert!(path.starts_with(target.join("restored-keys")));
    assert!(!first.exists());
    assert_eq!(
        PrivateKey::read_openssh_file(path)?.public_key(),
        identity.public_key()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(path)?.permissions().mode() & 0o077, 0);
    }
    assert_eq!(
        current.jump.as_ref().unwrap().key_path.as_ref(),
        Some(&replacement)
    );
    assert_eq!(fs::read(&replacement)?, untouched);
    let next_slot =
        Scope::Via(&j.address, "jump", Some(&replacement)).slot(&b.address, "user", Some(path))?;
    let file = target.join("credentials.temvault");
    assert!(!String::from_utf8_lossy(&fs::read(&file)?).contains("private fixture passphrase"));
    assert!(CredentialsVault::open(file.clone(), BACKUP).is_err());
    let next = CredentialsVault::open(file, MASTER)?;
    assert!(next.get(&slot)?.is_none());
    assert_eq!(
        next.get(&next_slot)?.unwrap().1,
        b"private fixture passphrase"
    );
    assert!(selected_keys(&book, &[])?.contains_key(path.as_path()));
    Ok(())
}

#[test]
fn legacy_backup_overwrites_preferences_but_preserves_its_language() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut old = blank();
    old["language"] = json!("en");
    let path = root.join(preferences::FILE);
    fs::write(&path, r#"{"last_tab":"quit"}"#)?;
    fs::write(root.join("language"), "zh-CN")?;
    let stale = preview(root, &old)?;
    fs::write(&path, r#"{"startup":"welcome"}"#)?;
    assert!(stale.apply("").is_err());
    assert_eq!(preferences::read(root)?.startup, Startup::Welcome);
    preview(root, &old)?.apply("")?;
    assert!(!root.join("language").exists());
    assert_eq!(
        preferences::read(root)?,
        Settings {
            language: Language::English,
            ..Settings::default()
        }
    );
    Ok(())
}

#[test]
fn old_default_palette_follows_the_theme_without_resetting_saved_choices() -> Result<()> {
    use preferences::appearance::{Scheme, Theme};
    let dir = tempfile::tempdir()?;
    let mut data = blank();
    data["version"] = json!(2);
    data.as_object_mut().unwrap().remove("language");
    data["settings"] = json!({
        "language":"zh-CN",
        "startup":"terminal",
        "appearance":{"theme":"light","scheme":"code-dark","blink":false},
    });
    let restored = preview(dir.path(), &data)?.settings;
    assert_eq!(restored.language, Language::Chinese);
    assert_eq!(restored.startup, Startup::Terminal);
    assert_eq!(restored.appearance.theme, Theme::Light);
    assert_eq!(restored.appearance.scheme, Scheme::Auto);
    assert!(!restored.appearance.blink);
    data["settings"]["appearance"]["scheme"] = json!("dracula");
    let explicit = preview(dir.path(), &data)?.settings;
    assert_eq!(explicit.appearance.scheme, Scheme::Dracula);
    Ok(())
}

#[test]
fn incompatible_paths_use_home_and_invalid_preferences_are_rejected() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut data = blank();
    data["version"] = json!(2);
    data.as_object_mut().unwrap().remove("language");
    data["settings"] = json!({
        "language":"system",
        "directory": dir.path().join("missing"),
    });
    let p = preview(dir.path(), &data)?;
    assert!(p.reset_directory && p.settings.directory.is_empty());
    assert_eq!(p.settings.language, Language::System);
    data["settings"] = json!({"shell":"cmd"});
    let p = preview(dir.path(), &data)?;
    assert_eq!(p.reset_shell, !cfg!(windows));
    assert_eq!(
        p.settings.shell,
        if cfg!(windows) {
            Shell::Cmd
        } else {
            Shell::Default
        }
    );
    for bad in [
        json!({"shell":"invalid"}),
        json!({"shell":"custom"}),
        json!({"custom_shell":"relative"}),
        json!({"directory":"/bad\npath"}),
        json!({"logs":true}),
        json!(null),
    ] {
        data["settings"] = bad;
        assert!(preview(dir.path(), &data).is_err());
    }
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    Ok(())
}

#[test]
fn overwrite_removes_old_profile_only_and_ignores_logs() -> Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    let trusted = root.join("host-keys");
    fs::create_dir(&trusted)?;
    let old = trusted.join(format!("{}.pub", "b".repeat(64)));
    let old_key = root.join(format!("restored-keys/key-{}", "c".repeat(32)));
    fs::create_dir(root.join("restored-keys"))?;
    for file in [
        &old,
        &old_key,
        &root.join("bookmarks.json"),
        &root.join("credentials.temvault"),
    ] {
        fs::write(file, "old")?;
    }
    for file in [
        "terminal.log",
        "transfer-history",
        "host-keys/log.txt",
        "restored-keys/other",
        "my-key",
    ] {
        fs::write(root.join(file), "leave me")?;
    }
    let p = preview(root, &blank())?;
    assert!(p.existing && !p.has_vault);
    assert!(p.apply("")?.items().is_empty());
    assert!(!old.exists() && !old_key.exists() && !root.join("credentials.temvault").exists());
    for file in [
        "terminal.log",
        "transfer-history",
        "host-keys/log.txt",
        "restored-keys/other",
        "my-key",
    ] {
        assert_eq!(fs::read(root.join(file))?, b"leave me");
    }
    Ok(())
}

#[test]
fn no_writes_on_invalid_data_or_changed_profile() -> Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    let bad = [
        ("version", json!(2)),
        ("format", json!("other")),
        ("language", json!("unknown")),
        ("logs", json!({})),
        ("credentials", json!({"x":{"username":"u","secret":""}})),
        ("private_keys", json!({"../outside": "not a private key"})),
        (
            "host_keys",
            json!({"../outside":key().public_key().to_openssh()?}),
        ),
        (
            "host_keys",
            json!({format!("{}.pub","1".repeat(64)): "bad"}),
        ),
        (
            "bookmarks",
            json!({"version":1, "groups":[".."],"items":[]}),
        ),
        (
            "bookmarks",
            json!({"version":1, "groups":[], "items":[{
                "name":"test", "address":"host", "username":"alice",
                "terminal":{"max_missed":0}
            }]}),
        ),
    ];
    for (field, value) in bad {
        let mut data = blank();
        data[field] = value;
        assert!(preview(root, &data).is_err(), "{field}");
    }
    let mut data = blank();
    data["credentials"] = json!({});
    assert!(preview(root, &data)?.apply("short").is_err());
    data.as_object_mut().unwrap().remove("credentials");
    assert!(preview(root, &data).is_err());
    assert_eq!(fs::read_dir(root)?.count(), 0);
    let p = preview(root, &blank())?;
    fs::write(root.join("language"), "en")?;
    assert!(p.apply("").is_err());
    assert_eq!(fs::read(root.join("language"))?, b"en");
    assert!(!root.join("bookmarks.json").exists());
    Ok(())
}

#[test]
fn foreign_paths_require_selection_and_never_become_write_targets() -> Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    let mut data = blank();
    let foreign = if cfg!(windows) {
        "/home/me/.ssh/key"
    } else {
        r"C:\Users\me\.ssh\key"
    };
    data["bookmarks"]["items"] =
        json!([{"name":"example","address":"example.com:22","username":"qa","key_path":foreign}]);
    let mut p = preview(root, &data)?;
    assert!(p.needs_mapping());
    assert!(p.map_path(0, "relative".into()).is_err());
    let local = root.join("external");
    p.map_path(0, local.clone())?;
    assert!(!p.needs_mapping());
    assert_eq!(p.apply("")?.items()[0].key_path.as_ref(), Some(&local));
    assert!(!local.exists());
    let private = key().to_openssh(LineEnding::LF)?;
    data["private_keys"][foreign.replace('\\', "/")] = json!(private.as_str());
    let p = preview(root, &data)?;
    assert!(!p.needs_mapping());
    assert!(p.apply("")?.items()[0].key_path.as_ref().unwrap().is_file());
    Ok(())
}

#[test]
fn failed_install_reverses_completed_moves() -> Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    fs::write(root.join("bookmarks.json"), "original")?;
    fs::write(root.join("language"), "en")?;
    let before = transaction::inventory(root)?;
    let mut stage = transaction::Staged::new(root)?;
    stage.write("bookmarks.json", b"new")?;
    stage.write("language", b"zh-CN")?;
    // Simulate losing the last staged file, after the first swap succeeds.
    let dir = fs::read_dir(root)?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with(".tem-restore-"))
        .unwrap()
        .path();
    fs::remove_file(dir.join("language"))?;
    assert!(stage.commit(&before).is_err());
    assert_eq!(before, transaction::inventory(root)?);
    assert!(!dir.exists());
    let blocked = preview(root, &blank())?;
    let _reader = crate::profile::shared(root)?;
    assert!(blocked.apply("").is_err());
    assert_eq!(before, transaction::inventory(root)?);
    Ok(())
}

#[cfg(unix)]
#[test]
fn restore_rejects_linked_destinations() -> Result<()> {
    use std::os::unix::fs::symlink;
    let d = tempfile::tempdir()?;
    let other = tempfile::tempdir()?;
    let p = preview(d.path(), &blank())?;
    symlink(other.path(), d.path().join("restored-keys"))?;
    assert!(p.apply("").is_err());
    assert!(preview(d.path(), &blank()).is_err());
    assert_eq!(fs::read_dir(other.path())?.count(), 0);
    Ok(())
}
