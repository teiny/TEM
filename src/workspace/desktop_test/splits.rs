//! Drive the same window event handlers used by an interactive workspace.
use super::*;
use crate::{GridSize, PADDING};
use gpui::{
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, point,
};

type Rect = Bounds<Pixels>;

async fn attach(handle: Handle, cx: &mut AsyncApp, index: usize) -> async_channel::Receiver<()> {
    let number = 11 + index as u8;
    let host = tabs::connect(number, None).await;
    handle
        .update(cx, |ws, window, cx| {
            assert_eq!((ws.active, ws.tabs.len()), (0, 1));
            let tab = &ws.tabs[0];
            assert_eq!((tab.focused, tab.panes.len()), (index, index + 1));
            tab.current().update(cx, |tem, cx| {
                assert!(tem.focus.is_focused(window));
                // The fixture opens an 80x25 PTY. The next render must resize it.
                let initial = GridSize { cols: 80, rows: 25 };
                let connection = crate::remote::ShellConnection::new(
                    host.target,
                    initial,
                    host.shell,
                    host.events,
                );
                tem.attach_shell(connection, false, cx);
            });
        })
        .unwrap();
    let banner = format!("SESSION-{number}");
    wait(handle, cx, |tem| visible(tem).contains(&banner), &banner).await;
    host.stopped
}

// Both paint and the SSH WINDOW_CHANGE acknowledgement are asynchronous.
// Check the latest echo for every pane, including those without focus.
async fn layout(
    handle: Handle,
    cx: &mut AsyncApp,
    count: usize,
    ready: impl Fn(&[Rect]) -> bool,
) -> Vec<Rect> {
    let mut bounds = Vec::new();
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        let synced = handle
            .update(cx, |ws, _, cx| {
                assert_eq!((ws.active, ws.tabs.len()), (0, 1));
                let panes = &ws.tabs[0].panes;
                assert_eq!(panes.len(), count);
                bounds.clear();
                let mut synced = true;
                for pane in panes {
                    let tem = pane.read(cx);
                    bounds.push(tem.bounds);
                    let size = tem.bounds.size;
                    let grid = GridSize::fit(size.width, size.height);
                    let expected = format!("{}x{}", grid.cols, grid.rows);
                    synced &= tem.interactive()
                        && visible(tem)
                            .rsplit_once("SIZE-")
                            .is_some_and(|(_, last)| last.starts_with(&expected));
                }
                synced
            })
            .unwrap();
        if synced && ready(&bounds) {
            return bounds;
        }
    }
    panic!("pane geometry or SSH dimensions did not settle: {bounds:?}");
}

pub(super) fn pointer(handle: Handle, cx: &mut AsyncApp, start: Point<Pixels>, end: Point<Pixels>) {
    let dispatch = |cx: &mut AsyncApp, event| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                window.dispatch_event(event, cx);
            })
            .unwrap();
    };
    dispatch(
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            position: start,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
    );
    if start != end {
        dispatch(
            cx,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: end,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }),
        );
    }
    dispatch(
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            position: end,
            button: MouseButton::Left,
            click_count: 1,
            modifiers: Default::default(),
        }),
    );
}

async fn echo(handle: Handle, cx: &mut AsyncApp, index: usize, text: &str) {
    handle
        .update(cx, |ws, _, _| assert_eq!(ws.tabs[0].focused, index))
        .unwrap();
    // Go through GPUI's registered input handler, not directly to the
    // terminal entity we expect to receive the text.
    AnyWindowHandle::from(handle)
        .update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let mut key = Keystroke::parse("a").unwrap();
            key.key_char = Some(text.to_owned());
            assert!(window.dispatch_keystroke(key, cx));
        })
        .unwrap();
    wait(handle, cx, |tem| visible(tem).contains(text), text).await;
}

