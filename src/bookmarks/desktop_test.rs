//! Save a new address in an isolated book, then open a fresh copy to connect.
use super::*;
use gpui::{AnyWindowHandle, AsyncApp, EntityInputHandler, Keystroke, WindowHandle};
use std::{path::Path, time::Duration};

pub(crate) fn open_panel(tem: &mut Tem, root: &Path, w: &mut Window, cx: &mut Context<Tem>) {
    let mut book = Book::open(root.join("bookmarks.json")).unwrap();
    book.save(
        None,
        Bookmark {
            group: "研发/测试".into(),
            name: "QA".into(),
            address: "qa.example.org:2222".into(),
            username: "tester".into(),
            ..Default::default()
        },
    )
    .unwrap();
    tem.bookmarks = Some(BookmarkDialog::open(Ok(book), w, cx));
    cx.notify();
}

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
    for (i, value) in ["本地 测试", address, username, "研发/测试", "/中文 目录"]
        .into_iter()
        .enumerate()
    {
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
    dialog.update(cx, |d, cx| {
        d.copy(0, cx);
        d.draft.name = "API Gateway".into();
        d.draft.username = "deploy".into();
        d.draft.address = "api.example.org:2222".into();
        d.draft.directory = "/srv/app".into();
        d.draft.group = "生产/北京".into();
        d.draft.jump = Some(JumpBookmark {
            address: "gateway.example.org".into(),
            username: "ops".into(),
            key_path: None,
        });
        d.focus_field(Field::Name);
    });
    frame().await;
    press(cx, "enter");
    frame().await;
    dialog.update(cx, |d, cx| {
        assert!(d.mode == Mode::List);
        d.edit_group(None, "生产/上海".into(), cx);
        d.save(cx);
        assert_eq!(d.book.as_ref().unwrap().groups().len(), 5);
        assert_eq!(d.results.len(), 7);
    });
    frame().await;
    // The backup password must never be exposed through GPUI text services.
    AnyWindowHandle::from(handle)
        .update(cx, |_, w, cx| {
            dialog.update(cx, |d, cx| {
                d.show_protected(backup::Action::Export, w, cx);
                d.replace_text_in_range(None, "temporary 🔐", w, cx);
                assert_eq!(
                    d.text_for_range(0..12, &mut None, w, cx),
                    Some("•".repeat(12))
                );
            });
        })
        .unwrap();
    frame().await;
    press(cx, "escape");
    frame().await;
    dialog.update(cx, |d, _| {
        assert!(d.protected.password.is_empty());
        assert!(d.mode == Mode::List);
    });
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
