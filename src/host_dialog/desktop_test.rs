//! Exercise the live window against an isolated server and trust directory.
use super::*;
use crate::bookmarks::vault::{self, CredentialsVault};
use crate::ssh::auth_tests::desktop_server;
use crate::windows_test::visible;
use gpui::{AnyWindowHandle, AsyncApp, Keystroke, WindowHandle};
use std::time::Duration;
use zeroize::Zeroizing;

pub(crate) async fn exercise(handle: WindowHandle<Tem>, cx: &mut AsyncApp) {
    let press = |cx: &mut AsyncApp, key: &'static str| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, window, cx| {
                window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
            })
            .unwrap();
    };
    let executor = cx.background_executor().clone();
    let frame = || executor.timer(Duration::from_millis(100));
    frame().await;
    press(cx, "ctrl-shift-h");
    frame().await;
    let dialog = handle
        .update(cx, |tem, window, cx| {
            let dialog = tem.host_dialog.clone().expect("SSH shortcut");
            assert!(dialog.read(cx).focus.is_focused(window));
            dialog
        })
        .unwrap();
    for c in "example.test".split("").filter(|c| !c.is_empty()) {
        press(cx, c);
    }
    let dir = tempfile::tempdir().unwrap();
    let vault_dir = tempfile::tempdir().unwrap();
    let vault_path = vault_dir.path().join("test.temvault");
    let test_vault = executor
        .spawn(async move {
            let master = Zeroizing::new(format!("{:032x}", rand::random::<u128>()));
            CredentialsVault::create(vault_path, &master)
        })
        .await
        .unwrap();
    cx.update(|cx| {
        assert!(vault::active(cx).is_none());
        vault::activate(Some(test_vault), cx);
    });
    let (started, writing) = tokio::sync::oneshot::channel();
    let (resume, paused) = tokio::sync::oneshot::channel();
    let (address, username, password, finished) = desktop_server(Some((started, paused)));
    dialog.update(cx, |dialog, cx| {
        assert_eq!(dialog.address, "example.test");
        dialog.edit(0..0, "user@", cx);
        assert!(dialog.invalid);
        assert_eq!(dialog.address, "example.test");
        let end = dialog.address.len();
        dialog.terminal.keepalive = Some(0);
        dialog.edit(end..end, ":2222", cx);
        assert!(!dialog.invalid);
        assert!(dialog.terminal.is_empty());
    });
    press(cx, "escape");
    frame().await;
    crate::bookmarks::desktop_test::select_saved_host(handle, cx, dir.path(), &address, username)
        .await;
    let dialog = handle
        .update(cx, |tem, _, _| tem.host_dialog.clone().unwrap())
        .unwrap();
    let replace = |cx: &mut AsyncApp, text: &str| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, window, cx| {
                dialog.update(cx, |view, cx| {
                    view.replace_text_in_range(None, text, window, cx)
                });
            })
            .unwrap();
    };
    let wait_for = async |cx: &mut AsyncApp, ready: fn(&State) -> bool| {
        for _ in 0..60 {
            frame().await;
            if dialog.update(cx, |view, _| ready(&view.state)) {
                // Let the newly focused element register its input handler.
                frame().await;
                return;
            }
        }
        panic!("SSH dialog did not reach the expected state");
    };
    dialog.update(cx, |dialog, _| assert_eq!(dialog.address, address));
    // Selecting a bookmark already started the probe. Only the new host's
    // fingerprint requires explicit approval.
    wait_for(cx, |state| matches!(state, State::Confirm(_))).await;
    press(cx, "enter");
    dialog.update(cx, |view, _| {
        assert!(matches!(view.state, State::Confirm(_)))
    });
    press(cx, "ctrl-enter");
    wait_for(cx, |state| matches!(state, State::Login)).await;
    // The saved username is already in place and the password must still be empty.
    let slot = dialog.update(cx, |view, cx| {
        assert!(view.bookmarked && view.login.text_for_range(0..1).is_none());
        view.toggle_credential_save(cx);
        view.credential_slot().unwrap()
    });
    let stored = async |cx: &mut AsyncApp| {
        let vault = cx.update(|cx| vault::active(cx).unwrap());
        let key = slot.clone();
        executor
            .spawn(async move {
                vault.get(&key).unwrap().map(|(account, bytes)| {
                    let bytes = Zeroizing::new(bytes);
                    assert!(account == username);
                    bytes
                })
            })
            .await
    };
    frame().await;
    press(cx, "x");
    dialog.update(cx, |view, _| {
        assert!(view.login.text_for_range(0..1).as_deref() == Some("•"))
    });
    press(cx, "enter");
    wait_for(cx, |state| matches!(state, State::Login)).await;
    dialog.update(cx, |view, _| {
        assert!(view.login.text_for_range(0..1).is_none())
    });
    assert!(
        stored(cx).await.is_none(),
        "failed login wrote a credential"
    );
    replace(cx, &password);
    press(cx, "enter");
    let wait_remote = async |cx: &mut AsyncApp, marker: &str| {
        for _ in 0..60 {
            frame().await;
            if handle
                .update(cx, |tem, _, _| {
                    tem.remote.is_some() && tem.interactive() && visible(tem).contains(marker)
                })
                .unwrap()
            {
                return;
            }
        }
        panic!("missing remote marker {marker}");
    };
    wait_remote(cx, "SESSION-1").await;
    // Saving runs independently of shell startup.
    for _ in 0..30 {
        if stored(cx).await.is_some() {
            break;
        }
        frame().await;
    }
    assert!(
        stored(cx)
            .await
            .is_some_and(|bytes| bytes.as_slice() == password.as_bytes())
    );
    crate::explorer::desktop_test::exercise(handle, cx, dir.path(), writing, resume).await;
    let initial = handle
        .update(cx, |tem, window, cx| {
            assert!(tem.host_dialog.is_none() && tem.focus.is_focused(window));
            let initial = tem.layout(window).grid;
            tem.replace_text_in_range(None, "第一会话", window, cx);
            window.resize(gpui::size(px(780.), px(520.)));
            initial
        })
        .unwrap();
    wait_remote(cx, "第一会话").await;
    let dimensions = handle
        .update(cx, |tem, w, _| {
            let grid = tem.layout(w).grid;
            assert_ne!(grid, initial);
            format!("SIZE-{}x{}", grid.cols, grid.rows)
        })
        .unwrap();
    wait_remote(cx, &dimensions).await;
    press(cx, "ctrl-shift-e");
    crate::explorer::desktop_test::check_remote(handle, cx, "/受限").await;
    press(cx, "ctrl-d");
    for _ in 0..60 {
        frame().await;
        if handle
            .update(cx, |tem, _, _| tem.remote.as_ref().unwrap().ended())
            .unwrap()
        {
            break;
        }
    }
    handle
        .update(cx, |tem, w, cx| {
            assert!(tem.remote.as_ref().unwrap().ended());
            assert!(!tem.interactive());
            tem.replace_text_in_range(None, "stale-input", w, cx);
            tem.replace_and_mark_text_in_range(None, "stale-ime", None, w, cx);
            assert!(tem.composition.text.is_empty());
        })
        .unwrap();
    press(cx, "ctrl-shift-h");
    frame().await;
    let reconnect = handle
        .update(cx, |tem, _, _| tem.host_dialog.clone().unwrap())
        .unwrap();
    reconnect.update(cx, |view, cx| {
        assert!(matches!(view.state, State::Login) && view.reconnect && view.bookmarked);
        assert!(view.login.text_for_range(0..1).is_none());
        assert!(view.credential_slot().unwrap() == slot);
        view.access_credential(false, cx);
    });
    let wait_credential = async |cx: &mut AsyncApp, expected: &str| {
        for _ in 0..30 {
            frame().await;
            if reconnect.update(cx, |view, _| view.credential_ready(expected)) {
                return;
            }
        }
        panic!("credential action did not finish in the login dialog");
    };
    wait_credential(cx, &password).await;
    reconnect.update(cx, |view, cx| {
        assert!(view.login.text_for_range(0..1).as_deref() == Some("•"));
        view.access_credential(true, cx);
    });
    wait_credential(cx, "").await;
    assert!(
        stored(cx).await.is_none(),
        "forgotten credential still present"
    );
    cx.update(|cx| {
        vault::activate(None, cx);
        assert!(vault::active(cx).is_none());
    });
    vault_dir.close().unwrap();
    reconnect.update(cx, |view, cx| {
        assert!(view.login.text_for_range(0..1).is_none());
        view.login.edit(None, &password);
        cx.notify();
    });
    press(cx, "enter");
    wait_remote(cx, "SESSION-2").await;
    println!(
        "Vault saved only after authentication, filled and forgot, manual login with locked vault OK"
    );
    // Reconnection must not reuse the inaccessible path from the old session.
    crate::explorer::desktop_test::check_remote(handle, cx, "/中文 目录").await;
    press(cx, "ctrl-shift-e");
    handle
        .update(cx, |tem, w, cx| {
            let page = visible(tem);
            assert!(
                !page.contains("SESSION-1")
                    && !page.contains("第一会话")
                    && !page.contains("stale-input")
            );
            tem.return_local(w, cx);
            tem.bookmark_test_root = None;
            assert!(!visible(tem).contains("stale-input"));
            w.resize(gpui::size(px(960.), px(600.)));
        })
        .unwrap();
    frame().await;
    finished
        .recv()
        .await
        .expect("SSH connection was not released");
    dir.close().unwrap();
    println!("SSH login, resize, disconnect, fresh session and local isolation OK");
    press(cx, "ctrl-shift-h");
    frame().await;
    let dialog = handle
        .update(cx, |tem, _, _| tem.host_dialog.clone().unwrap())
        .unwrap();
    dialog.update(cx, |dialog, cx| {
        dialog.state = State::Done(Err(Failure::Changed {
            saved: format!("SHA256:{}", "A".repeat(43)),
            received: format!("SHA256:{}", "B".repeat(43)),
        }));
        dialog.decide(true, cx);
        assert!(matches!(
            dialog.state,
            State::Done(Err(Failure::Changed { .. }))
        ));
        cx.notify();
    });
    frame().await;
    press(cx, "escape");
    handle
        .update(cx, |tem, window, _| {
            assert!(tem.host_dialog.is_none());
            assert!(tem.focus.is_focused(window));
        })
        .unwrap();
    println!("SSH dialog input, explicit consent and focus restoration OK");
    jump_login(handle, cx, false).await;
    jump_login(handle, cx, true).await;
    rejected_login(handle, cx, Some(LoginMode::Automatic)).await;
    rejected_login(handle, cx, Some(LoginMode::Manual)).await;
    rejected_login(handle, cx, None).await;
}

