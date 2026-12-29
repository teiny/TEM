//! Client-drawn window chrome. Keep the terminal canvas and its input bounds inside the frame.
use crate::appearance::{px, rgb};
use crate::{
    Page, Tem,
    explorer::{Hint, Icon, Layout, icon},
    i18n::tr,
    screen::GridSize,
};
use gpui::{
    Bounds, Context, Div, MouseButton, Pixels, TitlebarOptions, Window, WindowBounds,
    WindowControlArea, WindowDecorations, WindowOptions, div, point, prelude::*,
};

mod resize;

pub(crate) const CHROME: u32 = 0x181818;
pub(crate) const BORDER: u32 = 0x2b2b2b;
pub(crate) const ACCENT: u32 = 0x0078d4;
pub(crate) const MUTED: u32 = 0x9d9d9d;
pub(crate) const FOREGROUND: u32 = 0xcccccc;
pub(crate) const TITLE_HEIGHT: f32 = 35.;
pub(crate) const STATUS_HEIGHT: f32 = 22.;
const ICON_SIZE: f32 = 21.;

pub(crate) fn app_icon(cx: &gpui::App) -> std::sync::Arc<gpui::RenderImage> {
    // Render once in color. GPUI's svg element paints a monochrome mask.
    cx.svg_renderer()
        .render_single_frame(
            include_bytes!("../assets/brand/tem-compact.svg"),
            ICON_SIZE / 16.,
        )
        .expect("valid bundled TEM icon")
}

pub(crate) fn options(title: &'static str, bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(12.), px(10.))),
        }),
        app_owns_titlebar_drag: cfg!(target_os = "macos"),
        window_decorations: Some(WindowDecorations::Client),
        #[cfg(target_os = "linux")]
        icon: Some(
            image::load_from_memory(include_bytes!(concat!(env!("OUT_DIR"), "/tem.png")))
                .expect("valid TEM X11 icon")
                .into_rgba8()
                .into(),
        ),
        ..Default::default()
    }
}

pub(crate) fn height(window: &Window) -> Pixels {
    if window.is_fullscreen()
        || (cfg!(target_os = "linux")
            && matches!(window.window_decorations(), gpui::Decorations::Server))
    {
        px(0.)
    } else {
        px(TITLE_HEIGHT)
    }
}

// Mark only blank regions as draggable. An enclosing Drag hitbox also matches
// its children on Windows, swallowing clicks on the connection and layout buttons.
fn drag_region() -> Div {
    div()
        .h_full()
        .window_control_area(WindowControlArea::Drag)
        .when(!cfg!(windows), |d| {
            d.on_mouse_down(MouseButton::Left, |event, w, _| {
                if event.click_count == 2 {
                    if cfg!(target_os = "macos") {
                        w.titlebar_double_click();
                    } else if w.window_controls().maximize {
                        w.zoom_window();
                    }
                } else {
                    w.start_window_move();
                }
            })
            .on_mouse_down(MouseButton::Right, |event, w, _| {
                if cfg!(target_os = "linux") && w.window_controls().window_menu {
                    w.show_window_menu(event.position);
                }
            })
        })
}

fn controls(
    window: &Window,
    workspace: Option<gpui::WeakEntity<crate::workspace::Workspace>>,
) -> Div {
    use WindowControlArea::{Close, Max, Min};
    let supported = window.window_controls();
    let maximize = if window.is_maximized() {
        Icon::Restore
    } else {
        Icon::Maximize
    };
    let buttons = [
        (Min, Icon::Minimize, supported.minimize),
        (Max, maximize, supported.maximize),
        (Close, Icon::Close, true),
    ];
    div()
        .h_full()
        .flex()
        .flex_none()
        .children(buttons.into_iter().filter(|b| b.2).map(|(area, glyph, _)| {
            let owner = workspace.clone();
            div()
                .id(("caption", area as usize))
                .h_full()
                .w(px(46.))
                .flex()
                .items_center()
                .justify_center()
                .hover(move |d| d.bg(rgb(if area == Close { 0xc42b1c } else { 0x373737 })))
                // Windows handles the non-client click itself, including Snap Layouts.
                .window_control_area(area)
                .when(cfg!(target_os = "linux"), |d| {
                    d.on_click(move |_, w, cx| match area {
                        Min => w.minimize_window(),
                        Max => w.zoom_window(),
                        Close => match &owner {
                            Some(ws) => {
                                let _ = ws.update(cx, |ws, cx| ws.request_exit(w, cx));
                            }
                            None => w.remove_window(),
                        },
                        _ => unreachable!(),
                    })
                })
                .child(icon(glyph, 16., FOREGROUND))
        }))
}

