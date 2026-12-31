use super::*;
use crate::{
    bookmarks::Book,
    preferences::{self, Settings, interaction::Bell, network::Panel},
};

async fn type_address(handle: Handle, cx: &mut AsyncApp, text: &str) {
    press(handle, cx, "ctrl-alt-l").await;
    handle
        .update(cx, |ws, window, cx| {
            let bar = ws.tabs[ws.active].current().read(cx).address_bar.clone();
            bar.update(cx, |bar, cx| {
                bar.replace_text_in_range(None, text, window, cx);
                let len = text.encode_utf16().count();
                assert_eq!(
                    bar.text_for_range(0..len, &mut None, window, cx).as_deref(),
                    Some(text)
                );
            });
        })
        .unwrap();
}

async fn unsuccessful_connection(bounds: Bounds<gpui::Pixels>, cx: &mut AsyncApp) {
    let tabs::SavedHost {
        dir,
        bookmark,
        stopped,
        ..
    } = tabs::shell_refusing_host().await;
    preferences::test_root(Some(dir.path().to_owned()));
    preferences::set(Settings::default()).unwrap();
    Book::open(dir.path().join("bookmarks.json"))
        .unwrap()
        .save(None, bookmark.clone())
        .unwrap();
    let handle = cx
        .open_window(
            frame::options("TEM · Unsuccessful SSH", bounds),
            |w, cx| cx.new(|cx| Workspace::new(w, cx)),
        )
        .await
        .unwrap();
    let source = handle
        .update(cx, |ws, _, _| ws.tabs[0].current().entity_id())
        .unwrap();
    let check_tab = |ws: &Workspace| {
        assert_eq!((ws.active, ws.tabs.len()), (0, 1));
        assert_eq!(ws.tabs[0].current().entity_id(), source);
    };
    let uri = format!("ssh://{}@{}", bookmark.username, bookmark.address);
    type_address(handle, cx, &uri).await;
    press(handle, cx, "ctrl-j").await;
    handle
        .update(cx, |ws, _, cx| {
            check_tab(ws);
            assert!(ws.tabs[0].current().read(cx).host_dialog.is_some());
        })
        .unwrap();
    press(handle, cx, "escape").await;
    handle
        .update(cx, |ws, w, cx| {
            check_tab(ws);
            let pane = ws.tabs[0].current().read(cx);
            assert!(pane.host_dialog.is_none() && pane.focus.is_focused(w));
        })
        .unwrap();

    // The saved key logs in successfully, but the server refuses to start the shell.
    type_address(handle, cx, &uri).await;
    press(handle, cx, "enter").await;
    stopped.recv().await.expect("refused shell session leaked");
    let error = crate::i18n::tr("服务器拒绝启动 Shell。", "Server refused to open a shell.");
    let mut refused = false;
    for _ in 0..100 {
        refused = handle
            .update(cx, |ws, _, cx| {
                check_tab(ws);
                let pane = ws.tabs[0].current().read(cx);
                assert!(pane.remote.is_none() && matches!(pane.page, crate::Page::Welcome));
                crate::host_dialog::desktop_test::connection_error(pane, cx) == Some(error)
            })
            .unwrap();
        if refused {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
    assert!(refused, "SSH dialog did not report the refused shell");
    press(handle, cx, "escape").await;
    handle
        .update(cx, |ws, w, cx| {
            check_tab(ws);
            let pane = ws.tabs[0].current().read(cx);
            assert!(pane.host_dialog.is_none() && pane.focus.is_focused(w));
        })
        .unwrap();

    press(handle, cx, "ctrl-,").await;
    let (settings, previous_focus) = handle
        .update(cx, |ws, w, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (1, 2));
            assert!(matches!(
                ws.tabs[1].current().read(cx).page,
                crate::Page::Settings(_)
            ));
            ws.act(super::super::Action::CloseTab(0), w, cx);
            (ws.tabs[0].current().entity_id(), w.focused(cx).unwrap())
        })
        .unwrap();
    type_address(handle, cx, &uri).await;
    press(handle, cx, "ctrl-j").await;
    handle
        .update(cx, |ws, _, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (0, 1));
            assert_eq!(ws.tabs[0].current().entity_id(), settings);
            assert!(ws.tabs[0].current().read(cx).host_dialog.is_some());
        })
        .unwrap();
    press(handle, cx, "escape").await;
    handle
        .update(cx, |ws, w, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (0, 1));
            assert_eq!(ws.tabs[0].current().entity_id(), settings);
            assert!(ws.tabs[0].current().read(cx).host_dialog.is_none());
            assert!(previous_focus.is_focused(w));
            w.remove_window();
        })
        .unwrap();
    preferences::test_root(None);
    println!("Canceled jump, refused shell and Settings-only connection preserved tabs and focus");
}

