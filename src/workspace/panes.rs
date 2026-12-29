//! Only the focused pane owns window chrome and the text input handler.
//! The other sessions still paint and resize inside their own clipped bounds.
use super::*;
use crate::{PADDING, explorer::Layout, screen::GridSize};
use gpui::{
    App, Bounds, CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Size,
    WeakEntity, canvas,
};

const HEADER: Pixels = px(26.);

fn grid_for(size: Size<Pixels>) -> GridSize {
    let pad = px(2. * PADDING);
    GridSize::fit(size.width - pad, size.height - HEADER - pad)
}

fn positioned(bounds: Bounds<Pixels>) -> Div {
    div()
        .absolute()
        .left(bounds.origin.x)
        .top(bounds.origin.y)
        .w(bounds.size.width)
        .h(bounds.size.height)
        .overflow_hidden()
}

impl Tem {
    pub(crate) fn pane_grid(&self, window: &Window, cx: &App) -> GridSize {
        let layout = self.layout(window);
        if let Some(owner) = self.workspace.as_ref().and_then(|w| w.upgrade()) {
            let ws = owner.read(cx);
            let tab = &ws.tabs[ws.active];
            if tab.panes.len() > 1 {
                return grid_for(tab.tree.layout(layout.area).panes[tab.focused].size);
            }
        }
        layout.grid
    }

    pub(crate) fn terminal_area(
        &mut self,
        layout: &Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Div, GridSize) {
        let split = self
            .workspace
            .as_ref()
            .and_then(|w| w.upgrade())
            .and_then(|owner| {
                let ws = owner.read(cx);
                let tab = &ws.tabs[ws.active];
                (tab.panes.len() > 1).then(|| {
                    (
                        owner.downgrade(),
                        tab.panes.clone(),
                        tab.focused,
                        tab.tree.layout(layout.area),
                    )
                })
            });
        let Some((owner, panes, focused, geometry)) = split else {
            return self.terminal_surface(layout.grid, true, layout.overlay, window, cx);
        };
        let mut area = div().relative().flex_1().min_h_0().overflow_hidden();
        let mut current_grid = layout.grid;
        for (index, (pane, bounds)) in panes.iter().zip(geometry.panes).enumerate() {
            let active = index == focused;
            let grid = grid_for(bounds.size);
            let (name, glyph, ended) =
                if active { &*self } else { pane.read(cx) }.pane_label(index);
            let header = pane_header(index, active, glyph, name, ended, &owner);
            let surface = if active {
                let (surface, actual) =
                    self.terminal_surface(grid, true, layout.overlay, window, cx);
                current_grid = actual;
                surface
            } else {
                let click = owner.clone();
                let (surface, _) = pane.update(cx, |other, cx| {
                    other.terminal_surface(grid, false, false, window, cx)
                });
                surface.on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    focus_pane(&click, index, w, cx)
                })
            };
            area = area.child(
                positioned(bounds)
                    .id(("terminal-pane", index))
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(surface),
            );
        }
        for divider in geometry.dividers {
            let owner = owner.clone();
            let cursor = match divider.axis {
                Axis::Right => CursorStyle::ResizeLeftRight,
                Axis::Down => CursorStyle::ResizeUpDown,
            };
            area = area.child(
                positioned(divider.bounds)
                    .occlude()
                    .cursor(cursor)
                    .bg(rgb(BORDER))
                    .hover(|s| s.bg(rgb(ACCENT)))
                    .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
                        let _ = owner.update(cx, |ws, cx| {
                            ws.drag = Some((divider, event.position));
                            cx.stop_propagation();
                        });
                    }),
            );
        }
        (area, current_grid)
    }

    fn pane_label(&self, index: usize) -> (String, Icon, bool) {
        match &self.remote {
            Some(remote) => (
                format!("{}@{}", remote.target.username, remote.target.address),
                Icon::Host,
                remote.ended(),
            ),
            None => (
                format!("{} {}", self.shell_name, index + 1),
                Icon::Terminal,
                self.session.is_none(),
            ),
        }
    }
}

fn focus_pane(owner: &WeakEntity<Workspace>, index: usize, window: &mut Window, cx: &mut App) {
    let _ = owner.update(cx, |ws, cx| ws.act(Action::Focus(index), window, cx));
    cx.stop_propagation();
}

fn pane_header(
    index: usize,
    active: bool,
    glyph: Icon,
    name: String,
    ended: bool,
    owner: &WeakEntity<Workspace>,
) -> Div {
    let owner = owner.clone();
    let focus = owner.clone();
    let color = if ended {
        0xe7b777
    } else if active {
        FOREGROUND
    } else {
        MUTED
    };
    let title = if ended {
        format!("{} · {name}", tr("已结束", "Ended"))
    } else {
        name
    };
    let hint = title.clone();
    div()
        .h(HEADER)
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .pl_2()
        .pr_1()
        .border_t_2()
        .border_color(rgb(if active { ACCENT } else { BORDER }))
        .bg(rgb(if active { 0x252526 } else { CHROME }))
        .text_size(px(12.))
        .text_color(rgb(color))
        .overflow_hidden()
        .when(!active, |d| {
            d.cursor_pointer().hover(|s| s.bg(rgb(0x292929)))
        })
        .child(icon(glyph, 14., if active { 0x75beff } else { color }))
        .child(
            div()
                .id("pane-name")
                .flex_1()
                .min_w_0()
                .truncate()
                .text_ellipsis_middle()
                .when(!active, |d| {
                    d.on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        focus_pane(&focus, index, w, cx)
                    })
                })
                .tooltip(move |_, cx| cx.new(|_| Hint(hint.clone())).into())
                .child(title),
        )
        .child(
            div()
                .id("close-pane")
                .flex_none()
                .cursor_pointer()
                .rounded_sm()
                .p_1()
                .hover(|s| s.bg(rgb(0x444444)))
                .tooltip(move |_, cx| {
                    let hint = if active {
                        tr("关闭窗格  Ctrl+Shift+W", "Close Pane  Ctrl+Shift+W")
                    } else {
                        tr("关闭窗格", "Close Pane")
                    };
                    cx.new(|_| Hint(hint.into())).into()
                })
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |ws, cx| ws.act(Action::ClosePane(index), window, cx));
                    cx.stop_propagation();
                })
                .child(icon(Icon::Close, 12., color)),
        )
}

impl Workspace {
    fn resize_panes(&mut self, point: Point<Pixels>, finished: bool, cx: &mut Context<Self>) {
        let Some((divider, start)) = self.drag else {
            return;
        };
        let delta = match divider.axis {
            Axis::Right => point.x - start.x,
            Axis::Down => point.y - start.y,
        };
        self.tabs[self.active].tree.drag(divider, delta);
        if finished {
            self.drag = None;
        }
        cx.stop_propagation();
        cx.notify();
    }

    // Keep tracking after the pointer leaves the thin divider, including over another
    // pane or the sidebar. A divider drag must never extend a terminal selection.
    pub(super) fn drag_listener(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let moving = owner.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture()
                        && moving
                            .upgrade()
                            .is_some_and(|ws| ws.read(cx).drag.is_some())
                    {
                        let _ = moving.update(cx, |ws, cx| {
                            if event.pressed_button == Some(MouseButton::Left) {
                                ws.resize_panes(event.position, false, cx);
                            } else {
                                ws.drag = None;
                            }
                        });
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        let _ =
                            owner.update(cx, |ws, cx| ws.resize_panes(event.position, true, cx));
                    }
                });
            },
        )
        .absolute()
    }
}
