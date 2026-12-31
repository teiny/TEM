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
    let selected = dir.path().join("另一份配置");
    std::fs::create_dir(&selected).unwrap();
    std::fs::write(selected.join("settings.json"), b"{}").unwrap();
    handle
        .update(cx, |ws, w, cx| {
            let Page::Settings(page) = &ws.tabs[ws.active].current().read(cx).page else {
                panic!("missing settings")
            };
            page.clone().update(cx, |page, cx| {
                let query = "Profile Directory";
                page.replace_text_in_range(None, query, w, cx);
                page.exercise_profile_directory(&selected, cx);
                page.replace_text_in_range(Some(0..query.len()), "", w, cx);
            });
        })
        .unwrap();
    assert_eq!(
        std::fs::read(selected.join("settings.json")).unwrap(),
        b"{}"
    );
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
    exercise_fonts(handle, cx).await;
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
        .update(cx, |ws, w, cx| {
            let pane = ws.tabs[ws.active].current().read(cx);
            assert!(matches!(pane.page, Page::Terminal));
            assert!(pane.address_bar.read(cx).is_focused(w) && pane.host_dialog.is_none());
        })
        .unwrap();
    press(handle, cx, "escape").await;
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
    // Exercise a real ConPTY under non-default font metrics and restore a
    // split tab after closing the window. Use an isolated, temporary profile.
    use preferences::appearance::{Appearance, Scheme, Theme};
    let host = tabs::saved_host(true).await;
    preferences::test_root(Some(host.dir.path().to_owned()));
    let id = super::super::session::reference(&host.bookmark).unwrap();
    let mut book = crate::bookmarks::Book::open(host.dir.path().join("bookmarks.json")).unwrap();
    book.save(None, host.bookmark).unwrap();
    preferences::set(Settings {
        startup: Startup::Terminal,
        restore_session: true,
        appearance: Appearance {
            size: 20,
            line_height: 150,
            zoom: 120,
            opacity: 90,
            font: "Missing TEM Test Font".into(),
            theme: Theme::Light,
            scheme: Scheme::Dracula,
            ..Default::default()
        },
        ..Settings::default()
    })
    .unwrap();
    let handle = cx
        .open_window(frame::options("TEM · Zoom", bounds), |w, cx| {
            cx.new(|cx| Workspace::new(w, cx))
        })
        .await
        .unwrap();
    wait(
        handle,
        cx,
        |tem| visible(tem).contains("PS "),
        "scaled terminal",
    )
    .await;
    handle
        .update(cx, |ws, w, cx| {
            assert_eq!(crate::screen::cell_h(), 36.);
            assert_eq!(crate::appearance::face(), "Consolas");
            assert_ne!(crate::appearance::rgb(0x1f1f1f), gpui::rgb(0x1f1f1f));
            assert_eq!(preferences::appearance().scheme.palette().bg, 0x282a36);
            ws.tabs[0].current().update(cx, |tem, cx| {
                let caret = tem.screen.caret(tem.bounds);
                assert_eq!(caret.size.height, px(36.));
                tem.replace_and_mark_text_in_range(None, "zhongwen", None, w, cx);
                tem.replace_text_in_range(None, "echo 中文缩放", w, cx);
            });
        })
        .unwrap();
    press(handle, cx, "enter").await;
    wait(
        handle,
        cx,
        |tem| visible(tem).matches("中文缩放").count() >= 2,
        "scaled IME echo",
    )
    .await;
    press(handle, cx, "ctrl-shift-t").await;
    press(handle, cx, "ctrl-shift-d").await;
    handle
        .update(cx, |ws, w, cx| {
            assert_eq!(ws.tabs[1].focused, 1);
            // Leave an inactive bookmarked pane to resume on first focus.
            ws.tabs[0]
                .current()
                .update(cx, |tem, _| tem.resume = Some(id));
            ws.request_exit(w, cx);
        })
        .unwrap();
    preferences::init();
    let handle = cx
        .open_window(frame::options("TEM · Restore", bounds), |w, cx| {
            cx.new(|cx| Workspace::new(w, cx))
        })
        .await
        .unwrap();
    handle
        .update(cx, |ws, w, cx| {
            assert_eq!(
                (
                    ws.active,
                    ws.tabs.len(),
                    ws.tabs[1].panes.len(),
                    ws.tabs[1].focused
                ),
                (1, 2, 2, 1)
            );
            let pending = ws.tabs[0].current().read(cx);
            assert!(!visible(pending).contains("中文缩放"));
            assert!(
                pending.host_dialog.is_none()
                    && pending.remote.is_none()
                    && pending.resume == Some(id)
            );
            assert_eq!(w.rem_size(), crate::appearance::px(16.));
        })
        .unwrap();
    press(handle, cx, "ctrl-tab").await;
    wait(
        handle,
        cx,
        |tem| tem.remote.is_some() && visible(tem).contains("SESSION-3"),
        "resumed bookmark",
    )
    .await;
    let before = handle
        .update(cx, |ws, w, cx| ws.tabs[0].current().read(cx).layout(w).grid)
        .unwrap();
    preferences::set(Settings::default()).unwrap();
    cx.update(|cx| cx.refresh_windows());
    wait(
        handle,
        cx,
        |tem| {
            let grid = tem.grid;
            grid != before && visible(tem).contains(&format!("SIZE-{}x{}", grid.cols, grid.rows))
        },
        "live SSH size after font and zoom reset",
    )
    .await;
    handle.update(cx, |_, w, _| w.remove_window()).unwrap();
    host.stopped
        .recv()
        .await
        .expect("resumed connection leaked");
    preferences::test_root(None);
    println!("Welcome, settings gear, Ctrl+comma, IME, CMD, last tab and terminal focus OK");
}