async fn rejected_login(handle: WindowHandle<Tem>, cx: &mut AsyncApp, mode: Option<LoginMode>) {
    use crate::bookmarks::vault::Scope;
    use crate::ssh::auth_tests::tabs;
    let host = tabs::saved_host(false).await;
    let vault = host.vault.unwrap();
    let b = host.bookmark;
    let slot = Scope::Direct.slot(&b.address, &b.username, None).unwrap();
    let expired = "expired test credential";
    vault.set(&slot, &b.username, expired).unwrap();
    let dialog = handle
        .update(cx, |tem, w, cx| {
            tem.bookmark_test_root = Some(host.dir.path().to_owned());
            vault::activate(Some(vault), cx);
            if let Some(mode) = mode {
                tem.connect_bookmark(b, mode, w, cx);
            } else {
                // Even an unlocked vault and matching username must not trigger URI autologin.
                tem.connect_uri(b, w, cx);
            }
            tem.host_dialog.clone().unwrap()
        })
        .unwrap();
    if mode != Some(LoginMode::Automatic) {
        for _ in 0..80 {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            if dialog.update(cx, |d, _| d.credential_ready("")) {
                break;
            }
        }
        dialog.update(cx, |d, cx| {
            assert!(d.credential_ready(""));
            assert_eq!(d.bookmarked, mode.is_some());
            d.login.edit(None, expired);
            d.submit_login(cx);
        });
    }
    // The isolated server closes after one authentication attempt.
    host.stopped
        .recv()
        .await
        .expect("expected one failed login");
    for _ in 0..80 {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        if dialog.update(cx, |d, _| matches!(d.state, State::Login)) {
            break;
        }
    }
    handle
        .update(cx, |tem, _, cx| {
            assert!(tem.remote.is_none());
            assert!(vault::active(cx).unwrap().get(&slot).unwrap().is_some());
            tem.bookmark_test_root = None;
            vault::activate(None, cx);
        })
        .unwrap();
    AnyWindowHandle::from(handle)
        .update(cx, |_, w, cx| {
            dialog.update(cx, |d, cx| {
                assert!(matches!(d.state, State::Login));
                assert!(d.login.text_for_range(0..1).is_none());
                d.close(w, cx);
            });
        })
        .unwrap();
    println!("Rejected password returned to manual login without another attempt");
}

