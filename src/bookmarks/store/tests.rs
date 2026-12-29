use super::*;

fn example() -> Bookmark {
    Bookmark {
        name: "测试服务器".into(),
        address: "EXAMPLE.org".into(),
        username: "Alice".into(),
        ..Bookmark::default()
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
        ..Bookmark::default()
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
        serde_json::json!({"version": 1, "groups": [], "items": [{
            "name": "测试服务器", "address": "example.org:22", "username": "Alice", "key_path": key
        }]})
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
        Bookmark {
            terminal: TerminalOverrides {
                keepalive: Some(301),
                ..Default::default()
            },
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

#[test]
fn legacy_bookmarks_are_upgraded_only_on_the_first_successful_write() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bookmarks.json");
    let old = br#"[{"name":"legacy","address":"HOST","username":"ana"}]"#;
    fs::write(&file, old).unwrap();
    let mut book = Book::open(file.clone()).unwrap();
    assert_eq!(book.items()[0].address, "host:22");
    assert!(book.items()[0].group.is_empty());
    assert!(book.items()[0].jump.is_none());
    assert!(book.items()[0].directory.is_empty());
    assert!(book.items()[0].terminal.is_empty());
    assert!(book.add_group("bad//path").is_err());
    assert_eq!(fs::read(&file).unwrap(), old);
    book.add_group("Work/Empty").unwrap();
    assert_eq!(fs::read(&file).unwrap(), book.encode().unwrap());
    let reopened = Book::open(file).unwrap();
    assert_eq!(reopened.items(), book.items());
    assert_eq!(reopened.groups(), ["Work", "Work/Empty"]);
}

#[test]
fn invalid_bookmark_parameters_are_rejected_on_import() {
    for invalid in [
        serde_json::json!({"connect_timeout":0}),
        serde_json::json!({"keepalive":301}),
        serde_json::json!({"max_missed":31}),
        serde_json::json!({"panel":"unknown"}),
        serde_json::json!({"bell":"unknown"}),
        serde_json::json!({"lock_minutes":0}),
    ] {
        let data = serde_json::json!({"version":1, "groups":[], "items":[{
            "name":"test", "address":"host", "username":"alice", "terminal":invalid
        }]});
        assert!(Book::decode(&serde_json::to_vec(&data).unwrap()).is_err());
    }
}

#[test]
fn nested_bookmarks_round_trip_and_match_all_search_terms() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bookmarks.json");
    let mut book = Book::open(file.clone()).unwrap();
    let item = Bookmark {
        group: "团队/Prod".into(),
        jump: Some(JumpBookmark {
            address: "GATEWAY".into(),
            username: " jump ".into(),
            key_path: Some(dir.path().join("jump key")),
        }),
        directory: "/var/部署 目录".into(),
        ..example()
    };
    book.append(vec!["团队".into()], vec![example(), item])
        .unwrap();
    let book = Book::open(file).unwrap();
    assert_eq!(book.groups(), ["团队", "团队/Prod"]);
    assert_eq!(book.search("  PROD 测试 example\nALICE  "), [1]);
    assert!(book.search("团队 bob").is_empty());
    let saved = &book.items()[1];
    let jump = saved.jump.as_ref().unwrap();
    assert_eq!(jump.address, "gateway:22");
    assert_eq!(jump.username, "jump");
    assert_eq!(jump.key_path, Some(dir.path().join("jump key")));
    assert_eq!(saved.directory, "/var/部署 目录");
    let (groups, items) = Book::decode(&book.encode().unwrap()).unwrap();
    assert_eq!(groups, book.groups());
    assert_eq!(items, book.items());
}

#[test]
fn moving_a_subtree_preserves_empty_groups_and_distinct_prefixes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bookmarks.json");
    let mut book = Book::open(file.clone()).unwrap();
    book.add_group("a/empty").unwrap();
    book.add_group("ab").unwrap();
    book.save(
        None,
        Bookmark {
            group: "a/sub".into(),
            ..example()
        },
    )
    .unwrap();
    assert!(book.add_group("a").is_err());
    assert!(book.remove_group("a").is_err());
    assert!(book.remove_group("a/sub").is_err());
    assert!(book.rename_group("a", "a/new").is_err());
    assert!(book.rename_group("a", "ab").is_err());
    assert!(book.rename_group("missing", "new").is_err());
    assert!(book.remove_group("missing").is_err());
    book.rename_group("a", "x/b").unwrap();
    let mut book = Book::open(file).unwrap();
    assert_eq!(book.groups(), ["ab", "x", "x/b", "x/b/empty", "x/b/sub"]);
    assert_eq!(book.items()[0].group, "x/b/sub");
    book.remove(0).unwrap();
    book.remove_group("x/b/sub").unwrap();
    book.remove_group("x/b/empty").unwrap();
    book.remove_group("x/b").unwrap();
    assert_eq!(book.groups(), ["ab", "x"]);
}

#[test]
fn invalid_groups_and_stale_or_partial_imports_leave_both_copies_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bookmarks.json");
    let mut book = Book::open(file.clone()).unwrap();
    let mut stale = Book::open(file.clone()).unwrap();
    book.add_group("x/y").unwrap();
    let saved = fs::read(&file).unwrap();
    assert!(stale.append(vec![], vec![example()]).is_err());
    for group in ["", " ", "/x", "x/", "x//y", ".", "x/..", "x/\ny"] {
        assert!(book.add_group(group).is_err());
    }
    let deep = ["d"; 32].join("/");
    assert!(book.rename_group("x", &deep).is_err());
    for invalid in [
        Bookmark {
            group: "x/.".into(),
            ..example()
        },
        Bookmark {
            directory: "relative".into(),
            ..example()
        },
        Bookmark {
            directory: "/var/\0".into(),
            ..example()
        },
        Bookmark {
            jump: Some(JumpBookmark::default()),
            ..example()
        },
        Bookmark {
            jump: Some(JumpBookmark {
                address: "host:0".into(),
                username: "alice".into(),
                key_path: None,
            }),
            ..example()
        },
        Bookmark {
            jump: Some(JumpBookmark {
                address: "host".into(),
                username: "alice".into(),
                key_path: Some("relative".into()),
            }),
            ..example()
        },
    ] {
        assert!(
            book.append(vec!["new".into()], vec![example(), invalid])
                .is_err()
        );
    }
    assert!(book.items().is_empty());
    assert_eq!(book.groups(), ["x", "x/y"]);
    assert_eq!(fs::read(&file).unwrap(), saved);
    book.add_group(&deep).unwrap();
    assert_eq!(book.groups().len(), 34);
}

#[test]
fn unknown_versions_and_fields_are_not_discarded_silently() {
    for data in [
        r#"{"version":2,"groups":[],"items":[]}"#,
        r#"{"version":1,"groups":[],"items":[],"other":true}"#,
        r#"[{"name":"n","address":"a","username":"u","password":"secret"}]"#,
        r#"{"version":1,"groups":[],"items":[{"name":"n","address":"a","username":"u","jump":{"address":"j","username":"u","passphrase":"secret"}}]}"#,
    ] {
        assert!(Book::decode(data.as_bytes()).is_err());
    }
}