async fn exercise_fonts(handle: Handle, cx: &mut AsyncApp) {
    use crate::appearance;
    let page = handle
        .update(cx, |ws, _, cx| {
            let Page::Settings(page) = &ws.tabs[ws.active].current().read(cx).page else {
                panic!("missing settings");
            };
            page.clone()
        })
        .unwrap();
    let search = |cx: &mut AsyncApp, name: &str| {
        handle
            .update(cx, |_, w, cx| {
                page.update(cx, |page, cx| {
                    assert_eq!(page.query(), "目录");
                    page.open_fonts(w, cx);
                    assert!(page.should_handle_escape());
                    page.replace_text_in_range(None, name, w, cx);
                })
            })
            .unwrap();
    };
    search(cx, "Missing TEM Test Font");
    press(handle, cx, "enter").await;
    assert!(cx.update(|cx| page.read(cx).should_handle_escape()));
    press(handle, cx, "escape").await;
    search(cx, "");
    press(handle, cx, "down").await;
    press(handle, cx, "escape").await;
    assert!(preferences::appearance().font.is_empty());

    // An installed proportional family must still apply even though the
    // optional monospace check rejects it. Keep this independent of user fonts.
    search(cx, "Arial");
    press(handle, cx, "enter").await;
    preferences::init();
    assert_eq!(preferences::appearance().font, "Arial");
    assert_eq!(appearance::face(), "Arial");
    assert!(!appearance::batch_ascii());

    if cx.update(|cx| {
        appearance::font_names(cx)
            .iter()
            .any(|names| names.iter().any(|n| n == "等距更纱黑体 SC"))
    }) {
        search(cx, "等距更纱黑体 SC");
        press(handle, cx, "enter").await;
        preferences::init();
        assert_eq!(preferences::appearance().font, "Sarasa Mono SC");
        assert_eq!(appearance::face(), "Sarasa Mono SC");
        println!("Applied Sarasa Mono SC via localized family name");
    }
    search(cx, "Consolas");
    press(handle, cx, "enter").await;
    assert!(preferences::appearance().font.is_empty());
    assert_eq!(appearance::face(), "Consolas");
    assert!(appearance::batch_ascii());
    assert_eq!(cx.update(|cx| page.read(cx).query().to_owned()), "目录");
    println!("Font picker search, cancel, missing family, proportional grid and profile reload OK");
}
