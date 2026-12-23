//! Local TCP forwards are owned by the authenticated tab, not the dialog.
#[cfg(all(test, windows))]
pub(crate) mod desktop_test;
mod input;

use crate::{
    Tem,
    frame::{ACCENT, BORDER, CHROME, FOREGROUND, MUTED},
    i18n::tr,
    ssh::{Endpoint, Forward, ForwardError, ForwardEvent},
};
use gpui::{
    Context, Entity, FocusHandle, Task, WeakEntity, Window, div, prelude::*, px, rgb, rgba,
};
use input::{Field, Form};

pub(crate) struct Ports {
    parent: WeakEntity<Tem>,
    focus: FocusHandle,
    form: Form,
    rules: Vec<Rule>,
    next_id: usize,
    error: Option<ForwardError>,
}

struct Rule {
    id: usize,
    destination: String,
    port: u16,
    state: State,
    handle: Forward,
    _events: Task<()>,
}

#[derive(Clone, Copy)]
enum State {
    Starting,
    Listening(Option<ForwardError>),
    Stopping,
}

impl Tem {
    pub(crate) fn open_ports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_open() || !self.composition.text.is_empty() {
            return;
        }
        if let Some(remote) = self.remote.as_ref().filter(|r| r.active()) {
            self.ports_open = true;
            let focus = remote.ports.read(cx).focus.clone();
            window.focus(&focus, cx);
            window.notify_text_input_changed(&focus);
            cx.notify();
        }
    }
}

impl Ports {
    pub(crate) fn new(cx: &mut Context<Tem>) -> Entity<Self> {
        let parent = cx.weak_entity();
        cx.new(|cx| Self {
            parent,
            focus: cx.focus_handle(),
            form: Form::default(),
            rules: Vec::new(),
            next_id: 0,
            error: None,
        })
    }

