use crate::appearance::px;
use gpui::{CursorStyle, Decorations, Div, MouseButton, ResizeEdge, Window, div, prelude::*};

pub(super) fn with_edges(root: Div, window: &Window) -> Div {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return root;
    };
    if !window.is_resizable() || window.is_maximized() || window.is_fullscreen() {
        return root;
    }

    let edge = px(4.);
    let corner = px(9.);
    let zero = px(0.);
    // Paint corners last so diagonal resizing takes precedence over the side strips.
    root.when(!tiling.top, |root| {
        root.child(handle(ResizeEdge::Top).top(zero).w_full().h(edge))
    })
    .when(!tiling.bottom, |root| {
        root.child(handle(ResizeEdge::Bottom).bottom(zero).w_full().h(edge))
    })
    .when(!tiling.left, |root| {
        root.child(handle(ResizeEdge::Left).left(zero).h_full().w(edge))
    })
    .when(!tiling.right, |root| {
        root.child(handle(ResizeEdge::Right).right(zero).h_full().w(edge))
    })
    .when(!tiling.top && !tiling.left, |root| {
        root.child(
            handle(ResizeEdge::TopLeft)
                .top(zero)
                .left(zero)
                .size(corner),
        )
    })
    .when(!tiling.top && !tiling.right, |root| {
        root.child(
            handle(ResizeEdge::TopRight)
                .top(zero)
                .right(zero)
                .size(corner),
        )
    })
    .when(!tiling.bottom && !tiling.left, |root| {
        root.child(
            handle(ResizeEdge::BottomLeft)
                .bottom(zero)
                .left(zero)
                .size(corner),
        )
    })
    .when(!tiling.bottom && !tiling.right, |root| {
        root.child(
            handle(ResizeEdge::BottomRight)
                .bottom(zero)
                .right(zero)
                .size(corner),
        )
    })
}

fn handle(edge: ResizeEdge) -> Div {
    let cursor = match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    };
    div().absolute().occlude().cursor(cursor).on_mouse_down(
        MouseButton::Left,
        move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(edge);
        },
    )
}