impl Tem {
    fn connection_title(&self, width: Pixels, cx: &Context<Self>) -> impl IntoElement {
        let can_connect = self.remote.as_ref().is_none_or(|r| r.ended());
        let title = match &self.remote {
            None => tr("连接到 SSH 主机", "Connect to SSH Host").to_owned(),
            Some(remote) if remote.ended() => tr("重新连接 SSH", "Reconnect SSH").to_owned(),
            Some(remote) => remote.title(),
        };
        let enabled = can_connect && !self.dialog_open();
        let field = if enabled { div() } else { drag_region() };
        field
            .id("connection-title")
            .w((width * 0.4).min(px(520.)))
            .h(px(23.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .px_2()
            .gap_2()
            .rounded(px(5.))
            .bg(rgb(0x252525))
            .border_1()
            .border_color(rgb(0x414141))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(0x303030)).border_color(rgb(0x606060)))
                    .on_click(cx.listener(|tem, _, w, cx| tem.open_host_dialog(w, cx)))
            })
            .child(icon(Icon::Host, 16., FOREGROUND))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(title),
            )
            .when(can_connect && width >= px(760.), |d| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(MUTED))
                        .child("Ctrl+Shift+H"),
                )
            })
    }

    fn titlebar(&self, window: &Window, cx: &Context<Self>) -> Div {
        let width = window.viewport_size().width;
        let mac = cfg!(target_os = "macos");
        div()
            .h(px(TITLE_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .bg(rgb(CHROME))
            .border_b_1()
            .border_color(rgb(BORDER))
            .text_color(rgb(FOREGROUND))
            .text_size(px(12.))
            .child(
                drag_region()
                    .flex_1()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .ml(px(if mac { 82. } else { 14. }))
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                gpui::img(self.app_icon.clone())
                                    .size(px(ICON_SIZE))
                                    .flex_none(),
                            )
                            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("TEM")),
                    ),
            )
            .when(
                width >= px(640.) && !matches!(self.page, Page::Settings(_)),
                |d| d.child(self.connection_title(width, cx)),
            )
            .child(
                div()
                    .min_w(px(if mac { 0. } else { 138. }))
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(drag_region().flex_1())
                    .when(width >= px(460.), |d| {
                        d.child(
                            div()
                                .id("toggle-sidebar")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(25.))
                                .mr_2()
                                .rounded_sm()
                                .when(!self.dialog_open(), |d| {
                                    let hint = if self.bookmarks.is_some() {
                                        tr("收起书签  Ctrl+Shift+B", "Hide Bookmarks  Ctrl+Shift+B")
                                    } else {
                                        tr("切换侧栏  Ctrl+Shift+E", "Toggle Sidebar  Ctrl+Shift+E")
                                    };
                                    d.cursor_pointer()
                                        .hover(|s| s.bg(rgb(0x353535)))
                                        .tooltip(move |_, cx| cx.new(|_| Hint(hint.into())).into())
                                        .on_click(
                                            cx.listener(|tem, _, w, cx| tem.toggle_sidebar(w, cx)),
                                        )
                                })
                                .child(icon(
                                    Icon::Sidebar,
                                    19.,
                                    if self.sidebar_open() { 0xf0f0f0 } else { MUTED },
                                )),
                        )
                    })
                    .when(!mac, |d| d.child(controls(window, self.workspace.clone()))),
            )
    }

    pub(crate) fn frame(&self, body: Div, window: &Window, cx: &Context<Self>) -> Div {
        let root = div()
            .opacity(crate::preferences::appearance().opacity as f32 / 100.)
            .relative()
            .size_full()
            .when(cfg!(windows), |d| d.font_family("Segoe UI"))
            .flex()
            .flex_col()
            .when(height(window) > px(0.), |d| {
                d.child(self.titlebar(window, cx))
            })
            .child(body);
        root.when(cfg!(target_os = "linux"), |d| resize::with_edges(d, window))
    }

    pub(crate) fn status_bar(&self, layout: &Layout, grid: GridSize, cx: &Context<Self>) -> Div {
        let settings = matches!(self.page, Page::Settings(_));
        let terminal = matches!(self.page, Page::Terminal) || self.remote.is_some();
        let can_connect = self.remote.as_ref().is_none_or(|r| r.ended());
        let status = match &self.remote {
            Some(remote) => remote.status(),
            None if settings => tr("设置", "Settings").to_owned(),
            None if !terminal => tr("欢迎", "Welcome").to_owned(),
            None if layout.tab && self.session.is_some() => {
                tr("本地终端", "Local terminal").to_owned()
            }
            None => self.status.clone(),
        };
        div()
            .h(px(STATUS_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .pr_3()
            .gap_3()
            .when(settings && layout.rail, |bar| bar.pl_3())
            .when(!layout.rail, |bar| bar.pr_1().gap_1())
            .bg(rgb(CHROME))
            .border_t_1()
            .border_color(rgb(BORDER))
            .text_color(rgb(FOREGROUND))
            .text_size(px(12.))
            .when(!settings, |d| {
                d.child(
                    div()
                        .id("remote-status")
                        .h_full()
                        .px_2()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1()
                        .bg(rgb(ACCENT))
                        .text_color(rgb(0xffffff))
                        .when(can_connect, |d| {
                            d.cursor_pointer()
                                .hover(|s| s.bg(rgb(0x026ec1)))
                                .tooltip(|_, cx| {
                                    cx.new(|_| {
                                        Hint(
                                            tr(
                                                "连接 SSH 主机  Ctrl+Shift+H",
                                                "Connect to SSH Host  Ctrl+Shift+H",
                                            )
                                            .into(),
                                        )
                                    })
                                    .into()
                                })
                                .on_click(cx.listener(|tem, _, w, cx| tem.open_host_dialog(w, cx)))
                        })
                        .child(icon(Icon::Remote, 16., 0xffffff))
                        .child("SSH"),
                )
            })
            .when(!layout.rail, |d| {
                let shortcut = |id: &'static str, kind, active, hint: &'static str| {
                    div()
                        .id(id)
                        .size(px(STATUS_HEIGHT))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0x383838)))
                        .tooltip(move |_, cx| cx.new(|_| Hint(hint.into())).into())
                        .child(icon(kind, 16., if active { 0x75beff } else { FOREGROUND }))
                };
                d.child(
                    shortcut(
                        "narrow-files",
                        Icon::Files,
                        self.files_open,
                        tr("资源管理器  Ctrl+Shift+E", "Explorer  Ctrl+Shift+E"),
                    )
                    .on_click(cx.listener(|tem, _, w, cx| tem.toggle_files(w, cx))),
                )
                .child(
                    shortcut(
                        "narrow-bookmarks",
                        Icon::Bookmark,
                        self.bookmarks.is_some(),
                        tr("主机书签  Ctrl+Shift+B", "Host Bookmarks  Ctrl+Shift+B"),
                    )
                    .on_click(cx.listener(|tem, _, w, cx| tem.open_bookmarks(w, cx))),
                )
                .when(self.workspace.is_some(), |d| {
                    d.child(
                        shortcut(
                            "narrow-settings",
                            Icon::Settings,
                            settings,
                            tr("设置  Ctrl+,", "Settings  Ctrl+,"),
                        )
                        .on_click(cx.listener(|tem, _, w, cx| tem.open_settings(w, cx))),
                    )
                })
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(terminal && !self.interactive(), |d| {
                        d.text_color(rgb(0xe7b777))
                    })
                    .child(status),
            )
            .when_some(self.remote.as_ref().filter(|r| r.active()), |d, remote| {
                let count = remote.ports.read(cx).listening();
                let label = tr("端口", "Ports");
                d.child(
                    div()
                        .id("ports")
                        .h_full()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .px_1()
                        .hover(|s| s.bg(rgb(0x363636)))
                        .when(count > 0, |s| s.text_color(rgb(0x73c991)))
                        .tooltip(|_, cx| {
                            cx.new(|_| {
                                Hint(
                                    tr("端口转发  Ctrl+Shift+P", "Port forwarding  Ctrl+Shift+P")
                                        .into(),
                                )
                            })
                            .into()
                        })
                        .on_click(cx.listener(|tem, _, w, cx| tem.open_ports(w, cx)))
                        .child(if count == 0 {
                            label.to_owned()
                        } else {
                            format!("{label} {count}")
                        }),
                )
            })
            .when(!can_connect, |d| {
                d.child(
                    div()
                        .id("disconnect")
                        .flex_none()
                        .cursor_pointer()
                        .px_2()
                        .hover(|s| s.bg(rgb(0x363636)))
                        .on_click(cx.listener(|tem, _, w, cx| tem.return_local(w, cx)))
                        .child(tr("断开", "Disconnect")),
                )
            })
            .when(terminal, |d| {
                d.child(
                    div()
                        .flex_none()
                        .child(format!("{} × {}", grid.cols, grid.rows)),
                )
            })
            .when(terminal && grid.cols >= 42, |bar| bar.child("UTF-8"))
            .child(
                div()
                    .id("language")
                    .flex_none()
                    .cursor_pointer()
                    .px_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .hover(|s| s.bg(rgb(0x383838)))
                    .tooltip(|_, cx| cx.new(|_| Hint(crate::i18n::hint().into())).into())
                    .on_click(cx.listener(|_, _, window, cx| {
                        crate::i18n::toggle();
                        window.refresh();
                        cx.notify();
                    }))
                    .child(tr("EN", "中文")),
            )
    }
}
