use crate::appearance::{px, rgb};
use async_channel::Receiver;
use gpui::{Context, Task, Window, div, prelude::*};
use std::time::{Duration, Instant};

use crate::{
    Tem,
    host_dialog::LoginTarget,
    i18n::tr,
    input::Composition,
    preferences::network::{self, Panel},
    screen::{GridSize, Screen},
    ssh::{RemoteShell, ShellEnd, ShellEvent},
};

enum State {
    Opening,
    Running,
    Ended(ShellEnd),
}

pub(crate) struct Remote {
    pub target: LoginTarget,
    pub screen: Screen,
    pub shell: RemoteShell,
    pub files: crate::explorer::Pane,
    pub transfers: crate::explorer::Transfers,
    pub ports: gpui::Entity<crate::ports::Ports>,
    state: State,
    grid: GridSize,
    // Replacing the remote drops the receiver and all pending callbacks with it.
    _pump: Task<()>,
    sync_timer: Option<Task<()>>,
}

pub(crate) struct ShellConnection {
    target: LoginTarget,
    grid: GridSize,
    shell: RemoteShell,
    events: Receiver<ShellEvent>,
    screen: Screen,
}

impl ShellConnection {
    pub(crate) fn new(
        target: LoginTarget,
        grid: GridSize,
        shell: RemoteShell,
        events: Receiver<ShellEvent>,
    ) -> Self {
        let mut screen = Screen::new(grid);
        screen.bell_override = target.terminal.bell;
        Self {
            target,
            grid,
            shell,
            events,
            screen,
        }
    }

    pub(crate) async fn wait_ready(&mut self) -> Result<(), ShellEnd> {
        // Servers can send banner output before acknowledging the shell request.
        loop {
            match self.events.recv().await {
                Ok(ShellEvent::Ready) => return Ok(()),
                Ok(ShellEvent::Closed(reason)) => return Err(reason),
                Ok(ShellEvent::Data(bytes)) => self.shell.write(&self.screen.feed(&bytes)),
                Err(_) => return Err(ShellEnd::Disconnected),
            }
        }
    }
}

impl Remote {
    pub fn title(&self) -> String {
        network::current().session_title(
            &self.target.bookmark_name,
            &self.target.username,
            &self.target.address,
        )
    }

    pub fn ended(&self) -> bool {
        matches!(self.state, State::Ended(_))
    }

    pub fn active(&self) -> bool {
        matches!(self.state, State::Running)
    }

    pub fn resize(&mut self, grid: GridSize) {
        if grid != self.grid {
            self.grid = grid;
            // The Windows local ConPTY redraw workaround does not apply to SSH.
            self.screen.term.resize(grid);
            if !self.ended() {
                self.shell.resize(grid.cols, grid.rows);
            }
        }
    }

    pub fn write(&self, bytes: &[u8]) {
        if self.active() {
            self.shell.write(bytes);
        }
    }

    fn receive(&mut self, event: ShellEvent) {
        match event {
            ShellEvent::Ready => self.state = State::Running,
            ShellEvent::Data(data) => {
                let reply = self.screen.feed(&data);
                if !reply.is_empty() {
                    self.shell.write(&reply);
                }
            }
            ShellEvent::Closed(reason) => {
                self.screen.finish_sync();
                self.state = State::Ended(reason);
                self.files = Default::default();
            }
        }
    }

    fn schedule_flush(&mut self, cx: &mut Context<Tem>) {
        self.sync_timer = self.screen.sync_deadline().map(|deadline| {
            cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(deadline.saturating_duration_since(Instant::now()))
                    .await;
                let _ = view.update(cx, |this, cx| {
                    if let Some(remote) = this.remote.as_mut() {
                        let reply = remote.screen.finish_sync();
                        if !reply.is_empty() {
                            remote.shell.write(&reply);
                        }
                        cx.notify();
                    }
                });
            })
        });
    }

    pub fn status(&self) -> String {
        let label = match self.state {
            State::Opening => tr("正在打开", "Connecting"),
            State::Running => tr("已连接", "Connected"),
            State::Ended(_) => tr("已断开", "Disconnected"),
        };
        let mut line = format!(
            "{label}  {}@{}",
            self.target.username,
            network::display_address(&self.target.address)
        );
        if let Some(hop) = &self.target.via {
            line.push_str(tr("  经 ", "  via "));
            line.push_str(&network::display_address(&hop.address));
        }
        line
    }

    fn notice(&self) -> Option<String> {
        let State::Ended(reason) = self.state else {
            return None;
        };
        Some(match reason {
            ShellEnd::Disconnected => tr("SSH 连接已中断", "SSH connection lost").into(),
            ShellEnd::Exited(code) => tr(
                format!("远程 Shell 已退出，退出码 {code}"),
                format!("Remote shell exited with code {code}"),
            ),
            ShellEnd::PtyDenied => tr(
                "服务器拒绝分配终端",
                "Server refused to allocate a terminal",
            )
            .into(),
            ShellEnd::ShellDenied => {
                tr("服务器拒绝启动 Shell", "Server refused to open a shell").into()
            }
            ShellEnd::Timeout => {
                tr("打开远程终端超时", "Timed out opening the remote terminal").into()
            }
        })
    }
}

