//! Exercise the live window against an isolated server and trust directory.
use super::*;
use crate::ssh::auth_tests::desktop_server;
use crate::windows_test::visible;
use gpui::{AnyWindowHandle, AsyncApp, Keystroke, WindowHandle};
use std::time::Duration;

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
    let (started, writing) = tokio::sync::oneshot::channel();
    let (resume, paused) = tokio::sync::oneshot::channel();
    let (address, username, password, finished) = desktop_server(Some((started, paused)));
    dialog.update(cx, |dialog, cx| {
        assert_eq!(dialog.address, "example.test");
        dialog.edit(0..0, "user@", cx);
        assert!(dialog.invalid);
        assert_eq!(dialog.address, "example.test");
        let end = dialog.address.len();
        dialog.edit(end..end, ":2222", cx);
        assert!(!dialog.invalid);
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
    dialog.update(cx, |dialog, _| {
        assert_eq!(dialog.address, address);
        dialog.store = Some(HostStore::new(dir.path().to_owned()));
    });
    press(cx, "enter");
    wait_for(cx, |state| matches!(state, State::Confirm(_))).await;
    press(cx, "enter");
    dialog.update(cx, |view, _| {
        assert!(matches!(view.state, State::Confirm(_)))
    });
    press(cx, "ctrl-enter");
    wait_for(cx, |state| {
        matches!(state, State::Done(Ok(Verified::Saved)))
    })
    .await;
    press(cx, "enter");
    wait_for(cx, |state| matches!(state, State::Login)).await;
    // The saved username is already in place and the password must still be empty.
    dialog.update(cx, |view, _| {
        assert!(view.login.text_for_range(0..1).is_none())
    });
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
        assert!(matches!(view.state, State::Login) && view.reconnect);
        assert!(view.login.text_for_range(0..1).is_none());
        view.login.edit(None, &password);
        cx.notify();
    });
    press(cx, "enter");
    wait_remote(cx, "SESSION-2").await;
    // Reconnection must not reuse the inaccessible path from the old session.
    crate::explorer::desktop_test::check_remote(handle, cx, "/").await;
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
    jump_login(handle, cx).await;
}

async fn jump_login(handle: WindowHandle<Tem>, cx: &mut AsyncApp) {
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
    press(cx, "ctrl-shift-h");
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
    // A target entered before switching routes must not become the jump login.
    dialog.update(cx, |d, cx| {
        d.store = Some(HostStore::new(dir.path().to_owned()));
        d.edit(0..0, TARGET, cx);
    });
    press(cx, "ctrl-j");
    frame().await;
    dialog.update(cx, |d, cx| {
        assert!(matches!(d.route, Route::Jump { .. }) && d.address.is_empty());
        d.edit(0..0, &server.address, cx);
    });
    for (address, secret) in [
        (&*server.address, &server.password),
        (TARGET, &server.target_password),
    ] {
        wait(cx, |d| matches!(d.state, State::Input)).await;
        dialog.update(cx, |d, _| assert_eq!(d.address, address));
        press(cx, "enter");
        wait(cx, |d| matches!(d.state, State::Confirm(_))).await;
        press(cx, "ctrl-enter");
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
            assert!(tem.host_dialog.is_none());
            assert!(visible(tem).contains("SESSION-1"));
            assert!(matches!(dialog.read(cx).route, Route::Direct));
        })
        .unwrap();
    crate::ports::desktop_test::exercise(handle, cx).await;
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
            assert!(matches!(&view.route,Route::Jump{destination,..} if destination==TARGET));
            assert_eq!(view.address, server.address);
            assert!(view.login.text_for_range(0..1).is_none());
        })
        .unwrap();
    press(cx, "escape");
    handle
        .update(cx, |tem, w, cx| tem.return_local(w, cx))
        .unwrap();
    server
        .stopped
        .recv()
        .await
        .expect("jump worker did not exit");
    dir.close().unwrap();
    println!("Jump and target verified separately, port stopped, reconnect starts at jump");
}
