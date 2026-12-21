//! Exercise the live window against an isolated server and trust directory.
use super::*;
use crate::ssh::auth_tests::desktop_server;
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
    let (address, username, password, finished) = desktop_server();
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
    dialog.update(cx, |dialog, cx| {
        assert_eq!(dialog.address, "example.test");
        dialog.edit(0..0, "user@", cx);
        assert!(dialog.invalid);
        assert_eq!(dialog.address, "example.test");
        let end = dialog.address.len();
        dialog.edit(end..end, ":2222", cx);
        assert!(!dialog.invalid);
        dialog.store = Some(HostStore::new(dir.path().to_owned()));
        dialog.edit(0..dialog.address.len(), &address, cx);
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
    replace(cx, username);
    press(cx, "tab");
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
    wait_for(cx, |state| matches!(state, State::Connected)).await;
    press(cx, "escape");
    finished
        .recv()
        .await
        .expect("SSH connection was not released");
    dir.close().unwrap();
    println!("SSH host check, masked input, rejection, retry and disconnect OK");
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
}
