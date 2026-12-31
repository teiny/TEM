//! Exercise the live explorer using a temporary local tree and the SSH echo fixture.
use super::*;
use crate::ssh::TransferError;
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

// Layout changes before the next paint. The server acknowledges the new PTY
// dimensions independently. Only compare a rendered grid with its latest echo.
fn grid_ready(tem: &Tem, grid: crate::GridSize, text: &str) -> bool {
    let area = tem.bounds.size;
    crate::GridSize::fit(area.width, area.height) == grid
        && text
            .rsplit_once("SIZE-")
            .is_some_and(|(_, last)| last.starts_with(&format!("{}x{}", grid.cols, grid.rows)))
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
    let mouse_click = |cx: &mut AsyncApp, x, y, modifiers, button, click_count| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, window, cx| {
                // A completed async update need not have painted its new hitboxes
                // yet. Draw the current state before dispatching a synthetic click.
                window.refresh();
                window.draw(cx).clear(cx);
                let position = point(px(x), px(y));
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        modifiers,
                        button,
                        click_count,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        modifiers,
                        button,
                        click_count,
                    }),
                    cx,
                );
            })
            .unwrap();
    };
    let click = |cx: &mut AsyncApp, x, y, modifiers| {
        mouse_click(cx, x, y, modifiers, MouseButton::Left, 1);
    };
    let right_click = |cx: &mut AsyncApp, x, y| {
        mouse_click(cx, x, y, Modifiers::none(), MouseButton::Right, 1);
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
                    let text = visible(tem);
                    let remote = tem.remote.as_ref().unwrap();
                    // The original size also appears in the initial login banner.
                    tem.local_files.pending.is_none()
                        && remote.files.pending.is_none()
                        && !remote.transfers.is_running()
                        && grid_ready(tem, grid, &text)
                        && text.contains(echo)
                })
                .unwrap()
            {
                return;
            }
        }
        handle.update(cx, |tem, w, _| {
            let remote = tem.remote.as_ref().unwrap();
            panic!(
                "stalled explorer: local_pending={}, remote_pending={}, transfer={}, conflict={:?}, grid={:?}, last_size={:?}, echo={echo:?}",
                tem.local_files.pending.is_some(), remote.files.pending.is_some(),
                remote.transfers.is_running(), remote.transfers.conflict(), tem.layout(w).grid,
                visible(tem).rsplit_once("SIZE-").map(|(_, tail)| tail.chars().take(8).collect::<String>())
            );
        }).unwrap();
    };

    let title = crate::frame::TITLE_HEIGHT;
    let bottom = 600. - crate::frame::STATUS_HEIGHT;
    // Open from the activity bar. Keyboard toggling is exercised below.
    click(cx, 24., title + 24., Modifiers::none());
    wait(cx, "").await;
    handle
        .update(cx, |tem, _, cx| {
            let files = &tem.remote.as_ref().unwrap().files;
            assert_eq!(files.path, Some(Location::Remote("/中文 目录".into())));
            tem.browse(Location::Remote("/".into()), cx);
        })
        .unwrap();
    wait(cx, "").await;
    // A single click selects the local directory, and a double click enters it.
    frame().await;
    click(cx, 105., title + 101., Modifiers::none());
    handle
        .update(cx, |tem, _, _| {
            assert_eq!(tem.local_files.path, Some(Location::Local(local.clone())));
            assert_eq!(*tem.local_files.selected, BTreeSet::from([0]));
        })
        .unwrap();
    mouse_click(
        cx,
        105.,
        title + 101.,
        Modifiers::none(),
        MouseButton::Left,
        2,
    );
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
    // Right-clicking one of the three selected files keeps the whole batch.
    frame().await;
    click(cx, 105., title + 125., Modifiers::none());
    click(cx, 105., title + 149., Modifiers::control());
    click(cx, 105., title + 173., Modifiers::control_shift());
    right_click(cx, 105., title + 149.);
    handle
        .update(cx, |tem, _, _| {
            assert_eq!(tem.local_files.path, Some(Location::Local(local)));
            assert_eq!(tem.local_files.selected.len(), batch.len());
            assert!(tem.local_files.menu.is_some());
            assert_eq!(
                tem.remote.as_ref().unwrap().files.path,
                Some(Location::Remote("/".into()))
            );
        })
        .unwrap();
    frame().await;
    click(cx, 120., title + 165., Modifiers::none());
    // Hold the second WRITE until the actual window displays progress and
    // the SSH terminal receives an echo with the queue collapsed.
    writing.await.unwrap();
    for _ in 0..60 {
        frame().await;
        if handle
            .update(cx, |tem, w, _| {
                tem.remote
                    .as_ref()
                    .unwrap()
                    .transfers
                    .has_partial_progress()
                    && grid_ready(tem, tem.layout(w).grid, &visible(tem))
            })
            .unwrap()
        {
            break;
        }
    }
    let expanded = handle
        .update(cx, |tem, w, _| {
            assert!(
                tem.remote
                    .as_ref()
                    .unwrap()
                    .transfers
                    .has_partial_progress()
            );
            assert!(grid_ready(tem, tem.layout(w).grid, &visible(tem)));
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
    let download = async |cx: &mut AsyncApp, destination: &Path| {
        handle
            .update(cx, |tem, _, cx| {
                let files = &mut tem.remote.as_mut().unwrap().files;
                for (name, _) in batch {
                    let index = files.entries.iter().position(|e| e.name == name).unwrap();
                    files.select(index, true, false);
                }
                assert_eq!(files.selected.len(), batch.len());
                tem.browse(Location::Local(destination.to_owned()), cx);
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
        handle
            .update(cx, |tem, _, _| {
                assert_eq!(tem.local_files.entries.len(), batch.len());
                assert!(tem.remote.as_ref().unwrap().transfers.all_succeeded());
            })
            .unwrap();
    };
    handle
        .update(cx, |tem, _, _| {
            assert!(tem.remote.as_ref().unwrap().transfers.all_succeeded());
        })
        .unwrap();
    download(cx, &target).await;
    for (name, bytes) in batch {
        assert_eq!(fs::read(target.join(name)).unwrap(), bytes);
    }
    println!("SFTP desktop batch upload and download preserved all three files");

    // Upload back into the same remote directory. The third source disappears
    // after selection, so this batch must finish with a skip, a success and a failure.
    let [first, second, third] = batch.map(|(name, _)| target.join(name));
    fs::write(&first, b"must not replace the original").unwrap();
    fs::write(&second, b"confirmed overwrite").unwrap();
    handle
        .update(cx, |tem, _, cx| {
            tem.local_files.select(0, false, false);
            tem.local_files.select(2, false, true);
            assert_eq!(tem.local_files.selected.len(), batch.len());
            cx.notify();
        })
        .unwrap();
    fs::rename(&third, root.join("unavailable")).unwrap();
    frame().await;
    click(cx, 293., title + 50., Modifiers::none());

    let row = |index: usize| bottom - (2 - index) as f32 * 29. - 14.5;
    let answer = async |cx: &mut AsyncApp, index: usize, overwrite: bool| {
        for _ in 0..50 {
            frame().await;
            let conflict = handle
                .update(cx, |tem, _, _| {
                    tem.remote.as_ref().unwrap().transfers.conflict()
                })
                .unwrap();
            if conflict == Some(index) {
                frame().await;
                let x = if overwrite { 960. - 92. } else { 960. - 36. };
                click(cx, x, row(index), Modifiers::none());
                return;
            }
        }
        panic!("missing overwrite prompt for transfer {index}");
    };
    answer(cx, 0, false).await;
    answer(cx, 1, true).await;
    wait(cx, "").await;
    let verified = root.join("核对");
    fs::create_dir(&verified).unwrap();
    handle
        .update(cx, |tem, _, cx| {
            let queue = &tem.remote.as_ref().unwrap().transfers;
            assert_eq!(queue.result(0), Some(Err(TransferError::Exists)));
            assert_eq!(queue.result(1), Some(Ok(())));
            assert_eq!(queue.result(2), Some(Err(TransferError::Other)));
            // A retry must keep its original source even after navigation.
            tem.browse(Location::Local(verified.clone()), cx);
        })
        .unwrap();
    wait(cx, "").await;
    fs::write(second, b"must not resend").unwrap();
    fs::write(third, b"restored source").unwrap();
    frame().await;
    click(cx, 960. - 36., row(2), Modifiers::none());
    answer(cx, 2, true).await;
    wait(cx, "").await;
    handle
        .update(cx, |tem, _, _| {
            let queue = &tem.remote.as_ref().unwrap().transfers;
            assert_eq!(queue.result(0), Some(Err(TransferError::Exists)));
            assert_eq!(queue.result(1), Some(Ok(())));
            assert_eq!(queue.result(2), Some(Ok(())));
        })
        .unwrap();
    download(cx, &verified).await;
    let [first, second, third] = batch.map(|(name, _)| fs::read(verified.join(name)).unwrap());
    assert_eq!(first, batch[0].1);
    assert_eq!(second, b"confirmed overwrite");
    assert_eq!(third, b"restored source");
    println!("SFTP desktop skip, overwrite and single-file retry after navigation OK");

    // Five rows fit without scrolling: root, two subfolders and two files.
    // A fault on the last commit must leave the rest of the tree usable.
    let source = root.join("上传区");
    let folder = "项目资料";
    let nested = source.join(folder).join("子目录");
    fs::create_dir_all(source.join(folder).join("空目录")).unwrap();
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("data.txt"), b"original").unwrap();
    fs::write(nested.join("retry-upload.bin"), b"retry this one").unwrap();
    let output = root.join("接收区");
    fs::create_dir(&output).unwrap();
    handle
        .update(cx, |tem, _, cx| {
            tem.browse(Location::Local(source.clone()), cx);
        })
        .unwrap();
    wait(cx, "").await;
    click(cx, 105., title + 101., Modifiers::none());
    handle
        .update(cx, |tem, _, _| {
            assert_eq!(tem.local_files.path, Some(Location::Local(source)));
            assert!(tem.local_files.selected.contains(&0));
        })
        .unwrap();
    click(cx, 293., title + 50., Modifiers::none());
    wait(cx, "").await;
    let failed = handle
        .update(cx, |tem, _, cx| {
            let queue = &tem.remote.as_ref().unwrap().transfers;
            let row = queue.index_of("项目资料/子目录/retry-upload.bin").unwrap();
            assert_eq!(
                queue.result(row),
                Some(Err(TransferError::PermissionDenied))
            );
            let other = queue.index_of("项目资料/子目录/data.txt").unwrap();
            assert_eq!(queue.result(other), Some(Ok(())));
            tem.browse(Location::Local(output.clone()), cx);
            row
        })
        .unwrap();
    wait(cx, "").await;
    fs::write(nested.join("data.txt"), b"do not send again").unwrap();
    click(
        cx,
        960. - 36.,
        bottom - (4 - failed) as f32 * 29. - 14.5,
        Modifiers::none(),
    );
    wait(cx, "").await;
    let index = handle
        .update(cx, |tem, _, _| {
            let remote = tem.remote.as_ref().unwrap();
            assert!(remote.transfers.all_succeeded());
            remote
                .files
                .entries
                .iter()
                .position(|e| e.name == folder && e.directory)
                .unwrap()
        })
        .unwrap();
    let remote_top = (title + 35. + bottom) / 2.;
    // This fixture also displays the skipped-name warning above the rows.
    let remote_row = remote_top + 84. + index as f32 * 24.;
    right_click(cx, 105., remote_row);
    handle
        .update(cx, |tem, _, _| {
            let pane = &tem.remote.as_ref().unwrap().files;
            assert_eq!(*pane.selected, BTreeSet::from([index]));
            assert!(pane.menu.is_some());
        })
        .unwrap();
    click(cx, 120., remote_row + 43., Modifiers::none());
    wait(cx, "").await;
    let received = output.join(folder);
    assert!(received.join("空目录").is_dir());
    assert_eq!(
        fs::read(received.join("子目录/data.txt")).unwrap(),
        b"original"
    );
    assert_eq!(
        fs::read(received.join("子目录/retry-upload.bin")).unwrap(),
        b"retry this one"
    );
    let expanded = handle
        .update(cx, |tem, w, _| {
            assert!(tem.remote.as_ref().unwrap().transfers.all_succeeded());
            tem.layout(w).queue_height
        })
        .unwrap();
    println!("Recursive transfer from selected folders, nested paths and single-file retry OK");
    handle
        .update(cx, |tem, _, cx| {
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
            // Closing the sidebar restores the full width. The retained queue
            // still occupies its own rows until the user dismisses it.
            let layout = tem.layout(window);
            assert_eq!(layout.queue_height, expanded);
            let area = tem.bounds.size;
            assert_eq!(crate::GridSize::fit(area.width, area.height), layout.grid);
            assert_eq!(
                crate::GridSize::fit(area.width, area.height + expanded),
                original
            );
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
                let remote = tem.remote.as_ref().unwrap();
                // A fresh session gets a fresh directory but keeps the last
                // batch when reconnecting to the same host and account.
                assert!(remote.transfers.all_succeeded());
                let files = &remote.files;
                files.pending.is_none()
                    && files.path == Some(Location::Remote(expected.into()))
                    && if expected == "/中文 目录" {
                        files
                            .entries
                            .iter()
                            .any(|entry| entry.name == "测试 文件.txt")
                            && files.error.is_none()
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