impl Tem {
    pub(crate) fn attach_shell(
        &mut self,
        connection: ShellConnection,
        ready: bool,
        cx: &mut Context<Self>,
    ) {
        let ShellConnection {
            target,
            grid,
            shell,
            events,
            screen,
        } = connection;
        let pump = cx.spawn(async move |view, cx| {
            let mut first_event = ready.then_some(ShellEvent::Ready);
            loop {
                let first = match first_event.take() {
                    Some(first) => first,
                    None => events
                        .recv()
                        .await
                        .unwrap_or(ShellEvent::Closed(ShellEnd::Disconnected)),
                };
                let running = view.update(cx, |this, cx| {
                    let Some(remote) = this.remote.as_mut() else {
                        return false;
                    };
                    let was_active = remote.active();
                    for event in std::iter::once(first)
                        .chain(std::iter::from_fn(|| events.try_recv().ok()).take(15))
                    {
                        remote.receive(event);
                        if remote.ended() {
                            this.composition = Composition::default();
                            break;
                        }
                    }
                    remote.schedule_flush(cx);
                    let running = !remote.ended();
                    if !was_active && remote.active() {
                        let panel = if this.bookmark_modal {
                            Panel::Keep
                        } else {
                            remote.target.terminal.network().panel
                        };
                        match panel {
                            Panel::Files if !this.files_open => this.set_files_open(true, cx),
                            Panel::Collapse if this.sidebar_open() => {
                                this.set_files_open(false, cx)
                            }
                            _ => this.remote_ready(cx),
                        }
                    }
                    cx.notify();
                    running
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
            }
        });
        // Reauthentication may open a different account. Keep the old queue
        // only when the user, host, port and route still match.
        let mut transfers = self
            .remote
            .as_mut()
            .filter(|old| {
                old.ended()
                    && old.target.address == target.address
                    && old.target.username == target.username
                    && old.target.via == target.via
            })
            .map(|old| std::mem::take(&mut old.transfers))
            .unwrap_or_default();
        transfers.stop();
        self.find = None;
        self.remote = Some(Remote {
            target,
            screen,
            shell,
            files: Default::default(),
            transfers,
            ports: crate::ports::Ports::new(cx),
            state: State::Opening,
            grid,
            _pump: pump,
            sync_timer: None,
        });
        self.composition = Composition::default();
        self.scroll_rows = 0.;
        cx.notify();
    }

    pub(crate) fn return_local(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.ports_open = false;
        self.remote.take();
        self.composition = Composition::default();
        self.scroll_rows = 0.;
        window.focus(&self.focus, cx);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    pub(crate) fn disconnect_notice(
        &self,
        queue_height: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let message = self.remote.as_ref()?.notice()?;
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(crate::frame::STATUS_HEIGHT) + queue_height)
                .occlude()
                .flex()
                .flex_wrap()
                .gap_2()
                .items_center()
                .px_3()
                .py_2()
                .bg(rgb(0x252526))
                .border_t_1()
                .border_color(rgb(0x454545))
                .text_size(px(13.))
                .text_color(rgb(0xe7b777))
                .child(div().flex_1().child(message))
                .child(
                    div()
                        .id("return-local")
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .text_color(rgb(0xd4d4d4))
                        .hover(|s| s.bg(rgb(0x383838)))
                        .on_click(cx.listener(|this, _, w, cx| this.return_local(w, cx)))
                        .child(tr("返回本地", "Local Terminal")),
                )
                .child(
                    div()
                        .id("reconnect")
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(rgb(0x0e639c))
                        .hover(|s| s.bg(rgb(0x1177bb)))
                        .text_color(rgb(0xffffff))
                        .on_click(cx.listener(|this, _, w, cx| this.reconnect_ssh(w, cx)))
                        .child(tr("重新连接", "Reconnect")),
                ),
        )
    }
}