async fn jump_login(handle: WindowHandle<Tem>, cx: &mut AsyncApp, bookmarked: bool) {
    use crate::bookmarks::{Bookmark, JumpBookmark, LoginMode, vault::Scope};
    use crate::preferences::{
        self,
        interaction::Bell,
        network::{Panel, Title},
    };
    use crate::ssh::auth_tests::routing::{TARGET, desktop_jump};
    let press = |cx: &mut AsyncApp, key: &'static str| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, w, cx| {
                w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx)
            })
            .unwrap();
    };
    let executor = cx.background_executor().clone();
    let frame = || executor.timer(Duration::from_millis(70));
    let dir = tempfile::tempdir().unwrap();
    let server = desktop_jump();
    let original = preferences::current();
    let mut settings = original.clone();
    settings.network.hide_address = true;
    settings.network.title = Title::Bookmark;
    settings.network.lock_minutes = 5;
    settings.network.panel = Panel::Collapse;
    preferences::set_for_test(settings);
    if bookmarked {
        let path = dir.path().join("credentials.temvault");
        let user = server.username;
        let hop = server.address.clone();
        let password = server.password.clone();
        let target_password = server.target_password.clone();
        let saved = executor
            .spawn(async move {
                let master = Zeroizing::new(format!("{:032x}", rand::random::<u128>()));
                let saved = CredentialsVault::create(path, &master).unwrap();
                let jump = Scope::Jump(TARGET, user, None)
                    .slot(&hop, user, None)
                    .unwrap();
                let via = Scope::Via(&hop, user, None)
                    .slot(TARGET, user, None)
                    .unwrap();
                saved.set(&jump, user, &password).unwrap();
                saved.set(&via, user, &target_password).unwrap();
                saved
            })
            .await;
        handle
            .update(cx, |tem, w, cx| {
                vault::activate(Some(saved), cx);
                tem.bookmark_test_root = Some(dir.path().to_owned());
                let bookmark = Bookmark {
                    name: "jump".into(),
                    group: "build".into(),
                    address: TARGET.into(),
                    username: user.into(),
                    directory: "/srv".into(),
                    terminal: TerminalOverrides {
                        bell: Some(Bell::Visual),
                        panel: Some(Panel::Files),
                        keepalive: Some(0),
                        ..Default::default()
                    },
                    jump: Some(JumpBookmark {
                        address: server.address.clone(),
                        username: user.into(),
                        key_path: None,
                    }),
                    ..Default::default()
                };
                tem.connect_bookmark(bookmark, LoginMode::Automatic, w, cx);
                let dialog = tem.host_dialog.as_ref().unwrap().read(cx);
                assert!(
                    dialog.bookmarked
                        && dialog.address == server.address
                        && dialog.directory == "/srv"
                );
                assert!(
                    matches!(&dialog.route, Route::Jump{destination,..} if destination == TARGET)
                );
            })
            .unwrap();
    } else {
        handle
            .update(cx, |tem, _, cx| tem.set_files_open(true, cx))
            .unwrap();
        press(cx, "ctrl-shift-h");
    }
    frame().await;
    let dialog = handle
        .update(cx, |tem, _, _| tem.host_dialog.clone().unwrap())
        .unwrap();
    let wait = async |cx: &mut AsyncApp, ready: fn(&HostDialog) -> bool| {
        for _ in 0..90 {
            frame().await;
            if dialog.update(cx, |d, _| ready(d)) {
                return;
            }
        }
        panic!("jump login did not reach expected step");
    };
    if !bookmarked {
        // A target entered before switching routes must not become the jump login.
        dialog.update(cx, |d, cx| {
            d.store = Some(HostStore::new(dir.path().join("host-keys")));
            d.edit(0..0, TARGET, cx);
        });
        press(cx, "ctrl-j");
        frame().await;
        dialog.update(cx, |d, cx| {
            assert!(matches!(d.route, Route::Jump { .. }) && d.address.is_empty());
            d.edit(0..0, &server.address, cx);
        });
    }
    for (address, secret) in [
        (&*server.address, &server.password),
        (TARGET, &server.target_password),
    ] {
        if !bookmarked {
            wait(cx, |d| matches!(d.state, State::Input)).await;
            press(cx, "enter");
        }
        wait(cx, |d| matches!(d.state, State::Confirm(_))).await;
        dialog.update(cx, |d, _| assert_eq!(d.address, address));
        press(cx, "ctrl-enter");
        if bookmarked {
            // Both saved accounts now sign in without another keypress.
            continue;
        }
        wait(cx, |d| matches!(d.state, State::Done(Ok(Verified::Saved)))).await;
        press(cx, "enter");
        wait(cx, |d| matches!(d.state, State::Login)).await;
        dialog.update(cx, |d, cx| {
            assert_eq!(d.login.selection(), 0..0);
            d.login.edit(None, server.username);
            cx.notify();
        });
        press(cx, "enter");
        dialog.update(cx, |d, cx| {
            assert!(d.login.text_for_range(0..1).is_none());
            d.login.edit(None, secret);
            cx.notify();
        });
        press(cx, "enter");
    }
    for _ in 0..90 {
        frame().await;
        if handle
            .update(cx, |tem, _, _| {
                tem.remote.is_some() && visible(tem).contains("SESSION-1")
            })
            .unwrap()
        {
            break;
        }
    }
    handle
        .update(cx, |tem, w, cx| {
            let remote = tem.remote.as_ref().unwrap();
            assert!(remote.active() && tem.focus.is_focused(w));
            assert_eq!(remote.target.address, TARGET);
            assert_eq!(remote.target.via.as_ref().unwrap().address, server.address);
            assert!(!remote.status().contains(TARGET));
            assert!(!remote.status().contains(&server.address));
            assert_eq!(tem.files_open, bookmarked);
            assert_eq!(
                remote.screen.bell_override,
                bookmarked.then_some(Bell::Visual)
            );
            if bookmarked {
                assert_eq!(remote.title(), "jump");
                let saved = remote.target.bookmark().unwrap();
                assert_eq!(saved.group, "build");
                assert_eq!(saved.terminal.panel, Some(Panel::Files));
                assert_eq!(saved.terminal.keepalive, Some(0));
                assert_eq!(saved.jump.unwrap().address, server.address);
                vault::activity_after_idle_for_test(Duration::from_secs(301), cx);
                assert!(vault::active(cx).is_none());
                assert!(remote.active());
            } else {
                assert!(remote.target.bookmark().is_none());
                assert_eq!(remote.title(), format!("{}@••••", server.username));
            }
            assert!(tem.host_dialog.is_none());
            assert!(visible(tem).contains("SESSION-1"));
            assert!(matches!(dialog.read(cx).route, Route::Direct));
        })
        .unwrap();
    preferences::set_for_test(original);
    if bookmarked {
        println!(
            "Saved jump and destination credentials connected with only first-use host checks"
        );
        handle
            .update(cx, |tem, _, cx| tem.set_files_open(false, cx))
            .unwrap();
    } else {
        crate::ports::desktop_test::exercise(handle, cx).await;
    }
    press(cx, "ctrl-d");
    for _ in 0..90 {
        frame().await;
        if handle
            .update(cx, |tem, _, _| tem.remote.as_ref().unwrap().ended())
            .unwrap()
        {
            break;
        }
    }
    press(cx, "ctrl-shift-h");
    frame().await;
    handle
        .update(cx, |tem, _, cx| {
            let view = tem.host_dialog.as_ref().unwrap().read(cx);
            assert!(view.reconnect && matches!(view.state, State::Login));
            assert_eq!(view.terminal.panel, bookmarked.then_some(Panel::Files));
            assert!(matches!(&view.route,Route::Jump{destination,..} if destination==TARGET));
            assert_eq!(view.address, server.address);
            assert!(view.login.text_for_range(0..1).is_none());
        })
        .unwrap();
    press(cx, "escape");
    handle
        .update(cx, |tem, w, cx| {
            tem.return_local(w, cx);
            tem.bookmark_test_root = None;
        })
        .unwrap();
    server
        .stopped
        .recv()
        .await
        .expect("jump worker did not exit");
    dir.close().unwrap();
    if !bookmarked {
        println!("Jump and target verified separately, port stopped, reconnect starts at jump");
    }
}
