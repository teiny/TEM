//! Save a new address in an isolated book, then open a fresh copy to connect.
use super::*;
use gpui::{AnyWindowHandle, AsyncApp, EntityInputHandler, Keystroke, WindowHandle};
use std::{path::Path, time::Duration};

pub(crate) async fn select_saved_host(
    handle: WindowHandle<Tem>,
    cx: &mut AsyncApp,
    root: &Path,
    address: &str,
    username: &str,
) {
    let path = root.join("bookmarks.json");
    let open = |cx: &mut AsyncApp| {
        handle
            .update(cx, |tem, w, cx| {
                let dialog = BookmarkDialog::open(Book::open(path.clone()), w, cx);
                tem.bookmarks = Some(dialog.clone());
                cx.notify();
                dialog
            })
            .unwrap()
    };
    let press = |cx: &mut AsyncApp, key: &'static str| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, w, cx| {
                w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
            })
            .unwrap();
    };
    let executor = cx.background_executor().clone();
    let frame = || executor.timer(Duration::from_millis(100));
    let dialog = open(cx);
    frame().await;
    dialog.update(cx, |d, cx| d.edit(None, cx));
    for (i, value) in ["本地 测试", address, username].into_iter().enumerate() {
        if i != 0 {
            press(cx, "tab");
        }
        frame().await;
        handle
            .update(cx, |_, w, cx| {
                dialog.update(cx, |d, cx| d.replace_text_in_range(None, value, w, cx));
            })
            .unwrap();
    }
    press(cx, "enter");
    frame().await;
    assert_eq!(Book::open(path.clone()).unwrap().items().len(), 1);
    press(cx, "escape");
    frame().await;
    drop(dialog);
    let dialog = open(cx);
    frame().await;
    handle
        .update(cx, |_, w, cx| {
            dialog.update(cx, |d, cx| {
                d.replace_and_mark_text_in_range(None, "ceshi", None, w, cx);
                d.replace_text_in_range(None, "测试", w, cx);
                assert_eq!(d.query, "测试");
            });
        })
        .unwrap();
    frame().await;
    press(cx, "enter");
    frame().await;
    handle
        .update(cx, |tem, _, _| {
            assert!(tem.bookmarks.is_none() && tem.host_dialog.is_some());
        })
        .unwrap();
    println!("Bookmark saved, reopened, searched and selected");
}
