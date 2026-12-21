#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use gpui::{
    App, Bounds, Context, FontWeight, QuitMode, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, rgb, size,
};

struct Tem;

impl Render for Tem {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .bg(rgb(0x10161e))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .text_size(px(42.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xf1f5f9))
                    .child(div().text_color(rgb(0x60dfbb)).child(">_"))
                    .child("TEM"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0xa2b1c4))
                    .child(concat!("Desktop preview  /  v", env!("CARGO_PKG_VERSION"))),
            )
    }
}

fn main() {
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(960.0), px(600.0)), cx);
            let window = cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("TEM".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| Tem),
            );
            cx.spawn(async move |cx| {
                if let Err(error) = window.await {
                    eprintln!("Failed to open TEM: {error:#}");
                    std::process::exit(1);
                }
                cx.update(|cx| cx.activate(true));
            })
            .detach();
        });
}
