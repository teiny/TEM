use super::*;
use crate::bookmarks::store::JumpBookmark;
use serde_json::json;
use tempfile::tempdir;

#[test]
fn electerm_export_keeps_groups_and_one_jump_without_credentials_or_scripts() {
    let tmp = tempdir().unwrap();
    let local = tmp.path().join("local.json");
    let mut book = Book::open(local.clone()).unwrap();
    let input = tmp.path().join("electerm.json");
    let source = json!({
        "bookmarks": [
            {
                "id":"a", "title":"主机", "type":"ssh", "host":"APP.example", "port":"2222",
                "username":"deploy", "startDirectoryRemote":"/srv/服务", "password":"secret",
                "privateKey":"secret", "privateKeyPath":"secret", "passphrase":"secret",
                "startDirectoryLocal":"secret", "quickCommands":["secret"], "runScripts":"secret",
                "connectionHoppings":[{
                    "host":"2001:db8::7", "username":"relay", "password":"secret",
                    "privateKeyPath":"secret", "privateKey":"secret"
                }]
            },
            {"id":"b", "title":"主机", "host":"storage.example", "user":"ops"},
            {"id":"c", "type":"rdp", "host":"windows.example", "username":"admin"}
        ],
        "bookmarkGroups": [
            {"id":"child", "title":"生产", "bookmarkIds":["a","b","c"]},
            {"id":"parent", "title":"团队", "bookmarkGroupIds":["child","empty"]},
            {"id":"empty", "title":"空组", "bookmarkIds":[]}
        ],
        "quickCommands":["secret"]
    });
    fs::write(&input, source.to_string()).unwrap();

    let plan = preview(&input, &book).unwrap();
    assert!(plan.electerm);
    assert_eq!((plan.items.len(), plan.skipped, plan.duplicates), (2, 1, 0));
    assert!(book.items().is_empty() && book.groups().is_empty() && !local.exists());
    book.append(plan.groups, plan.items).unwrap();
    let again = preview(&input, &book).unwrap();
    assert!(again.items.is_empty() && again.groups.is_empty());
    assert_eq!((again.duplicates, again.skipped), (2, 1));

    let backup = tmp.path().join("export.json");
    export(&backup, &book).unwrap();
    let saved = fs::read_to_string(backup).unwrap();
    assert!(!saved.contains("secret"));
    let actual: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        actual,
        json!({
            "version":1,
            "groups":["团队","团队/生产","团队/空组"],
            "items":[
                {"name":"主机", "group":"团队/生产", "address":"app.example:2222",
                 "username":"deploy", "directory":"/srv/服务",
                 "jump":{"address":"[2001:db8::7]:22","username":"relay"}},
                {"name":"主机 (2)", "group":"团队/生产", "address":"storage.example:22", "username":"ops"}
            ]
        })
    );
}

#[test]
fn unsupported_routes_and_unsafe_records_are_skipped_without_falling_back_to_direct_ssh() {
    let tmp = tempdir().unwrap();
    let book = Book::open(tmp.path().join("local.json")).unwrap();
    let input = tmp.path().join("array.json");
    let hop = json!({"host":"relay.example","username":"ops"});
    let rows = json!([
        {"host":"a.example","username":"ops","connectionHoppings":[hop,hop]},
        {"host":"b.example","username":"ops","connectionHoppings":[{"host":"relay.example"}]},
        {"host":"c.example","username":"ops","proxy":"http://proxy.example"},
        {"host":"d.example","username":"ops","enableSsh":false},
        {"host":"e.example","username":"ops","connectionHoppings":[{"host":"relay.example","username":"ops","proxy":"socks5://proxy.example"}]},
        {"host":"f.example","username":"ops","startDirectoryRemote":"../example"},
        {"host":"g.example","username":"ops","title":"\u{202e}unsafe"},
        {"host":"h.example","username":"ops","port":65536},
        {"host":"i.example","username":"ops","port":0},
        {"host":"j.example"},
        {"host":"user:password@example","username":"ops"},
        {"host":"good.example","username":"ops","type":"SSH","port":2022}
    ]);
    fs::write(&input, rows.to_string()).unwrap();
    let plan = preview(&input, &book).unwrap();
    assert!(plan.electerm);
    assert_eq!(plan.skipped, rows.as_array().unwrap().len() - 1);
    assert_eq!(plan.items.len(), 1);
    assert_eq!(plan.items[0].address, "good.example:2022");
}

