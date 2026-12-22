#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod explorer;
mod host_dialog;
mod input;
mod pty;
mod remote;
mod screen;
mod ssh;

#[cfg(all(test, windows))]
mod windows_test;

use std::time::Duration;

use alacritty_terminal::{
    grid::Scroll,
    selection::{Selection, SelectionType},
};
use gpui::{
    App, Bounds, Context, CursorStyle, ElementInputHandler, FocusHandle, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, QuitMode, ScrollDelta, ScrollEvent, TitlebarOptions,
    Window, WindowBounds, WindowOptions, canvas, div, prelude::*, px, rgb, size,
};

use input::Composition;
use pty::{Output, Session};
use screen::{BACKGROUND, CELL_H, GridSize, Screen};

const PADDING: f32 = 12.;
const STATUS_HEIGHT: f32 = 25.;
const SHELL: &str = if cfg!(windows) {
    "Windows PowerShell"
} else {
    "Local shell"
};

struct Tem {
    focus: FocusHandle,
    host_dialog: Option<gpui::Entity<host_dialog::HostDialog>>,
    remote: Option<remote::Remote>,
    files_open: bool,
    local_files: explorer::Pane,
    session: Option<Session>,
    status: String,
    screen: Screen,
    grid: GridSize,
    composition: Composition,
    bounds: Bounds<Pixels>,
    scroll_rows: f32,
    sync_timer: Option<gpui::Task<()>>,
}

impl Tem {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let grid = explorer::Layout::new(window.viewport_size(), false).grid;
        let (session, status) = match Session::spawn(grid.cols, grid.rows) {
            Ok((session, events)) => {
                cx.spawn(async move |view, cx| {
                    while let Ok(first) = events.recv().await {
                        let result = view.update(cx, |this, cx| {
                            this.output(first);
                            // Coalesce bursts without starving input, resize or paint.
                            for _ in 0..15 {
                                let Ok(next) = events.try_recv() else { break };
                                this.output(next);
                            }
                            this.arm_sync_timeout(cx);
                            cx.notify();
                        });
                        if result.is_err() {
                            break;
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(8))
                            .await;
                    }
                })
                .detach();
                (Some(session), SHELL.to_owned())
            }
            Err(error) => (None, format!("Cannot start {SHELL} · {error:#}")),
        };
        cx.on_app_quit(|this, _| {
            this.host_dialog.take();
            this.remote.take();
            this.session.take();
            async {}
        })
        .detach();

        Self {
            focus,
            host_dialog: None,
            remote: None,
            files_open: false,
            local_files: Default::default(),
            session,
            status,
            grid,
            screen: Screen::new(grid),
            composition: Composition::default(),
            bounds: Bounds::default(),
            scroll_rows: 0.,
            sync_timer: None,
        }
    }

    // A program may exit without ending a synchronized update. Flush pending
    // text and terminal replies even if no further bytes arrive.
    fn arm_sync_timeout(&mut self, cx: &mut Context<Self>) {
        self.sync_timer = self.screen.sync_deadline().map(|deadline| {
            cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(deadline.saturating_duration_since(std::time::Instant::now()))
                    .await;
                let _ = view.update(cx, |this, cx| {
                    let reply = this.screen.finish_sync();
                    if let Some(session) = &this.session {
                        session.write(&reply);
                    }
                    cx.notify();
                });
            })
        });
    }

    fn output(&mut self, output: Output) {
        match output {
            Output::Data(data) => {
                let reply = self.screen.feed(&data);
                if let Some(session) = &self.session {
                    session.write(&reply);
                }
            }
            Output::Exit(reason) => {
                self.screen.finish_sync();
                self.session.take();
                if self.remote.is_none() {
                    self.composition = Composition::default();
                }
                self.status = format!("{SHELL} exited · {reason}");
            }
        }
    }

    fn active_screen(&self) -> &Screen {
        self.remote.as_ref().map_or(&self.screen, |r| &r.screen)
    }

    fn active_screen_mut(&mut self) -> &mut Screen {
        self.remote
            .as_mut()
            .map_or(&mut self.screen, |r| &mut r.screen)
    }

    fn interactive(&self) -> bool {
        self.remote
            .as_ref()
            .map_or(self.session.is_some(), remote::Remote::active)
    }

    fn send(&mut self, bytes: &[u8]) {
        if self.host_dialog.is_some() || !self.interactive() {
            return;
        }
        let term = &mut self.active_screen_mut().term;
        term.selection = None;
        term.scroll_display(Scroll::Bottom);
        if let Some(remote) = &self.remote {
            remote.write(bytes);
        } else if let Some(session) = &self.session {
            session.write(bytes);
        }
    }

    fn select(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout(window).overlay {
            self.toggle_files(window, cx);
            return;
        }
        window.focus(&self.focus, cx);
        let (cell, side) = self
            .active_screen()
            .hit(event.position - self.bounds.origin);
        self.active_screen_mut().term.selection =
            Some(Selection::new(SelectionType::Simple, cell, side));
        cx.notify();
    }

    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button == Some(MouseButton::Left) {
            let (cell, side) = self
                .active_screen()
                .hit(event.position - self.bounds.origin);
            if let Some(selection) = &mut self.active_screen_mut().term.selection {
                selection.update(cell, side);
                cx.notify();
            }
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_rows += match event.delta {
            ScrollDelta::Lines(delta) => delta.y * 3.,
            ScrollDelta::Pixels(delta) => delta.y / px(CELL_H),
        };
        let rows = self.scroll_rows.trunc() as i32;
        self.scroll_rows -= rows as f32;
        self.active_screen_mut()
            .term
            .scroll_display(Scroll::Delta(rows));
        cx.notify();
    }
}

