use super::*;
use gpui::{px, size};

#[test]
fn display_order_preserves_folders_and_keeps_hidden_filter_out_of_transfers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("folder")).unwrap();
    for (name, len) in [("alpha", 3), ("beta", 5), (".dot", 9)] {
        fs::write(root.join(name), vec![0; len]).unwrap();
    }
    let listing = local_directory(root.to_owned()).unwrap();
    assert_eq!(listing.entries.len(), 4);
    let order = Order {
        sort: Sort::Size,
        descending: true,
        hide_hidden: true,
    };
    let mut sorted = order.arrange(listing);
    let names = |d: &Directory| d.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&sorted), ["folder", "beta", "alpha"]);
    sorted.entries[1].modified = Some(3);
    sorted.entries[2].modified = Some(5);
    let by_time = Order {
        sort: Sort::Modified,
        ..order
    }
    .arrange(sorted);
    assert_eq!(names(&by_time), ["folder", "alpha", "beta"]);
    assert_eq!(local_directory(root.to_owned()).unwrap().entries.len(), 4);
}

#[test]
fn fixed_units_use_binary_steps_and_distinguish_nonempty_files() {
    use crate::preferences::files::SizeUnit;
    use view::formatted_size;
    assert_eq!(formatted_size(1024, SizeUnit::Auto), "1.0 KB");
    assert_eq!(formatted_size(1024, SizeUnit::Bytes), "1024 B");
    assert_eq!(formatted_size(1536, SizeUnit::Kb), "1.50 KB");
    assert_eq!(formatted_size(1048576, SizeUnit::Mb), "1.00 MB");
    assert_eq!(formatted_size(1, SizeUnit::Gb), "<0.01 GB");
}

#[test]
fn local_listing_preserves_names_and_reports_access_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("中文 目录")).unwrap();
    fs::write(root.join("1.txt"), b"123").unwrap();
    let directory = local_directory(root.to_path_buf()).unwrap();
    let entries = &directory.entries;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name, "中文 目录");
    assert!(entries[0].directory);
    assert!(entries[0].transferable);
    assert_eq!(entries[0].size, None);
    let subdir = local_directory(entries[0].local_target.clone().unwrap()).unwrap();
    assert!(subdir.entries.is_empty());
    assert_eq!(subdir.path.parent(), Some(directory.path));
    assert_eq!(entries[1].size, Some(3));
    assert!(entries[1].transferable);
    assert_eq!(
        local_message(io::ErrorKind::PermissionDenied.into()).0,
        "没有权限读取此目录。"
    );
    let missing = local_directory(root.join("missing")).err().unwrap();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
}

#[test]
fn selection_includes_folders_and_files_but_skips_links_and_special_entries() {
    let mut pane = Pane {
        entries: Rc::new(
            (0..6)
                .map(|i| Entry {
                    name: format!("文件 {i}"),
                    directory: i <= 1,
                    symlink: i == 3,
                    transferable: i != 3 && i != 5,
                    size: None,
                    hidden: false,
                    modified: None,
                    permissions: None,
                    local_target: None,
                })
                .collect(),
        ),
        ..Default::default()
    };
    pane.select(0, true, false);
    pane.select(2, true, false);
    assert_eq!(*pane.selected, BTreeSet::from([0, 2]));
    pane.select(0, true, false);
    assert_eq!(*pane.selected, BTreeSet::from([2]));
    pane.select(4, false, false);
    pane.select(0, false, true);
    assert_eq!(*pane.selected, BTreeSet::from([0, 1, 2, 4]));
    pane.select(1, false, true);
    assert_eq!(*pane.selected, BTreeSet::from([1, 2, 4]));
    pane.select(3, true, false);
    pane.select(5, false, true);
    assert_eq!(*pane.selected, BTreeSet::from([1, 2, 4]));
    pane.select(0, true, true);
    assert_eq!(*pane.selected, BTreeSet::from([0, 1, 2, 4]));
    pane.select(2, false, false);
    assert_eq!(*pane.selected, BTreeSet::from([2]));
}

