#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod appearance;
mod bookmarks;
mod explorer;
mod find;
mod frame;
mod host_dialog;
mod i18n;
mod input;
mod ports;
mod preferences;
mod profile;
mod pty;
mod remote;
mod screen;
mod settings;
mod ssh;
mod workspace;

#[cfg(all(test, windows))]
mod windows_test;

use std::{sync::Arc, time::Duration};

use alacritty_terminal::{
    grid::Scroll,
    selection::{Selection, SelectionType},
};
use gpui::{
    App, Bounds, Context, CursorStyle, ElementInputHandler, FocusHandle, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, QuitMode, ScrollDelta, ScrollEvent, Window, canvas,
    div, prelude::*, px, size,
};

use input::Composition;
use pty::{Output, Session};
use screen::{BACKGROUND, GridSize, Screen};

const PADDING: f32 = 12.;

enum Page {
    Terminal,
    Welcome,
    Settings(gpui::Entity<settings::SettingsPage>),
}

struct Tem {
    page: Page,
    shell_name: String,
    resume: Option<[u8; 32]>,
    workspace: Option<gpui::WeakEntity<workspace::Workspace>>,
    find: Option<gpui::Entity<find::Find>>,
    address_bar: gpui::Entity<frame::AddressBar>,
    focus: FocusHandle,
    app_icon: Arc<gpui::RenderImage>,
    host_dialog: Option<gpui::Entity<host_dialog::HostDialog>>,
    bookmarks: Option<gpui::Entity<bookmarks::BookmarkDialog>>,
    #[cfg(all(test, windows))]
    bookmark_test_root: Option<std::path::PathBuf>,
    bookmark_modal: bool,
    ports_open: bool,
    remote: Option<remote::Remote>,
    files_open: bool,
    local_files: explorer::Pane,
    session: Option<Session>,
    status: String,
    screen: Screen,
    grid: GridSize,
    composition: Composition,
    pointer: input::Pointer,
    paste_pending: bool,
    bounds: Bounds<Pixels>,
    scroll_rows: f32,
    sync_timer: Option<gpui::Task<()>>,
}

impl Tem {
    fn new(page: Page, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let grid = explorer::Layout::new(window.viewport_size(), false, frame::height(window)).grid;
        let shell_name = pty::shell_name();
        let (session, status) = if matches!(page, Page::Terminal) {
            Self::start_shell(&shell_name, grid, cx)
        } else {
            (None, String::new())
        };
        cx.on_app_quit(|this, _| {
            this.host_dialog.take();
            this.bookmarks.take();
            this.remote.take();
            this.session.take();
            async {}
        })
        .detach();

        Self {
            page,
            shell_name,
            resume: None,
            workspace: None,
            find: None,
            focus,
            address_bar: frame::AddressBar::new(cx),
            app_icon: frame::app_icon(cx),
            host_dialog: None,
            bookmarks: None,
            #[cfg(all(test, windows))]
            bookmark_test_root: preferences::root().ok(),
            bookmark_modal: false,
            ports_open: false,
            remote: None,
            files_open: false,
            local_files: Default::default(),
            session,
            status,
            grid,
            screen: Screen::new(grid),
            composition: Composition::default(),
            pointer: Default::default(),
            paste_pending: false,
            bounds: Bounds::default(),
            scroll_rows: 0.,
            sync_timer: None,
        }
    }

    fn start_shell(
        shell_name: &str,
        grid: GridSize,
        cx: &mut Context<Self>,
    ) -> (Option<Session>, String) {
        match Session::spawn(grid.cols, grid.rows) {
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
                (Some(session), shell_name.to_owned())
            }
            Err(error) => (
                None,
                i18n::tr(
                    format!("无法启动 {shell_name} · {error:#}"),
                    format!("Cannot start {shell_name} · {error:#}"),
                ),
            ),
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
                self.status = i18n::tr(
                    format!("{} 已退出 · {reason}", self.shell_name),
                    format!("{} exited · {reason}", self.shell_name),
                );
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

    fn dialog_open(&self) -> bool {
        self.host_dialog.is_some() || self.bookmark_modal || self.ports_open || self.paste_pending
    }

    fn send(&mut self, bytes: &[u8]) {
        if self.dialog_open() || !self.interactive() {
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
        if self.dialog_open() {
            return;
        }
        if self.layout(window).overlay {
            self.toggle_sidebar(window, cx);
            return;
        }
        window.focus(&self.focus, cx);
        if !self.begin_selection(event, window, cx) {
            return;
        }
        let (cell, side) = self
            .active_screen()
            .hit(event.position - self.bounds.origin);
        self.active_screen_mut().term.selection =
            Some(Selection::new(SelectionType::Simple, cell, side));
        cx.notify();
    }

    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag_selection(event) {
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
        if self.dialog_open() {
            return;
        }
        let lines = preferences::interaction().wheel_lines as f32;
        self.scroll_rows += match event.delta {
            ScrollDelta::Lines(delta) => delta.y * lines,
            ScrollDelta::Pixels(delta) => delta.y / px(screen::cell_h()) * lines / 3.,
        };
        let rows = self.scroll_rows.trunc() as i32;
        self.scroll_rows -= rows as f32;
        if !self.forward_wheel(event, rows) {
            self.active_screen_mut()
                .term
                .scroll_display(Scroll::Delta(rows));
        }
        cx.notify();
    }
}

impl Tem {
    fn terminal_surface(
        &mut self,
        grid: GridSize,
        active: bool,
        covered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (gpui::Div, GridSize) {
        self.active_screen_mut().update_history();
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
        let focus = self.focus.clone();
        let view = cx.entity();
        let terminal = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                if active {
                    window.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
                }
                view.update(cx, |this, cx| {
                    this.bounds = bounds;
                    this.active_screen().paint(
                        bounds,
                        &this.composition,
                        active && this.interactive() && !covered && focus.is_focused(window),
                        window,
                        cx,
                    );
                });
            },
        );
        let surface = div()
            .relative()
            .flex_1()
            .min_h_0()
            .p(crate::appearance::px(PADDING))
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .when(active, |d| {
                d.on_mouse_down(MouseButton::Left, cx.listener(Self::select))
                    .on_mouse_down(MouseButton::Right, cx.listener(Self::select))
                    .on_mouse_down(MouseButton::Middle, cx.listener(Self::select))
                    .on_mouse_move(cx.listener(Self::drag))
                    .capture_any_mouse_up(cx.listener(Self::release_pointer))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release_pointer))
                    .on_mouse_up_out(MouseButton::Right, cx.listener(Self::release_pointer))
                    .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::release_pointer))
            })
            .on_scroll(cx.listener(Self::scroll))
            .child(terminal.size_full())
            .when(active, |d| {
                d.children(self.find.clone())
                    .children(self.terminal_menu(cx))
            });
        (surface, grid)
    }
}

