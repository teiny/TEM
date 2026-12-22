use super::*;
use gpui::{px, size};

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
    let subdir = local_directory(entries[0].local_target.clone().unwrap()).unwrap();
    assert!(subdir.entries.is_empty());
    assert_eq!(subdir.path.parent(), Some(directory.path));
    assert_eq!(entries[1].size, Some(3));
    assert_eq!(
        local_message(io::ErrorKind::PermissionDenied.into()),
        "没有权限读取此目录。"
    );
    let missing = local_directory(root.join("missing")).err().unwrap();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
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
    let layout = |width, open| Layout::new(size(px(width), px(600.)), open);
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