#[test]
fn merge_handles_aliases_duplicate_group_labels_and_multiple_memberships() {
    let tmp = tempdir().unwrap();
    let mut book = Book::open(tmp.path().join("local.json")).unwrap();
    let input = tmp.path().join("incoming.json");
    let single = json!({"title":"Host", "host":"A.example.", "username":"ops"});
    fs::write(&input, format!("\u{feff}{single}")).unwrap();
    let first = preview(&input, &book).unwrap();
    assert!(first.electerm);
    book.append(first.groups, first.items).unwrap();
    let source = json!({
        "bookmarks":[
            {"title":"Alias", "host":"a.example", "username":"ops", "port":22},
            {"title":"Host", "host":"a.example", "username":"admin"},
            {"title":"Other", "host":"A.example", "username":"admin"},
            {"title":"Host", "host":"a.example", "username":"ops", "startDirectoryRemote":"/srv"},
            {"title":"Host", "host":"a.example", "username":"ops", "id":"shared"}
        ],
        "bookmarkGroups":[
            {"id":"one", "title":"Team", "bookmarkIds":["shared"]},
            {"id":"two", "title":"Team", "bookmarkIds":["shared"]}
        ]
    });
    fs::write(&input, source.to_string()).unwrap();
    let plan = preview(&input, &book).unwrap();
    assert_eq!(plan.duplicates, 2);
    assert_eq!(plan.items.len(), 4);
    assert_eq!(plan.items[0].name, "Host (2)");
    assert_eq!(plan.items[1].name, "Host (3)");
    assert_eq!(plan.items[2].group, "Team");
    assert_eq!(plan.items[3].group, "Team (2)");
    assert_eq!(plan.items[3].name, "Host");
    assert_eq!(book.items().len(), 1);
}

#[test]
fn native_backup_preserves_only_selected_paths_and_never_replaces_an_existing_file() {
    let tmp = tempdir().unwrap();
    let mut book = Book::open(tmp.path().join("local.json")).unwrap();
    let key = tmp.path().join("identity");
    fs::write(&key, "synthetic-key-material").unwrap();
    book.append(
        vec!["A/B/empty".into()],
        vec![Bookmark {
            name: "Host".into(),
            address: "test.example".into(),
            username: "ops".into(),
            group: "A/B".into(),
            directory: "/srv".into(),
            terminal: crate::bookmarks::terminal::TerminalOverrides {
                connect_timeout: Some(60),
                max_missed: Some(7),
                ..Default::default()
            },
            key_path: Some(key.clone()),
            jump: Some(JumpBookmark {
                address: "relay.example:2200".into(),
                username: "relay".into(),
                key_path: Some(key),
            }),
        }],
    )
    .unwrap();
    let path = tmp.path().join("backup.json");
    export(&path, &book).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("synthetic-key-material"));
    let mut other = Book::open(tmp.path().join("other.json")).unwrap();
    let plan = preview(&path, &other).unwrap();
    assert!(!plan.electerm);
    assert_eq!(plan.items, book.items());
    assert_eq!(plan.groups, book.groups());
    other.append(plan.groups, plan.items).unwrap();
    assert_eq!(preview(&path, &other).unwrap().duplicates, 1);
    let mut inherited = other.items()[0].clone();
    inherited.terminal = Default::default();
    other.save(Some(0), inherited).unwrap();
    let distinct = preview(&path, &other).unwrap();
    assert_eq!(distinct.duplicates, 0);
    assert_eq!(distinct.items[0].terminal, book.items()[0].terminal);

    fs::write(&path, "existing user file").unwrap();
    assert!(export(&path, &book).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "existing user file");
}

#[test]
fn empty_groups_are_real_data_but_empty_corrupt_or_oversized_files_do_not_preview() {
    let tmp = tempdir().unwrap();
    let book = Book::open(tmp.path().join("local.json")).unwrap();
    let input = tmp.path().join("incoming.json");
    assert!(export(&input, &book).is_err());
    fs::write(
        &input,
        r#"{"bookmarks":[],"bookmarkGroups":[{"id":"g","title":"Empty"}]}"#,
    )
    .unwrap();
    let plan = preview(&input, &book).unwrap();
    assert_eq!(plan.groups, ["Empty"]);
    assert!(plan.items.is_empty());
    for bad in [
        "",
        "[]",
        r#"{"bookmarks":[]}"#,
        r#"{"bookmarks":{}}"#,
        r#"{"unknown":1}"#,
        r#"{"version":2,"items":[],"groups":["Empty"]}"#,
        r#"[{"name":"Host","address":"example","username":"ops","password":"secret"}]"#,
        r#"[{"type":"telnet","host":"example","username":"ops"}]"#,
        r#"{"bookmarks":[],"bookmarkGroups":[{"id":"a","title":".."}]}"#,
        r#"{"bookmarks":[],"bookmarkGroups":[{"id":"a","title":"A","bookmarkGroupIds":["a"]}]}"#,
        r#"{"bookmarks":[],"bookmarkGroups":[{"id":"a","title":"A","bookmarkGroupIds":["missing"]}]}"#,
        r#"{"bookmarks":[],"bookmarkGroups":[{"id":"a","title":"A"},{"id":"a","title":"B"}]}"#,
        r#"{"bookmarks":[{"id":"secret","host":"example","username":"ops"},{"id":"secret"}]}"#,
        r#"{"password":"secret","#,
    ] {
        fs::write(&input, bad).unwrap();
        let Some(error) = preview(&input, &book).err() else {
            panic!("Expected a rejected file")
        };
        assert!(!error.to_string().contains("secret"));
    }
    File::create(&input)
        .unwrap()
        .set_len((MAX_BYTES + 1) as u64)
        .unwrap();
    assert!(preview(&input, &book).is_err());
}