#[test]
fn right_click_preserves_a_selected_group_and_targets_an_unselected_row() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("目录")).unwrap();
    fs::write(root.path().join("a"), b"").unwrap();
    fs::write(root.path().join("b"), b"").unwrap();
    let mut pane = Pane {
        entries: local_directory(root.path().to_owned())
            .unwrap()
            .entries
            .into(),
        ..Default::default()
    };
    pane.select(0, false, false);
    pane.select(1, true, false);
    assert!(pane.select_for_menu(0));
    assert_eq!(*pane.selected, BTreeSet::from([0, 1]));
    assert_eq!(pane.anchor, Some(1));
    assert!(pane.select_for_menu(2));
    assert_eq!(*pane.selected, BTreeSet::from([2]));
    assert_eq!(pane.anchor, Some(2));
    assert!(!pane.select_for_menu(3));
    assert_eq!(*pane.selected, BTreeSet::from([2]));
}

#[cfg(unix)]
#[test]
fn links_sockets_and_unsafe_folder_names_are_not_selectable() {
    use std::os::unix::{fs::symlink, net::UnixListener};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("folder")).unwrap();
    fs::create_dir(root.join(r"..\escape")).unwrap();
    symlink("folder", root.join("link")).unwrap();
    let _socket = UnixListener::bind(root.join("socket")).unwrap();
    let entries = local_directory(root.to_owned()).unwrap().entries;
    assert_eq!(entries.len(), 4);
    for entry in entries {
        assert_eq!(entry.transferable, entry.name == "folder", "{}", entry.name);
    }
}

// The Linux fixture can create names containing invalid UTF-8 bytes.
#[cfg(target_os = "linux")]
#[test]
fn lossy_local_labels_cannot_transfer_a_different_file() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join(OsStr::from_bytes(b"a\xff")), b"invalid").unwrap();
    fs::write(root.join("a\u{fffd}"), b"valid").unwrap();
    fs::create_dir(root.join(OsStr::from_bytes(b"b\xff"))).unwrap();
    fs::create_dir(root.join("b\u{fffd}")).unwrap();
    let entries = local_directory(root.to_owned()).unwrap().entries;
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].name, entries[1].name);
    assert_eq!(entries[2].name, entries[3].name);
    assert_eq!(entries.iter().filter(|e| e.transferable).count(), 2);
    assert!(entries.iter().any(|e| e.transferable && e.directory));
    assert!(entries.iter().any(|e| e.transferable && e.size == Some(5)));
}

#[test]
fn remote_parents_always_use_posix_separators() {
    let path = |s: &str| Location::Remote(s.into());
    assert_eq!(path("/").parent(), None);
    assert_eq!(path(".").parent(), None);
    assert_eq!(path("/中文 目录/").parent(), Some(path("/")));
    assert_eq!(path(r"/中文 目录/a\b").parent(), Some(path("/中文 目录")));
}

#[test]
fn only_docked_panels_reduce_terminal_columns() {
    let layout = |width, open| {
        Layout::new(
            size(px(width), px(600.)),
            open,
            px(crate::frame::TITLE_HEIGHT),
        )
    };
    for width in [300., 540., 699.] {
        assert_eq!(layout(width, true).grid, layout(width, false).grid);
        assert!(layout(width, true).overlay);
    }
    assert_eq!(layout(300., true).grid.cols, 30);
    let closed = layout(960., false);
    let open = layout(960., true);
    assert!(!open.overlay);
    assert!(open.grid.cols < closed.grid.cols);
    assert_eq!(open.grid.rows, closed.grid.rows);
}

#[test]
fn client_title_and_tab_each_reserve_their_own_space() {
    use crate::frame::TITLE_HEIGHT;
    let size = size(px(960.), px(600.));
    let framed = Layout::new(size, false, px(TITLE_HEIGHT));
    let native = Layout::new(size, false, px(0.));
    assert_eq!(framed.grid.cols, native.grid.cols);
    assert_eq!(framed.grid.rows, 23);
    assert_eq!(native.grid.rows, 24);

    let short = Layout::new(gpui::size(px(960.), px(320.)), false, px(TITLE_HEIGHT));
    assert!(!short.tab);
    assert_eq!(short.grid.rows, 11);
}
