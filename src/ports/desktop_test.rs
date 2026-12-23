use super::*;
use crate::ssh::auth_tests::routing::ECHO;
use gpui::{AnyWindowHandle, AsyncApp, EntityInputHandler, Keystroke, WindowHandle};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::Duration,
};

pub(crate) async fn exercise(handle: WindowHandle<Tem>, cx: &mut AsyncApp) {
    let press = |cx: &mut AsyncApp, key: &'static str| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, window, cx| {
                window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
            })
            .unwrap();
    };
    let executor = cx.background_executor().clone();
    let frame = || executor.timer(Duration::from_millis(80));
    press(cx, "ctrl-shift-p");
    frame().await;
    let panel = handle
        .update(cx, |tem, window, cx| {
            assert!(tem.ports_open);
            let panel = tem.remote.as_ref().unwrap().ports.clone();
            assert!(panel.read(cx).focus.is_focused(window));
            panel
        })
        .unwrap();
    AnyWindowHandle::from(handle)
        .update(cx, |_, w, cx| {
            panel.update(cx, |view, cx| view.replace_text_in_range(None, ECHO, w, cx));
        })
        .unwrap();
    press(cx, "enter");
    for _ in 0..60 {
        frame().await;
        if panel.update(cx, |p, _| p.listening() == 1) {
            break;
        }
    }
    let (id, port) = panel.update(cx, |p, _| {
        assert_eq!(p.listening(), 1);
        let rule = &p.rules[0];
        assert_eq!(rule.destination, ECHO);
        (rule.id, rule.port)
    });
    press(cx, "escape");
    frame().await;
    handle
        .update(cx, |tem, w, _| {
            assert!(!tem.ports_open && tem.focus.is_focused(w))
        })
        .unwrap();
    let socket = executor
        .spawn(async move {
            let limit = Duration::from_secs(4);
            let mut stream =
                TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), limit).unwrap();
            stream.set_read_timeout(Some(limit)).unwrap();
            stream.set_write_timeout(Some(limit)).unwrap();
            stream.write_all(b"hello").unwrap();
            let mut text = [0; 5];
            stream.read_exact(&mut text).unwrap();
            assert_eq!(&text, b"hello");
            stream
        })
        .await;
    press(cx, "ctrl-shift-p");
    frame().await;
    panel.update(cx, |p, cx| p.stop(id, cx));
    for _ in 0..60 {
        frame().await;
        if panel.update(cx, |p, _| p.rules.is_empty()) {
            break;
        }
    }
    assert!(panel.update(cx, |p, _| p.rules.is_empty()));
    drop(socket);
    TcpListener::bind(("127.0.0.1", port)).expect("UI stop must release the local port");
    press(cx, "escape");
    frame().await;
}