pub(super) async fn exercise(cx: &mut AsyncApp) {
    let bounds = cx.update(|cx| Bounds::centered(None, size(px(960.), px(600.)), cx));
    let handle = cx
        .open_window(frame::options("TEM · splits", bounds), |w, cx| {
            cx.new(|cx| Workspace::new(w, cx))
        })
        .await
        .unwrap();
    let left = attach(handle, cx, 0).await;
    // Split controls stay anchored to the right edge, independent of tab count.
    let right = point(
        px(960. - 45.),
        px(frame::TITLE_HEIGHT + crate::explorer::TAB / 2.),
    );
    pointer(handle, cx, right, right);
    let top = attach(handle, cx, 1).await;
    let pair = layout(handle, cx, 2, |b| b[0].right() < b[1].left()).await;
    assert_eq!(pair[0].top(), pair[1].top());
    press(handle, cx, "ctrl-shift-s").await;
    let bottom = attach(handle, cx, 2).await;
    let before = layout(handle, cx, 3, |b| b[1].bottom() < b[2].top()).await;
    assert_eq!(before[1].left(), before[2].left());
    assert!(before[0].right() < before[2].left());

    // Start at the center of the 5 px divider, just beyond the canvas padding.
    let offset = px(PADDING + 2.5);
    let x = before[0].right() + offset;
    let y = before[0].center().y;
    pointer(handle, cx, point(x, y), point(x - px(64.), y));
    let wider = layout(handle, cx, 3, |b| {
        b[0].size.width < before[0].size.width && b[1].size.width > before[1].size.width
    })
    .await;
    let x = wider[1].center().x;
    let y = wider[1].bottom() + offset;
    pointer(handle, cx, point(x, y), point(x, y + px(36.)));
    let taller = layout(handle, cx, 3, |b| {
        b[1].size.height > wider[1].size.height && b[2].size.height < wider[2].size.height
    })
    .await;
    handle
        .update(cx, |_, w, _| w.resize(size(px(820.), px(540.))))
        .unwrap();
    let resized = layout(handle, cx, 3, |b| {
        b[0].size.width < taller[0].size.width && b[0].size.height < taller[0].size.height
    })
    .await;
    assert!(resized[0].size.width < resized[1].size.width);
    assert!(resized[1].size.height > resized[2].size.height);

    let markers = ["left-only", "top-only", "下方独立"];
    let click = resized[1].center();
    pointer(handle, cx, click, click);
    handle
        .update(cx, |ws, window, cx| {
            ws.tabs[0].panes[2].update(cx, |pane, cx| {
                assert!(!pane.focus.is_focused(window));
                pane.replace_and_mark_text_in_range(None, "stale-ime", None, window, cx);
                assert!(pane.composition.text.is_empty());
                pane.replace_text_in_range(None, "wrong-pane", window, cx);
            });
        })
        .unwrap();
    echo(handle, cx, 1, markers[1]).await;
    press(handle, cx, "ctrl-alt-right").await;
    echo(handle, cx, 2, markers[2]).await;
    press(handle, cx, "ctrl-alt-right").await;
    echo(handle, cx, 0, markers[0]).await;
    press(handle, cx, "ctrl-alt-left").await;
    handle
        .update(cx, |ws, window, cx| {
            let tab = &ws.tabs[0];
            assert_eq!(tab.focused, 2);
            for (index, pane) in tab.panes.iter().enumerate() {
                let tem = pane.read(cx);
                assert_eq!(tem.focus.is_focused(window), index == 2);
                let text = visible(tem);
                assert!(!text.contains("wrong-pane"));
                for (target, marker) in markers.iter().enumerate() {
                    assert_eq!(text.contains(*marker), target == index, "pane {index}");
                }
            }
        })
        .unwrap();

    // Returning to the split group restores its pane and find focus.
    press(handle, cx, "ctrl-shift-f").await;
    press(handle, cx, "ctrl-shift-t").await;
    press(handle, cx, "ctrl-tab").await;
    handle
        .update(cx, |ws, window, cx| {
            assert_eq!((ws.active, ws.tabs[0].focused), (0, 2));
            let view = ws.tabs[0].current().read(cx);
            assert!(
                view.find
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .focus
                    .is_focused(window)
            );
        })
        .unwrap();
    press(handle, cx, "escape").await;
    press(handle, cx, "ctrl-tab").await;
    press(handle, cx, "ctrl-shift-w").await;
    press(handle, cx, "ctrl-shift-w").await;
    bottom.recv().await.expect("bottom SSH connection leaked");
    let pair = layout(handle, cx, 2, |b| b[1].size.height > resized[1].size.height).await;
    echo(handle, cx, 1, "top-survived").await;
    press(handle, cx, "ctrl-alt-left").await;
    // Close an unfocused neighbor through its own X. The remaining pane
    // must keep input focus and expand to the old tab width.
    let close = point(pair[1].right() - px(2.), pair[1].top() - px(PADDING + 12.));
    pointer(handle, cx, close, close);
    layout(handle, cx, 1, |b| b[0].size.width > pair[0].size.width).await;
    top.recv().await.expect("top SSH connection leaked");
    echo(handle, cx, 0, "left-survived").await;
    press(handle, cx, "ctrl-shift-w").await;
    left.recv().await.expect("last SSH connection leaked");
    handle.update(cx, |_, w, _| w.remove_window()).unwrap();
    println!("Nested SSH splits, drag, resize, mouse and keyboard focus, independent close OK");
}
