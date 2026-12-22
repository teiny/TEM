//! Exercise the live explorer using a temporary local tree and the SSH echo fixture.
use super::*;
use crate::windows_test::visible;
use gpui::{
    AnyWindowHandle, AsyncApp, EntityInputHandler, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseUpEvent, PlatformInput, WindowHandle, point, px, size,
};
use std::{path::Path, time::Duration};
use tokio::sync::oneshot;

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

pub(crate) async fn exercise(
    handle: WindowHandle<Tem>,
    cx: &mut AsyncApp,
    root: &Path,
    writing: oneshot::Receiver<()>,
    resume: oneshot::Sender<()>,
) {
    let local = root.join("中文");
    let child = local.join("子 目录");
    fs::create_dir_all(&child).unwrap();
    fs::write(child.join("本地 文件.txt"), b"test").unwrap();
    let data: Vec<_> = (0..80_000).map(|n| n as u8).collect();
    let batch: [(&str, &[u8]); 3] = [
        ("app.toml", "测试内容\n".as_bytes()),
        ("data 备份.bin", &data),
        ("空文件.log", b""),
    ];
    for (name, bytes) in batch {
        fs::write(local.join(name), bytes).unwrap();
    }
    let target = root.join("下载 目录");
    fs::create_dir(&target).unwrap();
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
    let click = |cx: &mut AsyncApp, x, y, modifiers| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, window, cx| {
                let position = point(px(x), px(y));
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        modifiers,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        modifiers,
                        button: MouseButton::Left,
                        click_count: 1,
                    }),
                    cx,
                );
            })
            .unwrap();
    };
    let executor = cx.background_executor().clone();
    let frame = || executor.timer(Duration::from_millis(100));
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
                    let remote = tem.remote.as_ref().unwrap();
                    // The original size also appears in the initial login banner.
                    tem.local_files.pending.is_none()
                        && remote.files.pending.is_none()
                        && !remote.transfers.is_running()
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

    let title = crate::frame::TITLE_HEIGHT;
    let bottom = 600. - crate::frame::STATUS_HEIGHT;
    // Open using the custom title bar. Keyboard toggling is exercised below.
    click(cx, 800., title / 2., Modifiers::none());
    wait(cx, "").await;
    // Hit the first local directory through the rendered list.
    frame().await;
    click(cx, 105., title + 101., Modifiers::none());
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
    // Select the three files below the subdirectory, then use the upload button.
    frame().await;
    click(cx, 105., title + 125., Modifiers::none());
    click(cx, 105., title + 149., Modifiers::control());
    click(cx, 105., title + 173., Modifiers::control_shift());
    handle
        .update(cx, |tem, _, _| {
            assert_eq!(tem.local_files.path, Some(Location::Local(local)));
            assert_eq!(tem.local_files.selected.len(), batch.len());
            assert_eq!(
                tem.remote.as_ref().unwrap().files.path,
                Some(Location::Remote("/".into()))
            );
        })
        .unwrap();
    frame().await;
    click(cx, 293., title + 50., Modifiers::none());
    // Hold the second WRITE until the actual window displays progress and
    // the SSH terminal receives an echo with the queue collapsed.
    writing.await.unwrap();
    frame().await;
    let expanded = handle
        .update(cx, |tem, w, _| {
            assert!(
                tem.remote
                    .as_ref()
                    .unwrap()
                    .transfers
                    .has_partial_progress()
            );
            let size = tem.bounds.size;
            assert_eq!(
                crate::GridSize::fit(size.width, size.height),
                tem.layout(w).grid
            );
            tem.layout(w).queue_height
        })
        .unwrap();
    click(
        cx,
        400.,
        bottom - f32::from(expanded) + 16.,
        Modifiers::none(),
    );
    handle
        .update(cx, |tem, w, cx| {
            assert!(tem.layout(w).queue_height < expanded);
            tem.replace_text_in_range(None, "echo 传输中\r\n", w, cx);
        })
        .unwrap();
    for _ in 0..30 {
        frame().await;
        if handle
            .update(cx, |tem, _, _| visible(tem).contains("echo 传输中"))
            .unwrap()
        {
            break;
        }
    }
    click(cx, 400., bottom - 18., Modifiers::none());
    frame().await;
    handle
        .update(cx, |tem, w, _| {
            assert!(visible(tem).contains("echo 传输中"));
            assert_eq!(tem.layout(w).queue_height, expanded);
            assert!(
                tem.remote
                    .as_ref()
                    .unwrap()
                    .transfers
                    .has_partial_progress()
            );
        })
        .unwrap();
    resume.send(()).unwrap();
    wait(cx, "").await;
    handle
        .update(cx, |tem, _, cx| {
            let remote = tem.remote.as_mut().unwrap();
            assert!(remote.transfers.all_succeeded());
            for (name, _) in batch {
                let files = &mut remote.files;
                let index = files.entries.iter().position(|e| e.name == name).unwrap();
                files.select(index, true, false);
            }
            assert_eq!(remote.files.selected.len(), batch.len());
            tem.browse(Location::Local(target.clone()), cx);
        })
        .unwrap();
    wait(cx, "").await;
    frame().await;
    click(
        cx,
        293.,
        (title + 35. + bottom) / 2. + 15.,
        Modifiers::none(),
    );
    wait(cx, "").await;
    for (name, bytes) in batch {
        assert_eq!(fs::read(target.join(name)).unwrap(), bytes);
    }
    println!("SFTP desktop batch upload and download preserved all three files");
    handle
        .update(cx, |tem, _, cx| {
            assert_eq!(tem.local_files.entries.len(), batch.len());
            let remote = tem.remote.as_mut().unwrap();
            assert!(remote.transfers.all_succeeded());
            remote.transfers = Default::default();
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
    click(cx, 420., 160., Modifiers::none());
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
