//! Exercise production shortcuts and input routing with two independent SSH peers.
mod splits;

use super::Workspace;
use crate::{
    Tem, explorer::tab_test as files, frame, ssh::auth_tests::tabs, windows_test::visible,
};
use gpui::{
    AnyWindowHandle, AsyncApp, Bounds, EntityInputHandler, Keystroke, WindowHandle, prelude::*, px,
    size,
};
use std::time::Duration;
use tokio::sync::oneshot;

type Handle = WindowHandle<Workspace>;

async fn press(handle: Handle, cx: &mut AsyncApp, key: &'static str) {
    AnyWindowHandle::from(handle)
        .update(cx, |_, window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        })
        .unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(100))
        .await;
}

async fn wait(handle: Handle, cx: &mut AsyncApp, check: impl Fn(&Tem) -> bool, what: &str) {
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        if handle
            .update(cx, |ws, _, cx| check(ws.tabs[ws.active].current().read(cx)))
            .unwrap()
        {
            return;
        }
    }
    panic!("tab did not reach {what}");
}

fn enter(handle: Handle, cx: &mut AsyncApp, text: &str) {
    handle
        .update(cx, |ws, window, cx| {
            ws.tabs[ws.active].current().update(cx, |tem, cx| {
                assert!(tem.focus.is_focused(window));
                tem.replace_text_in_range(None, text, window, cx);
            });
        })
        .unwrap();
}

pub(crate) async fn exercise(cx: &mut AsyncApp) {
    let bounds = cx.update(|cx| Bounds::centered(None, size(px(960.), px(600.)), cx));
    let handle = cx
        .open_window(frame::options("TEM · tabs", bounds), |w, cx| {
            cx.new(|cx| Workspace::new(w, cx))
        })
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("tab.bin"), vec![42; 80_000]).unwrap();
    let (started, writing) = oneshot::channel();
    let (resume, paused) = oneshot::channel();
    let first = tabs::connect(1, None).await;
    let second = tabs::connect(2, Some((started, paused))).await;
    assert_ne!(first.target.address, second.target.address);
    let closed = first.stopped.clone();
    let finished = second.stopped.clone();
    for (index, host, text, query) in [
        (0, first, "alpha-only", "alpha"),
        (1, second, "beta beta", "beta"),
    ] {
        if index == 1 {
            press(handle, cx, "ctrl-shift-t").await;
        }
        handle
            .update(cx, |ws, window, cx| {
                assert_eq!((ws.active, ws.tabs.len()), (index, index + 1));
                ws.tabs[index].current().update(cx, |tem, cx| {
                    let grid = tem.layout(window).grid;
                    tem.attach_shell(host.target, grid, host.shell, host.events, cx);
                });
            })
            .unwrap();
        wait(
            handle,
            cx,
            |tem| visible(tem).contains("SESSION-"),
            "SSH ready",
        )
        .await;
        enter(handle, cx, text);
        wait(
            handle,
            cx,
            |tem| visible(tem).contains(text),
            "isolated echo",
        )
        .await;
        if index == 1 {
            handle
                .update(cx, |ws, w, cx| {
                    ws.tabs[index].current().update(cx, |tem, cx| {
                        files::prepare(tem, dir.path().to_owned(), w, cx)
                    });
                })
                .unwrap();
            wait(handle, cx, files::ready, "remote listing").await;
            handle
                .update(cx, |ws, w, cx| {
                    ws.tabs[index]
                        .current()
                        .update(cx, |tem, cx| files::upload(tem, w, cx));
                })
                .unwrap();
            wait(handle, cx, files::paused, "upload progress").await;
        }
        press(handle, cx, "ctrl-shift-f").await;
        let find = handle
            .update(cx, |ws, _, cx| {
                ws.tabs[index].current().read(cx).find.clone().unwrap()
            })
            .unwrap();
        AnyWindowHandle::from(handle)
            .update(cx, |_, window, cx| {
                find.update(cx, |find, cx| {
                    assert!(find.focus.is_focused(window));
                    find.replace_text_in_range(None, query, window, cx);
                    assert_eq!(find.count, index + 1);
                });
            })
            .unwrap();
    }
    writing.await.expect("second SFTP write not received");
    press(handle, cx, "ctrl-tab").await;
    handle
        .update(cx, |ws, window, cx| {
            assert_eq!(ws.active, 0);
            let a = ws.tabs[0].current().read(cx);
            let b = ws.tabs[1].current().read(cx);
            assert!(files::idle(a) && files::paused(b));
            assert!(!visible(a).contains("beta") && !visible(b).contains("alpha"));
            for (tab, expected, count, focused) in [(a, "alpha", 1, true), (b, "beta", 2, false)] {
                let bar = tab.find.as_ref().unwrap().read(cx);
                assert_eq!((bar.query.as_str(), bar.count), (expected, count));
                assert_eq!(bar.focus.is_focused(window), focused);
            }
        })
        .unwrap();

    // Close the other tab while the second file write has no reply yet.
    press(handle, cx, "ctrl-shift-w").await;
    closed.recv().await.expect("first SSH connection leaked");
    handle
        .update(cx, |ws, w, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (0, 1));
            let tem = ws.tabs[0].current().read(cx);
            assert!(files::paused(tem));
            assert!(tem.find.as_ref().unwrap().read(cx).focus.is_focused(w));
        })
        .unwrap();
    press(handle, cx, "escape").await;
    enter(handle, cx, "after-close");
    wait(
        handle,
        cx,
        |tem| visible(tem).contains("after-close"),
        "surviving shell",
    )
    .await;
    resume.send(()).unwrap();
    wait(handle, cx, files::completed, "surviving upload").await;
    handle.update(cx, |_, w, _| w.remove_window()).unwrap();
    finished.recv().await.expect("second SSH connection leaked");
    println!("Independent SSH tabs, focus, search, close during SFTP upload and cleanup OK");
    splits::exercise(cx).await;
}
