//! Exercise the live window with a synthetic prompt. Transport tests use a
//! separate loopback server so this test never writes to the user's store.
use super::*;
use gpui::{AnyWindowHandle, AsyncApp, Keystroke, WindowHandle};
use std::time::Duration;
use tokio::sync::oneshot;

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
    let (decision, mut answer) = oneshot::channel();
    dialog.update(cx, |dialog, cx| {
        assert_eq!(dialog.address, "example.test");
        dialog.edit(0..0, "user@", cx);
        assert!(dialog.invalid);
        assert_eq!(dialog.address, "example.test");
        let end = dialog.address.len();
        dialog.edit(end..end, ":2222", cx);
        assert!(!dialog.invalid);
        dialog.state = State::Confirm(Prompt {
            algorithm: "ssh-ed25519".into(),
            fingerprint: format!("SHA256:{}", "A".repeat(43)),
            decision,
        });
        cx.notify();
    });
    frame().await;
    press(cx, "enter");
    assert_eq!(answer.try_recv(), Err(oneshot::error::TryRecvError::Empty));
    press(cx, "ctrl-enter");
    assert_eq!(answer.try_recv(), Ok(true));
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
