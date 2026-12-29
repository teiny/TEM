use super::*;
use crate::Page;
use crate::preferences::{self, LastTab, Settings, Shell, Startup};
use gpui::{Pixels, point};

pub(super) async fn exercise(bounds: Bounds<Pixels>, cx: &mut AsyncApp) {
    let dir = tempfile::tempdir().unwrap();
    preferences::test_root(Some(dir.path().to_owned()));
    preferences::set(Settings {
        startup: Startup::Welcome,
        last_tab: LastTab::Welcome,
        ..Settings::default()
    })
    .unwrap();
    preferences::init();
    let handle = cx
        .open_window(frame::options("TEM · Settings", bounds), |w, cx| {
            cx.new(|cx| Workspace::new(w, cx))
        })
        .await
        .unwrap();
    let gear = handle
        .update(cx, |ws, w, cx| {
            let tem = ws.tabs[0].current().read(cx);
            assert!(matches!(tem.page, Page::Welcome) && tem.session.is_none());
            assert!(!ws.has_remote_work(cx));
            point(
                px(24.),
                w.viewport_size().height - px(crate::frame::STATUS_HEIGHT + 24.),
            )
        })
        .unwrap();
    splits::pointer(handle, cx, gear, gear);
    handle
        .update(cx, |ws, _, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (1, 2));
            assert!(matches!(
                ws.tabs[1].current().read(cx).page,
                Page::Settings(_)
            ));
        })
        .unwrap();
    press(handle, cx, "ctrl-,").await;
    let local = point(px(100.), px(249.));
    splits::pointer(handle, cx, local, local);
    let cmd = point(px(507.), px(245.));
    splits::pointer(handle, cx, cmd, cmd);
    assert_eq!(preferences::read(dir.path()).unwrap().shell, Shell::Cmd);
    handle
        .update(cx, |ws, w, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (1, 2));
            let pane = ws.tabs[1].current().read(cx);
            assert!(pane.session.is_none());
            let Page::Settings(page) = &pane.page else {
                panic!("missing settings")
            };
            page.clone().update(cx, |page, cx| {
                page.replace_and_mark_text_in_range(None, "mulu", None, w, cx);
                assert!(page.should_handle_escape());
                page.replace_text_in_range(None, "目录", w, cx);
                assert_eq!(page.query(), "目录");
                assert!(!page.should_handle_escape());
            });
        })
        .unwrap();
    press(handle, cx, "escape").await;
    press(handle, cx, "ctrl-shift-t").await;
    wait(
        handle,
        cx,
        |tem| tem.shell_name == "CMD" && visible(tem).contains('>'),
        "CMD prompt",
    )
    .await;
    press(handle, cx, "ctrl-,").await;
    handle
        .update(cx, |ws, _, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (2, 3));
            assert!(matches!(
                ws.tabs[2].current().read(cx).page,
                Page::Settings(_)
            ));
        })
        .unwrap();
    // Settings must return to a real terminal for a connection.
    press(handle, cx, "ctrl-shift-h").await;
    handle
        .update(cx, |ws, _, cx| {
            let pane = ws.tabs[ws.active].current().read(cx);
            assert!(matches!(pane.page, Page::Terminal) && pane.host_dialog.is_some());
        })
        .unwrap();
    press(handle, cx, "escape").await;
    press(handle, cx, "ctrl-shift-w").await;
    press(handle, cx, "ctrl-shift-w").await;
    enter(handle, cx, "echo settings-returned");
    press(handle, cx, "enter").await;
    wait(
        handle,
        cx,
        |tem| visible(tem).contains("settings-returned"),
        "CMD input after settings",
    )
    .await;
    press(handle, cx, "ctrl-shift-w").await;
    press(handle, cx, "ctrl-shift-w").await;
    handle
        .update(cx, |ws, _, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (0, 1));
            assert!(matches!(ws.tabs[0].current().read(cx).page, Page::Welcome));
        })
        .unwrap();
    preferences::set(Settings::default()).unwrap();
    press(handle, cx, "ctrl-shift-w").await;
    wait(
        handle,
        cx,
        |tem| visible(tem).contains("PS "),
        "replacement PowerShell",
    )
    .await;
    handle.update(cx, |_, w, _| w.remove_window()).unwrap();
    preferences::set(Settings {
        startup: Startup::Bookmarks,
        last_tab: LastTab::Quit,
        ..Settings::default()
    })
    .unwrap();
    let narrow = cx.update(|cx| Bounds::centered(None, size(px(410.), px(600.)), cx));
    let handle = cx
        .open_window(frame::options("TEM · Bookmarks", narrow), |w, cx| {
            cx.new(|cx| Workspace::new(w, cx))
        })
        .await
        .unwrap();
    wait(
        handle,
        cx,
        |tem| tem.bookmarks.is_some(),
        "startup bookmarks",
    )
    .await;
    press(handle, cx, "ctrl-shift-,").await;
    wait(
        handle,
        cx,
        |tem| matches!(tem.page, Page::Settings(_)),
        "narrow settings",
    )
    .await;
    press(handle, cx, "escape").await;
    press(handle, cx, "ctrl-shift-w").await;
    assert!(
        handle.update(cx, |_, _, _| ()).is_err(),
        "last tab did not exit"
    );
    preferences::test_root(None);
    println!("Welcome, settings gear, Ctrl+comma, IME, CMD, last tab and terminal focus OK");
}