impl Render for Tem {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = self.layout(window);
        let (content, grid) = match &self.page {
            Page::Settings(page) => (div().flex_1().min_h_0().child(page.clone()), layout.grid),
            Page::Welcome if self.remote.is_none() => (self.welcome(cx), layout.grid),
            _ => self.terminal_area(&layout, window, cx),
        };
        let body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(
                if matches!(self.page, Page::Terminal) || self.remote.is_some() {
                    gpui::rgb(preferences::appearance().scheme.palette().bg)
                } else {
                    crate::appearance::rgb(BACKGROUND)
                },
            )
            .track_focus(&self.focus)
            .when(!matches!(self.page, Page::Settings(_)), |d| {
                d.on_key_down(cx.listener(Self::key_down))
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(layout.rail, |d| d.child(self.activity_bar(cx)))
                    .when(self.sidebar_open() && !layout.overlay, |d| {
                        d.child(self.sidebar(&layout, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .when(layout.tab || !matches!(self.page, Page::Terminal), |d| {
                                d.child(self.tab_strip(cx))
                            })
                            .child(content)
                            .children(self.transfer_panel(&layout, cx)),
                    )
                    .when(layout.overlay, |d| d.child(self.sidebar(&layout, cx))),
            )
            .child(self.status_bar(&layout, grid, cx))
            .when(!layout.overlay, |d| {
                d.children(
                    self.disconnect_notice(layout.queue_height, cx)
                        .map(|notice| {
                            notice.left(window.viewport_size().width - layout.area.width)
                        }),
                )
            })
            .children(self.host_dialog.clone())
            .when(self.ports_open, |body| {
                body.children(self.remote.as_ref().map(|r| r.ports.clone()))
            })
            .when(self.bookmark_modal, |d| d.children(self.bookmarks.clone()));
        self.frame(body, window, cx)
    }
}

struct StartupError(String);

impl Render for StartupError {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .bg(gpui::rgb(frame::CHROME))
            .text_color(gpui::rgb(frame::FOREGROUND))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(i18n::tr("无法启动 TEM", "Unable to start TEM")),
            )
            .child(self.0.clone())
    }
}

fn main() -> std::process::ExitCode {
    use std::process::ExitCode;

    let startup = profile::init();
    let exit = if let Err(error) = &startup {
        eprintln!("Unable to start TEM: {error:#}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    };
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let opened = match startup {
                    Ok(()) => cx
                        .update(|cx| {
                            i18n::init();
                            let bounds = Bounds::centered(None, size(px(960.0), px(600.0)), cx);
                            cx.open_window(frame::options("TEM", bounds), |window, cx| {
                                cx.new(|cx| workspace::Workspace::new(window, cx))
                            })
                        })
                        .await
                        .map(drop),
                    Err(error) => cx
                        .update(|cx| {
                            i18n::restored(preferences::Language::System.english());
                            let options = gpui::WindowOptions {
                                window_bounds: Some(gpui::WindowBounds::Windowed(
                                    Bounds::centered(None, size(px(520.0), px(200.0)), cx),
                                )),
                                titlebar: Some(gpui::TitlebarOptions {
                                    title: Some("TEM".into()),
                                    ..Default::default()
                                }),
                                ..Default::default()
                            };
                            cx.open_window(options, move |_, cx| {
                                cx.new(|_| StartupError(format!("{error:#}")))
                            })
                        })
                        .await
                        .map(drop),
                };
                if let Err(error) = opened {
                    eprintln!("Failed to open TEM: {error:#}");
                    std::process::exit(1);
                }
                cx.update(|cx| cx.activate(true));
            })
            .detach();
        });
    exit
}
