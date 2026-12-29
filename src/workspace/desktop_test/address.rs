use super::*;
use crate::{
    bookmarks::Book,
    preferences::{self, Settings, interaction::Bell, network::Panel},
};

async fn type_uri(handle: Handle, cx: &mut AsyncApp, uri: &str) {
    press(handle, cx, "ctrl-alt-l").await;
    handle
        .update(cx, |ws, window, cx| {
            let bar = ws.tabs[ws.active].current().read(cx).address_bar.clone();
            bar.update(cx, |bar, cx| {
                bar.replace_text_in_range(None, uri, window, cx);
                let len = uri.encode_utf16().count();
                assert_eq!(
                    bar.text_for_range(0..len, &mut None, window, cx).as_deref(),
                    Some(uri)
                );
            });
        })
        .unwrap();
}

pub(super) async fn exercise(bounds: Bounds<gpui::Pixels>, cx: &mut AsyncApp) {
    let tabs::SavedHost {
        dir,
        mut bookmark,
        stopped,
        ..
    } = tabs::saved_host(true).await;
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
    type_uri(handle, cx, "ssh://user@example.org:0").await;
    press(handle, cx, "enter").await;
    press(handle, cx, "escape").await;
    handle
        .update(cx, |ws, w, cx| {
            assert_eq!(ws.tabs.len(), 1);
            let pane = ws.tabs[0].current().read(cx);
            assert!(matches!(pane.page, crate::Page::Welcome) && pane.focus.is_focused(w));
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
    type_uri(handle, cx, &uri).await;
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
    type_uri(handle, cx, &uri).await;
    press(handle, cx, "enter").await;
    wait(
        handle,
        cx,
        |tem| tem.files_open && visible(tem).contains("SESSION-3"),
        "SSH URI and bookmark panel override",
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
    println!("SSH address entry, bookmark draft, direct login and per-profile options passed");
}
