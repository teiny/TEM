//! Save a new address, restore it on a second isolated profile and connect.
use super::*;
use backup::Action;
use gpui::{AnyWindowHandle, AsyncApp, EntityInputHandler, Keystroke, WindowHandle};
use std::{fs, path::Path, sync::Arc, time::Duration};

pub(crate) fn check_uri_draft(
    dialog: &Entity<BookmarkDialog>,
    address: &str,
    user: &str,
    cx: &mut gpui::App,
) {
    dialog.update(cx, |dialog, cx| {
        assert!(dialog.mode == Mode::Edit(None));
        assert_eq!(dialog.draft.address, address);
        assert_eq!(dialog.draft.username, user);
        assert!(dialog.draft.key_path.is_none());
        assert!(dialog.draft.terminal.is_empty());
        dialog.parameters_open = true;
        cx.notify();
    });
}

pub(crate) fn check_saved_uri(
    dialog: &Entity<BookmarkDialog>,
    bookmark: &Bookmark,
    cx: &gpui::App,
) {
    let dialog = dialog.read(cx);
    assert!(dialog.mode == Mode::Edit(Some(0)));
    assert_eq!(&dialog.draft, bookmark);
}

pub(crate) fn open_panel(
    tem: &mut Tem,
    root: &Path,
    bookmark: Bookmark,
    w: &mut Window,
    cx: &mut Context<Tem>,
) {
    let mut book = Book::open(root.join("bookmarks.json")).unwrap();
    book.save(None, bookmark).unwrap();
    tem.bookmark_test_root = Some(root.to_owned());
    tem.bookmarks = Some(BookmarkDialog::open(Ok(book), w, cx));
    cx.notify();
}

async fn restore_backup(
    handle: WindowHandle<Tem>,
    cx: &mut AsyncApp,
    source: &Path,
    target: &Path,
    dialog: &Entity<BookmarkDialog>,
    press: impl Fn(&mut AsyncApp, &'static str),
) {
    let executor = cx.background_executor().clone();
    let frame = || executor.timer(Duration::from_millis(50));
    let language = tr("zh-CN", "en");
    fs::write(source.join("language"), language).unwrap();
    fs::write(target.join("language"), tr("en", "zh-CN")).unwrap();
    let archive_path = source.join("backup.tem");
    let export_path = archive_path.clone();
    let dir = source.to_owned();
    const PASSWORD: &str = "迁移测试 🔐 backup";
    executor
        .spawn(async move {
            let vault = if language == "zh-CN" {
                let v = vault::CredentialsVault::create(
                    dir.join("credentials.temvault"),
                    "source master",
                )?;
                v.set("test", "tester", "isolated fixture")?;
                Some(v)
            } else {
                None
            };
            archive::export(&dir, &export_path, PASSWORD, &[], vault.as_ref())
        })
        .await
        .unwrap();
    let original = fs::read(target.join("bookmarks.json")).unwrap();
    let active = cx.update(|cx| vault::active(cx).unwrap());
    let wait = async |cx: &mut AsyncApp, mode: Mode| {
        for _ in 0..240 {
            frame().await;
            if dialog.update(cx, |d, _| {
                assert_eq!(d.error, None);
                d.mode == mode && !d.protected.busy
            }) {
                frame().await;
                return;
            }
        }
        panic!("Restore dialog did not finish");
    };
    for cancel in [true, false] {
        AnyWindowHandle::from(handle)
            .update(cx, |_, w, cx| {
                dialog.update(cx, |d, cx| {
                    d.begin_restore(archive_path.clone(), w, cx);
                    d.replace_text_in_range(None, PASSWORD, w, cx);
                    let len = PASSWORD.encode_utf16().count();
                    assert!(d.text_for_range(0..len, &mut None, w, cx) == Some("•".repeat(len)));
                });
            })
            .unwrap();
        frame().await;
        if cancel {
            press(cx, "escape");
            wait(cx, Mode::List).await;
        } else {
            press(cx, "enter");
            wait(cx, Mode::Vault(Action::Restore)).await;
            // Repeated Enter must not activate the destructive confirmation.
            press(cx, "enter");
            frame().await;
        }
        dialog.update(cx, |d, cx| {
            assert!(!d.protected.busy && d.protected.password.is_empty());
            assert!(Arc::ptr_eq(&active, &vault::active(cx).unwrap()));
        });
        assert_eq!(fs::read(target.join("bookmarks.json")).unwrap(), original);
    }
    if language == "zh-CN" {
        for _ in 0..2 {
            handle
                .update(cx, |_, w, cx| {
                    dialog.update(cx, |d, cx| {
                        d.replace_text_in_range(None, "目标设备 test master", w, cx);
                    });
                })
                .unwrap();
            press(cx, "tab");
            frame().await;
        }
        press(cx, "enter");
        frame().await;
        assert_eq!(fs::read(target.join("bookmarks.json")).unwrap(), original);
    }
    dialog.update(cx, |d, cx| {
        assert!(d.mode == Mode::Vault(Action::Restore));
        // Simulate a destination with the other UI language.
        crate::i18n::set_for_test(language != "en");
        d.submit_protected(Action::Restore, cx);
    });
    wait(cx, Mode::List).await;
    dialog.update(cx, |d, cx| {
        assert!(vault::active(cx).is_none());
        assert_eq!(d.results.len(), 7);
        assert_eq!(d.book.as_ref().unwrap().groups().len(), 5);
        // The SSH exercise owns a separate vault, unrelated to either profile.
        vault::activate(Some(Arc::into_inner(active).unwrap()), cx);
    });
    assert_eq!(tr("zh-CN", "en"), language);
    assert_eq!(
        target.join("credentials.temvault").exists(),
        language == "zh-CN"
    );
    assert!(!target.join("language").exists());
    let settings = crate::preferences::read(target).unwrap();
    assert_eq!(settings.language.english(), language == "en");
    assert_eq!(crate::preferences::current(), settings);
    assert_eq!(
        fs::read(target.join("bookmarks.json")).unwrap(),
        fs::read(source.join("bookmarks.json")).unwrap()
    );
    println!("Encrypted backup cancelled, previewed and explicitly restored");
}

pub(crate) async fn select_saved_host(
    handle: WindowHandle<Tem>,
    cx: &mut AsyncApp,
    root: &Path,
    address: &str,
    username: &str,
) {
    let source = tempfile::tempdir().unwrap();
    let open = |cx: &mut AsyncApp, dir: &Path| {
        handle
            .update(cx, |tem, w, cx| {
                tem.bookmark_test_root = Some(dir.to_owned());
                let dialog = BookmarkDialog::open(Book::open(dir.join("bookmarks.json")), w, cx);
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
    let dialog = open(cx, source.path());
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
    let saved = Book::open(source.path().join("bookmarks.json")).unwrap();
    assert_eq!(saved.items().len(), 1);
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
            key_path: Some(source.path().join("jump-key")),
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
                d.show_protected(Action::Export, w, cx);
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
    Book::open(root.join("bookmarks.json"))
        .unwrap()
        .add_group("Only on the target")
        .unwrap();
    let dialog = open(cx, root);
    frame().await;
    restore_backup(handle, cx, source.path(), root, &dialog, press).await;
    press(cx, "escape");
    frame().await;
    drop(dialog);
    let dialog = open(cx, root);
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