    pub(crate) fn listening(&self) -> usize {
        self.rules
            .iter()
            .filter(|r| matches!(r.state, State::Listening(_)))
            .count()
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.parent.update(cx, |tem, cx| {
            tem.ports_open = false;
            window.focus(&tem.focus, cx);
            window.notify_text_input_changed(&tem.focus);
            cx.notify();
        });
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Some((port, destination)) = self.form.validate() else {
            cx.notify();
            return;
        };
        let name = destination.to_string();
        let Some(parent) = self.parent.upgrade() else {
            return;
        };
        let Some(remote) = parent.read(cx).remote.as_ref().filter(|r| r.active()) else {
            return;
        };
        let handle = match remote.shell.forward(port, destination) {
            Ok(handle) => handle,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let id = self.next_id;
        self.next_id += 1;
        let events = handle.events.clone();
        let task = cx.spawn(async move |view, cx| {
            loop {
                let event = events.recv().await.unwrap_or(ForwardEvent::Stopped);
                let active = view.update(cx, |this, cx| this.receive(id, event, cx));
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        });
        self.rules.push(Rule {
            id,
            port,
            handle,
            destination: name,
            state: State::Starting,
            _events: task,
        });
        self.form = Form::default();
        self.error = None;
        cx.notify();
    }

    fn stop(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(rule) = self.rules.iter_mut().find(|r| r.id == id) {
            rule.state = State::Stopping;
            rule.handle.stop();
            cx.notify();
        }
    }

    fn receive(&mut self, id: usize, event: ForwardEvent, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.rules.iter().position(|r| r.id == id) else {
            return false;
        };
        let rule = &mut self.rules[index];
        match event {
            ForwardEvent::Stopped => {
                self.rules.remove(index);
            }
            _ if matches!(rule.state, State::Stopping) => return true,
            ForwardEvent::Listening(port) => {
                rule.port = port;
                rule.state = State::Listening(None);
            }
            ForwardEvent::Failed(error) => {
                if matches!(rule.state, State::Starting)
                    || matches!(error, ForwardError::Bind | ForwardError::InUse)
                {
                    let rule = self.rules.remove(index);
                    self.error = Some(error);
                    if self.form.is_empty() {
                        self.form.restore(rule.port, rule.destination);
                    }
                } else {
                    // Failure of a single remote channel leaves the listener usable.
                    rule.state = State::Listening(Some(error));
                }
            }
        }
        cx.notify();
        let _ = self.parent.update(cx, |_, cx| cx.notify());
        self.rules.iter().any(|r| r.id == id)
    }
}

fn message(error: ForwardError) -> &'static str {
    match error {
        ForwardError::Limit => tr(
            "此会话的转发数已达上限。请先停止一条转发。",
            "Forwarding limit reached. Stop a forward in this session first.",
        ),
        ForwardError::InUse => tr(
            "本地端口已占用。请选择其他端口或留空。",
            "Local port in use. Choose another or leave it blank.",
        ),
        ForwardError::Bind => tr(
            "无法监听此本地端口。请检查端口与权限。",
            "Cannot bind this port. Check the port and permissions.",
        ),
        ForwardError::Denied => tr(
            "SSH 服务器拒绝了转发请求。",
            "The SSH server refused a forwarding request.",
        ),
        ForwardError::Timeout => tr("转发连接超时。", "The forwarded connection timed out."),
        ForwardError::Connection => tr(
            "无法建立转发连接。请检查会话和目标地址。",
            "Could not forward the connection. Check the session and destination.",
        ),
    }
}

impl Render for Ports {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self
            .parent
            .upgrade()
            .is_some_and(|p| p.read(cx).remote.as_ref().is_some_and(|r| r.active()));
        let narrow = window.viewport_size().width < px(520.);
        let mut list = div().flex().flex_col();
        for rule in &self.rules {
            let id = rule.id;
            let (label, color) = match rule.state {
                State::Starting => (tr("启动中", "Starting"), MUTED),
                State::Stopping => (tr("停止中", "Stopping"), MUTED),
                State::Listening(_) => (tr("监听中", "Listening"), 0x73c991),
            };
            let local = if rule.port == 0 {
                "127.0.0.1:…".to_owned()
            } else {
                format!("127.0.0.1:{}", rule.port)
            };
            let address = div()
                .flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .font_family("Consolas")
                .when(narrow, |d| d.flex_col().gap_0())
                .child(div().flex_none().child(local))
                .when(!narrow, |d| {
                    d.child(div().text_color(rgb(MUTED)).child("→"))
                })
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_middle()
                        .child(rule.destination.clone()),
                );
            list = list.child(
                div()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(address)
                            .child(div().flex_none().text_color(rgb(color)).child(label))
                            .when(!matches!(rule.state, State::Stopping), |d| {
                                d.child(
                                    div()
                                        .id(("stop-port", id))
                                        .cursor_pointer()
                                        .flex_none()
                                        .px_2()
                                        .py_1()
                                        .rounded_sm()
                                        .hover(|s| s.bg(rgb(0x424242)))
                                        .child(tr("停止", "Stop"))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| this.stop(id, cx)),
                                        ),
                                )
                            }),
                    )
                    .when_some(
                        match rule.state {
                            State::Listening(err) => err,
                            _ => None,
                        },
                        |d, e| {
                            d.child(
                                div()
                                    .text_color(rgb(0xe7b777))
                                    .child(tr("最近一次错误 · ", "Last error · "))
                                    .child(message(e)),
                            )
                        },
                    ),
            );
        }
        let error = self.form.warning().or_else(|| self.error.map(message));
        let title = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .border_b_2()
                    .border_color(rgb(ACCENT))
                    .pb_1()
                    .child(tr("端口转发", "Port Forwarding")),
            )
            .child(
                div()
                    .id("close-ports")
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(0x383838)))
                    .child(tr("关闭  Esc", "Close  Esc"))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            );
        let mut content = div().p_4().flex().flex_col().gap_3().child(title);
        if active {
            let local = self.field(
                Field::Local,
                tr("本地端口", "Local port"),
                tr("自动分配", "Automatic"),
                narrow,
                cx,
            );
            let destination = self.field(
                Field::Destination,
                tr("目标地址", "Destination"),
                "localhost:8080",
                narrow,
                cx,
            );
            let start = div()
                .id("forward-port")
                .flex_none()
                .flex()
                .h(px(30.))
                .items_center()
                .justify_center()
                .cursor_pointer()
                .px_3()
                .rounded_sm()
                .bg(rgb(ACCENT))
                .hover(|d| d.bg(rgb(0x026ec1)))
                .text_color(rgb(0xffffff))
                .child(tr("开始转发", "Forward Port"))
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)));
            let fields = div()
                .flex()
                .gap_2()
                .when(narrow, |d| d.flex_col())
                .when(!narrow, |d| d.items_end())
                .child(local)
                .child(destination)
                .child(start);
            content = content
                .child(div().text_color(rgb(MUTED)).child(tr(
                    "仅监听 127.0.0.1，目标地址由当前 SSH 主机访问。",
                    "TEM listens on 127.0.0.1 only. The SSH host connects to the destination.",
                )))
                .child(fields)
                .when_some(error, |d, msg| {
                    d.child(div().text_color(rgb(0xf48771)).child(msg))
                });
            if self.rules.is_empty() {
                content = content.child(
                    div()
                        .py_3()
                        .bg(rgb(CHROME))
                        .text_center()
                        .text_color(rgb(MUTED))
                        .child(tr(
                            "当前会话没有转发端口",
                            "No forwarded ports in this session",
                        )),
                );
            } else {
                let note = tr(
                    "关闭面板后继续转发。断开会话或关闭标签会停止转发。",
                    "Forwarding continues when this panel closes and stops when the session or tab closes.",
                );
                content = content
                    .child(list)
                    .child(div().text_color(rgb(MUTED)).child(note));
            }
        } else {
            content = content.child(tr(
                "SSH 已断开，转发已停止。",
                "SSH disconnected. Forwarding stopped.",
            ));
        }
        let panel = div()
            .id("port-forwarding")
            .w_full()
            .max_w(px(650.))
            .max_h_full()
            .overflow_y_scroll()
            .bg(rgb(0x222222))
            .rounded_md()
            .shadow_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .text_color(rgb(FOREGROUND))
            .text_size(px(13.))
            .child(content);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x00000077))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .flex()
            .items_center()
            .justify_center()
            .p_3()
            .child(panel)
    }
}
