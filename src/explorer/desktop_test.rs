//! Exercise the live explorer using a temporary local tree and the SSH echo fixture.
use super::*;
use crate::windows_test::visible;
use gpui::{
    AnyWindowHandle, AsyncApp, EntityInputHandler, Keystroke, MouseButton, MouseDownEvent,
    MouseUpEvent, PlatformInput, WindowHandle, point, px, size,
};
use std::{path::Path, time::Duration};

fn enter(tem: &mut Tem, side: Side, name: &str, cx: &mut Context<Tem>) {
    let pane = tem.pane_mut(side).unwrap();
    assert_eq!(pane.error, None);
    let index = pane
        .entries
        .iter()
        .position(|e| e.name == name && e.directory)
        .unwrap_or_else(|| panic!("missing directory {name}"));
    tem.activate_entry(side, index, cx);
}

pub(crate) async fn exercise(handle: WindowHandle<Tem>, cx: &mut AsyncApp, root: &Path) {
    let local = root.join("中文");
    let child = local.join("子 目录");
    fs::create_dir_all(&child).unwrap();
    fs::write(child.join("本地 文件.txt"), b"test").unwrap();
    let original = handle
        .update(cx, |tem, window, _| {
            assert!(!tem.files_open);
            tem.local_files.path = Some(Location::Local(local.clone()));
            tem.layout(window).grid
        })
        .unwrap();
    let toggle = |cx: &mut AsyncApp| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, window, cx| {
                window.dispatch_keystroke(Keystroke::parse("ctrl-shift-e").unwrap(), cx);
            })
            .unwrap();
    };
    let click = |cx: &mut AsyncApp, x, y| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, window, cx| {
                let position = point(px(x), px(y));
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            })
            .unwrap();
    };
    let wait = async |cx: &mut AsyncApp, echo: &str| {
        for _ in 0..120 {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            if handle
                .update(cx, |tem, window, _| {
                    let grid = tem.layout(window).grid;
                    let size = format!("{}x{}", grid.cols, grid.rows);
                    let text = visible(tem);
                    // The original size also appears in the initial login banner.
                    tem.local_files.pending.is_none()
                        && tem.remote.as_ref().unwrap().files.pending.is_none()
                        && text
                            .rsplit_once("SIZE-")
                            .is_some_and(|(_, last)| last.starts_with(&size))
                        && text.contains(echo)
                })
                .unwrap()
            {
                return;
            }
        }
        panic!("explorer, remote resize or echo stalled");
    };

    toggle(cx);
    wait(cx, "").await;
    // Hit the first local directory through the rendered list.
    cx.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    click(cx, 105., 101.);
    handle
        .update(cx, |tem, window, cx| {
            assert!(tem.files_open && tem.layout(window).grid.cols < original.cols);
            let files = &tem.remote.as_ref().unwrap().files;
            assert_eq!(files.path, Some(Location::Remote("/".into())));
            assert_eq!(files.entries.len(), 4);
            assert_eq!(files.skipped, 3);
            enter(tem, Side::Remote, "中文 目录", cx);
        })
        .unwrap();
    wait(cx, "").await;
    handle
        .update(cx, |tem, _, cx| {
            let files = &tem.remote.as_ref().unwrap().files;
            assert_eq!(files.path, Some(Location::Remote("/中文 目录".into())));
            assert_eq!(files.entries[0].name, "测试 文件.txt");
            assert_eq!(files.entries[0].size, Some(42));
            assert_eq!(tem.local_files.path, Some(Location::Local(child)));
            assert_eq!(tem.local_files.entries[0].name, "本地 文件.txt");
            tem.parent_directory(Side::Remote, cx);
            tem.parent_directory(Side::Local, cx);
        })
        .unwrap();
    wait(cx, "").await;
    handle
        .update(cx, |tem, _, cx| {
            assert_eq!(tem.local_files.path, Some(Location::Local(local)));
            assert_eq!(
                tem.remote.as_ref().unwrap().files.path,
                Some(Location::Remote("/".into()))
            );
            enter(tem, Side::Remote, "受限", cx);
        })
        .unwrap();
    wait(cx, "").await;
    handle
        .update(cx, |tem, window, cx| {
            let files = &tem.remote.as_ref().unwrap().files;
            assert_eq!(
                files.error,
                Some(remote_message(FileError::PermissionDenied))
            );
            assert!(tem.interactive() && tem.focus.is_focused(window));
            tem.replace_text_in_range(None, "终端仍可输入", window, cx);
        })
        .unwrap();
    wait(cx, "终端仍可输入").await;
    toggle(cx);
    wait(cx, "").await;
    handle
        .update(cx, |tem, window, _| {
            assert!(!tem.files_open);
            assert_eq!(tem.layout(window).grid, original);
            window.resize(size(px(540.), px(580.)));
        })
        .unwrap();
    wait(cx, "").await;
    toggle(cx);
    wait(cx, "").await;
    handle
        .update(cx, |tem, window, cx| {
            assert!(tem.layout(window).overlay);
            tem.replace_text_in_range(None, "overlay-input", window, cx);
        })
        .unwrap();
    click(cx, 420., 160.);
    handle
        .update(cx, |tem, window, cx| {
            assert!(!tem.files_open);
            tem.replace_text_in_range(None, "恢复输入", window, cx);
        })
        .unwrap();
    wait(cx, "恢复输入").await;
    handle
        .update(cx, |tem, window, _| {
            assert!(!visible(tem).contains("overlay-input"));
            window.resize(size(px(960.), px(600.)));
        })
        .unwrap();
    wait(cx, "").await;
    println!("Explorer navigation, SSH resize and echo after SFTP rejection OK");
}

pub(crate) async fn check_remote(handle: WindowHandle<Tem>, cx: &mut AsyncApp, expected: &str) {
    for _ in 0..60 {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        if handle
            .update(cx, |tem, _, _| {
                let files = &tem.remote.as_ref().unwrap().files;
                files.pending.is_none()
                    && files.path == Some(Location::Remote(expected.into()))
                    && if expected == "/" {
                        files.entries.len() == 4 && files.error.is_none()
                    } else {
                        files.error == Some(remote_message(FileError::PermissionDenied))
                    }
            })
            .unwrap()
        {
            return;
        }
    }
    panic!("remote panel did not reach {expected}");
}