impl Render for Tem {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = self.layout(window);
        let grid = layout.grid;
        if self.screen.resize(grid) {
            self.grid = grid;
            if let Some(session) = &self.session {
                session.resize(grid.cols, grid.rows);
            }
            window.invalidate_character_coordinates();
        } else if grid != self.grid {
            window.request_animation_frame();
        }
        let grid = if let Some(remote) = self.remote.as_mut() {
            remote.resize(grid);
            grid
        } else {
            self.grid
        };
        let status = self
            .remote
            .as_ref()
            .map_or_else(|| self.status.clone(), remote::Remote::status);
        let focus = self.focus.clone();
        let view = cx.entity();
        let terminal = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
                view.update(cx, |this, cx| {
                    this.bounds = bounds;
                    this.active_screen().paint(
                        bounds,
                        &this.composition,
                        this.interactive() && !layout.overlay,
                        window,
                        cx,
                    );
                });
            },
        );

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(layout.rail, |d| d.child(self.activity_bar(cx)))
                    .when(self.files_open && !layout.overlay, |d| {
                        d.child(self.file_panel(&layout, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .when(layout.tab, |d| d.child(self.terminal_tab(&status)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .p(px(PADDING))
                                    .overflow_hidden()
                                    .cursor(CursorStyle::IBeam)
                                    .on_mouse_down(MouseButton::Left, cx.listener(Self::select))
                                    .on_mouse_move(cx.listener(Self::drag))
                                    .on_scroll(cx.listener(Self::scroll))
                                    .child(terminal.size_full()),
                            )
                            .children(self.transfer_panel(&layout, cx)),
                    )
                    .when(layout.overlay, |d| d.child(self.file_panel(&layout, cx))),
            )
            .child(
                div()
                    .h(px(STATUS_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(PADDING))
                    .bg(rgb(0x1f1f1f))
                    .border_t_1()
                    .border_color(rgb(0x303030))
                    .text_color(rgb(0xcccccc))
                    .text_size(px(12.))
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .when(!layout.rail, |d| {
                                d.child(
                                    div()
                                        .id("narrow-files")
                                        .cursor_pointer()
                                        .flex_none()
                                        .text_color(rgb(0x75beff))
                                        .on_click(
                                            cx.listener(|tem, _, w, cx| tem.toggle_files(w, cx)),
                                        )
                                        .child(if self.files_open { "收起" } else { "文件" }),
                                )
                            })
                            .when(layout.rail, |d| {
                                d.child(
                                    div()
                                        .text_color(rgb(if self.interactive() {
                                            0x75beff
                                        } else {
                                            0xe7b777
                                        }))
                                        .child(">_"),
                                )
                            })
                            .child(div().truncate().child(status)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap_2()
                            .items_center()
                            .when(
                                !self.remote.as_ref().is_some_and(remote::Remote::ended),
                                |bar| {
                                    bar.child(
                                        div()
                                            .id("ssh-host")
                                            .cursor_pointer()
                                            .px_2()
                                            .text_color(rgb(0x75beff))
                                            .hover(|style| style.bg(rgb(0x363636)))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if this.remote.is_some() {
                                                    this.return_local(window, cx)
                                                } else {
                                                    this.open_host_dialog(window, cx)
                                                }
                                            }))
                                            .child(if self.remote.is_some() {
                                                "断开"
                                            } else {
                                                "SSH"
                                            }),
                                    )
                                },
                            )
                            .child(format!("{} × {}", grid.cols, grid.rows))
                            .when(grid.cols >= 42, |bar| bar.child("UTF-8")),
                    ),
            )
            .children(self.disconnect_notice(layout.queue_height, cx))
            .children(self.host_dialog.clone())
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
                |window, cx| cx.new(|cx| Tem::new(window, cx)),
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