pub(super) async fn exercise(bounds: Bounds<gpui::Pixels>, cx: &mut AsyncApp) {
    unsuccessful_connection(bounds, cx).await;
    let tabs::SavedHost {
        dir,
        mut bookmark,
        stopped,
        ..
    } = tabs::early_banner_host().await;
    preferences::test_root(Some(dir.path().to_owned()));
    preferences::set(Settings::default()).unwrap();
    let path = dir.path().join("bookmarks.json");
    let uri = format!("ssh://{}@{}", bookmark.username, bookmark.address);
    bookmark.terminal.bell = Some(Bell::Visual);
    bookmark.terminal.panel = Some(Panel::Files);
    bookmark.terminal.keepalive = Some(0);
    Book::open(path.clone())
        .unwrap()
        .save(None, bookmark.clone())
        .unwrap();
    let handle = cx
        .open_window(frame::options("TEM · SSH URI", bounds), |w, cx| {
            cx.new(|cx| Workspace::new(w, cx))
        })
        .await
        .unwrap();
    type_address(handle, cx, "ssh://user@example.org:0").await;
    press(handle, cx, "enter").await;
    press(handle, cx, "escape").await;
    handle
        .update(cx, |ws, w, cx| {
            assert_eq!(ws.tabs.len(), 1);
            let pane = ws.tabs[0].current().read(cx);
            assert!(matches!(pane.page, crate::Page::Welcome) && pane.focus.is_focused(w));
            w.resize(size(px(320.), bounds.size.height));
        })
        .unwrap();
    press(handle, cx, "ctrl-alt-l").await;
    press(handle, cx, "q").await;
    handle
        .update(cx, |ws, w, cx| {
            assert!(w.viewport_size().width < px(360.));
            let bar = ws.tabs[0].current().read(cx).address_bar.clone();
            bar.update(cx, |bar, cx| {
                assert!(bar.is_focused(w));
                assert_eq!(
                    bar.text_for_range(0..1, &mut None, w, cx).as_deref(),
                    Some("q")
                );
            });
        })
        .unwrap();
    press(handle, cx, "escape").await;
    handle.update(cx, |_, w, _| w.resize(bounds.size)).unwrap();
    press(handle, cx, "ctrl-shift-t").await;
    type_address(handle, cx, crate::i18n::tr("欢迎", "welcom")).await;
    press(handle, cx, "down").await;
    press(handle, cx, "enter").await;
    handle
        .update(cx, |ws, w, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (0, 2));
            assert!(ws.tabs[0].current().read(cx).focus.is_focused(w));
            ws.act(super::super::Action::CloseTab(1), w, cx);
        })
        .unwrap();
    // Click the editor and send text through GPUI's registered input handler.
    // A subsequent click on Bookmark must not clear the input on mouse down.
    let center = gpui::point(px(480.), px(frame::TITLE_HEIGHT / 2.));
    splits::pointer(handle, cx, center, center);
    AnyWindowHandle::from(handle)
        .update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let mut key = Keystroke::parse("s").unwrap();
            key.key_char = Some(uri.clone());
            assert!(window.dispatch_keystroke(key, cx));
        })
        .unwrap();
    let button = gpui::point(px(715.), center.y);
    splits::pointer(handle, cx, button, button);
    wait(handle, cx, |tem| tem.bookmark_modal, "bookmark icon click").await;
    press(handle, cx, "escape").await;
    type_address(handle, cx, &uri).await;
    press(handle, cx, "tab").await;
    press(handle, cx, "enter").await;
    wait(
        handle,
        cx,
        |tem| tem.bookmark_modal,
        "new bookmark from address bar",
    )
    .await;
    handle
        .update(cx, |ws, _, cx| {
            let dialog = ws.tabs[0].current().read(cx).bookmarks.clone().unwrap();
            crate::bookmarks::desktop_test::check_uri_draft(
                &dialog,
                &bookmark.address,
                &bookmark.username,
                cx,
            );
        })
        .unwrap();
    press(handle, cx, "escape").await;
    assert_eq!(
        Book::open(path).unwrap().items(),
        std::slice::from_ref(&bookmark)
    );
    type_address(handle, cx, "q").await;
    let first_result = gpui::point(center.x, px(50.));
    splits::pointer(handle, cx, first_result, first_result);
    wait(
        handle,
        cx,
        |tem| {
            let screen = visible(tem);
            tem.files_open
                && screen.contains("SESSION-3")
                && screen.contains(tabs::EARLY_SHELL_BANNER)
        },
        "SSH URI, bookmark panel override and output sent before shell acknowledgment",
    )
    .await;
    splits::pointer(handle, cx, button, button);
    wait(handle, cx, |tem| tem.bookmark_modal, "current SSH bookmark").await;
    handle
        .update(cx, |ws, w, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (1, 2));
            let dialog = ws.tabs[1].current().read(cx).bookmarks.as_ref().unwrap();
            crate::bookmarks::desktop_test::check_saved_uri(dialog, &bookmark, cx);
            assert!(ws.tabs[0].current().read(cx).remote.is_none());
            let remote = ws.tabs[1].current().read(cx).remote.as_ref().unwrap();
            assert_eq!(remote.screen.bell_override, Some(Bell::Visual));
            assert_eq!(remote.target.terminal, bookmark.terminal);
            assert_eq!(preferences::network::current().panel, Panel::Keep);
            assert_eq!(preferences::interaction().bell, Bell::Off);
            w.remove_window();
        })
        .unwrap();
    stopped.recv().await.expect("URI connection leaked");
    preferences::test_root(None);
    println!(
        "SSH address entry, floating editor, tab and bookmark search, and per-profile options passed"
    );
}
