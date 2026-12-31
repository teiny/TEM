use std::ops::Range;

#[cfg(all(test, windows))]
pub(super) mod desktop_test;
mod login;
pub(crate) use login::LoginTarget;
use login::{JumpInfo, LoginForm};

use crate::appearance::{px, rgb};
use gpui::{
    Bounds, Context, ElementInputHandler, EntityInputHandler, FocusHandle, KeyDownEvent, Pixels,
    Point, Task, UTF16Selection, WeakEntity, Window, canvas, div, prelude::*, rgba,
};

use crate::{
    Tem,
    bookmarks::{Bookmark, LoginMode, terminal::TerminalOverrides},
    frame::{ACCENT, BORDER, CHROME},
    i18n::tr,
    ssh::{Endpoint, Failure, HostStore, Jump, Probe, Prompt, Verified},
};

#[derive(Default)]
enum Route {
    #[default]
    Direct,
    // Keep a typed or bookmarked destination separate from the jump login.
    Jump {
        destination: String,
        form: LoginForm,
    },
    Via {
        hop: JumpInfo,
        handle: Jump,
    },
}

enum State {
    JumpAddress,
    Checking,
    Confirm(Prompt),
    Done(Result<Verified, Failure>),
    Login,
    ReadingCredential,
    Authenticating,
    OpeningShell,
}

#[derive(Clone, Copy)]
pub(crate) enum ShellPlacement {
    Pane,
    Tab { show_bookmarks: bool },
}

pub(crate) struct HostDialog {
    parent: WeakEntity<Tem>,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    address: String,
    selection: Range<usize>,
    invalid: bool,
    state: State,
    store: Option<HostStore>,
    login: LoginForm,
    route: Route,
    bookmarked: bool,
    bookmark_name: String,
    bookmark_group: String,
    terminal: TerminalOverrides,
    automatic: bool,
    directory: String,
    reconnect: bool,
    placement: ShellPlacement,
    task: Option<Task<()>>,
}

impl Tem {
    pub(crate) fn connect_uri(
        &mut self,
        bookmark: Bookmark,
        placement: ShellPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_ssh_dialog(placement, window, cx, |dialog, cx| {
            dialog.address = bookmark.address;
            dialog.login = LoginForm::prefilled(bookmark.username, None);
            dialog.probe(true, cx);
        });
    }

    pub(crate) fn connect_via_uri(
        &mut self,
        bookmark: Bookmark,
        placement: ShellPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_ssh_dialog(placement, window, cx, |dialog, _| {
            dialog.route = Route::Jump {
                destination: bookmark.address,
                form: LoginForm::prefilled(bookmark.username, None),
            };
            dialog.state = State::JumpAddress;
        });
    }

    pub(crate) fn connect_bookmark(
        &mut self,
        bookmark: Bookmark,
        mode: LoginMode,
        placement: ShellPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(placement, ShellPlacement::Pane) && self.remote.is_some() {
            return;
        }
        self.show_ssh_dialog(placement, window, cx, |dialog, cx| {
            dialog.bookmarked = true;
            dialog.bookmark_name = bookmark.name;
            dialog.bookmark_group = bookmark.group;
            dialog.terminal = bookmark.terminal;
            dialog.automatic = mode == LoginMode::Automatic;
            dialog.directory = bookmark.directory;
            let destination = LoginForm::prefilled(bookmark.username, bookmark.key_path);
            if let Some(jump) = bookmark.jump {
                dialog.address = jump.address;
                dialog.login = LoginForm::prefilled(jump.username, jump.key_path);
                dialog.route = Route::Jump {
                    destination: bookmark.address,
                    form: destination,
                };
            } else {
                dialog.address = bookmark.address;
                dialog.login = destination;
            }
            dialog.probe(false, cx);
        });
    }

    pub(crate) fn reconnect_ssh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(remote) = self.remote.as_ref().filter(|remote| remote.ended()) else {
            return;
        };
        let target = remote.target.clone();
        self.show_ssh_dialog(ShellPlacement::Pane, window, cx, |dialog, _| {
            let login = LoginForm::reconnect(&target);
            if let Some(hop) = target.via {
                dialog.address = hop.address;
                dialog.login = LoginForm::prefilled(hop.username, hop.key_path);
                dialog.route = Route::Jump {
                    destination: target.address,
                    form: login,
                };
            } else {
                dialog.address = target.address;
                dialog.login = login;
            }
            dialog.state = State::Login;
            dialog.store = Some(target.store);
            dialog.bookmarked = target.bookmarked;
            dialog.bookmark_name = target.bookmark_name;
            dialog.bookmark_group = target.bookmark_group;
            dialog.terminal = target.terminal;
            dialog.directory = target.directory;
            dialog.reconnect = true;
        });
    }

    fn show_ssh_dialog(
        &mut self,
        placement: ShellPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
        initialize: impl FnOnce(&mut HostDialog, &mut Context<HostDialog>),
    ) {
        if self.dialog_open() || !self.composition.text.is_empty() {
            return;
        }
        let store = HostStore::local();
        #[cfg(all(test, windows))]
        let store = self
            .bookmark_test_root
            .as_ref()
            .map(|root| HostStore::new(root.join("host-keys")))
            .or(store);
        let parent = cx.weak_entity();
        self.host_dialog = Some(cx.new(|cx| {
            let focus = cx.focus_handle();
            let previous = window.focused(cx);
            window.focus(&focus, cx);
            let mut dialog = HostDialog {
                parent,
                focus,
                previous,
                address: String::new(),
                selection: 0..0,
                invalid: false,
                state: State::Checking,
                store,
                login: LoginForm::default(),
                route: Route::Direct,
                bookmarked: false,
                bookmark_name: String::new(),
                bookmark_group: String::new(),
                terminal: TerminalOverrides::default(),
                automatic: false,
                directory: String::new(),
                reconnect: false,
                placement,
                task: None,
            };
            initialize(&mut dialog, cx);
            dialog
        }));
        cx.notify();
    }
}

impl HostDialog {
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Dropping both the pending decision and task closes the worker channels.
        self.state = State::Checking;
        self.login = LoginForm::default();
        self.route = Route::Direct;
        self.task.take();
        let previous = self.previous.take();
        let _ = self.parent.update(cx, |tem, cx| {
            tem.host_dialog = None;
            window.focus(previous.as_ref().unwrap_or(&tem.focus), cx);
            cx.notify();
        });
    }

    fn verify_jump(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, State::JumpAddress) && !self.invalid {
            self.probe(false, cx);
        }
    }

    fn can_edit_jump_address(&self) -> bool {
        matches!(self.route, Route::Jump { .. }) && !self.bookmarked && !self.reconnect
    }

    fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Done(Err(_))) {
            return;
        }
        self.automatic = false;
        if self.can_edit_jump_address() {
            self.state = State::JumpAddress;
            self.selection = 0..self.address.len();
            window.notify_text_input_changed(&self.focus);
            cx.notify();
        } else {
            let quick_login =
                !self.bookmarked && !self.reconnect && matches!(self.route, Route::Direct);
            self.probe(quick_login, cx);
        }
    }

    fn jump_handle(&self) -> Option<Jump> {
        match &self.route {
            Route::Via { handle, .. } => Some(handle.clone()),
            _ => None,
        }
    }

    fn probe(&mut self, quick_login: bool, cx: &mut Context<Self>) {
        let Ok(endpoint) = Endpoint::parse(&self.address) else {
            if matches!(self.state, State::JumpAddress) {
                self.invalid = true;
            } else {
                self.state = State::Done(Err(Failure::Connection));
            }
            cx.notify();
            return;
        };
        self.address = endpoint.to_string();
        self.selection = self.address.len()..self.address.len();
        match self
            .store
            .clone()
            .ok_or(Failure::Storage)
            .and_then(|store| {
                Probe::start(endpoint, store, self.jump_handle(), self.terminal.network())
            }) {
            Ok(probe) => {
                self.state = State::Checking;
                self.task = Some(cx.spawn(async move |view, cx| {
                    if let Ok(prompt) = probe.prompts.recv().await
                        && view
                            .update(cx, |this, cx| {
                                this.state = State::Confirm(prompt);
                                cx.notify();
                            })
                            .is_err()
                    {
                        return;
                    }
                    let status = probe
                        .result
                        .recv()
                        .await
                        .unwrap_or(Err(Failure::Connection));
                    let _ = view.update_in(cx, |this, window, cx| {
                        if status.is_ok() && (quick_login || (this.bookmarked && !this.reconnect)) {
                            if quick_login {
                                this.state = State::Login;
                            } else {
                                this.bookmark_login(cx);
                            }
                            window.notify_text_input_changed(&this.focus);
                        } else {
                            this.state = State::Done(status);
                        }
                        cx.notify();
                    });
                }));
            }
            Err(error) => self.state = State::Done(Err(error)),
        }
        cx.notify();
    }

    fn decide(&mut self, accept: bool, cx: &mut Context<Self>) {
        // An event from the previous frame can arrive after the handshake timed out.
        if !matches!(self.state, State::Confirm(_)) {
            return;
        }
        if let State::Confirm(prompt) = std::mem::replace(&mut self.state, State::Checking) {
            let _ = prompt.decision.send(accept);
        }
        cx.notify();
    }

    fn edit(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        // Host labels use ASCII (punycode for international names). Reject a
        // malformed paste as a whole instead of silently changing the target.
        if !matches!(self.state, State::JumpAddress) {
            return;
        }
        if self.address.get(range.clone()).is_none()
            || !text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
            || self.address.len() - range.len() + text.len() > 260
        {
            self.invalid = true;
        } else {
            let caret = range.start + text.len();
            // The typed jump address can change without changing the destination.
            self.login = LoginForm::default();
            self.address.replace_range(range, text);
            self.selection = caret..caret;
            self.invalid = false;
        }
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if key == "escape" {
            self.close(window, cx);
        } else if matches!(self.state, State::Login) {
            if !self.login_key(event, window, cx) {
                return;
            }
        } else if matches!(self.state, State::Done(Ok(_))) && key == "enter" && !event.is_held {
            self.open_login(cx);
        } else if matches!(self.state, State::Confirm(_))
            && key == "enter"
            && modifiers.control
            && !event.is_held
        {
            self.decide(true, cx);
        } else if matches!(self.state, State::JumpAddress) {
            let selection = self.selection.clone();
            let len = self.address.len();
            match key {
                "enter" if !event.is_held => self.verify_jump(cx),
                "a" if modifiers.control || modifiers.platform => self.selection = 0..len,
                "v" if modifiers.control || modifiers.platform => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        self.edit(selection, text.trim(), cx);
                    }
                }
                "backspace" | "delete" => {
                    let range = if !selection.is_empty() {
                        selection
                    } else if key == "backspace" {
                        selection.start.saturating_sub(1)..selection.end
                    } else {
                        selection.start..(selection.end + 1).min(len)
                    };
                    self.edit(range, "", cx);
                }
                "left" | "right" | "home" | "end" => {
                    let caret = match key {
                        "home" => 0,
                        "end" => len,
                        "left" => selection
                            .start
                            .saturating_sub(usize::from(selection.is_empty())),
                        _ => (selection.end + usize::from(selection.is_empty())).min(len),
                    };
                    self.selection = caret..caret;
                }
                _ => return, // Let GPUI deliver printable characters to the field.
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn field(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus.clone();
        let view = cx.entity();
        let input = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
            },
        );
        let selected = !self.selection.is_empty();
        div()
            .relative()
            .w_full()
            .px_2()
            .py_1()
            .bg(rgb(CHROME))
            .border_1()
            .border_color(rgb(if self.invalid { 0xf48771 } else { ACCENT }))
            .font_family("Consolas")
            .text_size(px(14.))
            .overflow_hidden()
            .child(input.absolute().inset_0())
            .child(
                div()
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .text_ellipsis_start()
                            .child(self.address[..self.selection.start].to_owned()),
                    )
                    .when(!selected, |line| {
                        line.child(div().flex_none().w(px(1.)).h(px(17.)).bg(rgb(0xf1f1f1)))
                    })
                    .when(selected, |line| {
                        line.child(div().bg(rgb(0x264f78)).child(self.address.clone()))
                    })
                    .when(self.address.is_empty(), |line| {
                        line.child(div().text_color(rgb(0x969696)).child("example.org:22"))
                    })
                    .child(self.address[self.selection.end..].to_owned()),
            )
    }
}

impl EntityInputHandler for HostDialog {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = match self.state {
            State::JumpAddress => self.address.get(r.clone())?.to_owned(),
            State::Login => self.login.text_for_range(r.clone())?,
            _ => return None,
        };
        *actual = Some(r);
        Some(text)
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: match self.state {
                State::JumpAddress => self.selection.clone(),
                State::Login => self.login.selection(),
                _ => return None,
            },
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.state, State::Login) {
            self.login.edit(range, text);
            window.notify_text_input_changed(&self.focus);
            cx.notify();
        } else {
            self.edit(range.unwrap_or_else(|| self.selection.clone()), text, cx);
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

fn button(label: &'static str, primary: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(label)
        .px_3()
        .py_1()
        .rounded_sm()
        .cursor_pointer()
        .bg(rgb(if primary { ACCENT } else { 0x383838 }))
        .hover(move |b| b.bg(rgb(if primary { 0x026ec1 } else { 0x484848 })))
        .text_color(rgb(if primary { 0xffffff } else { 0xf0f0f0 }))
        .child(label)
}

fn code(text: &str, columns: usize) -> gpui::Div {
    // Fingerprints and normalized hostnames are ASCII. Never elide a suffix.
    let characters: Vec<_> = text.chars().collect();
    let rows = characters
        .chunks(columns)
        .map(|part| div().child(part.iter().collect::<String>()));
    div()
        .flex()
        .flex_col()
        .font_family("Consolas")
        .text_size(px(13.))
        .text_color(rgb(0xdcdcaa))
        .children(rows)
}

impl Render for HostDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if matches!(self.state, State::Login) {
            self.login.refresh_credentials(cx);
        }
        let columns = ((window.viewport_size().width - px(88.)) / px(8.5)).clamp(6., 54.) as usize;
        let mut body = div().flex().flex_col().gap_2();
        let mut actions = div().flex().justify_end().gap_2().flex_wrap();
        let address_label = |address: &str| {
            // Never obscure the identity of a host awaiting a trust decision.
            if matches!(
                self.state,
                State::Confirm(_) | State::Done(Err(Failure::Changed { .. }))
            ) {
                address.to_owned()
            } else {
                crate::preferences::network::display_address(address)
            }
        };
        match &self.route {
            Route::Jump { destination, .. } => {
                body = body.child(
                    div()
                        .text_color(rgb(0x75beff))
                        .child(tr("1 / 2   跳板机", "1 / 2   Jump host")),
                );
                if matches!(self.state, State::JumpAddress) {
                    body = body
                        .child(tr("目标主机", "Destination"))
                        .child(code(&address_label(destination), columns));
                }
            }
            Route::Via { hop, .. } => {
                body = body
                    .child(div().text_color(rgb(0x75beff)).child(tr(
                        "2 / 2   目标主机 · 经跳板机",
                        "2 / 2   Destination via jump host",
                    )))
                    .child(code(&address_label(&hop.address), columns));
            }
            Route::Direct => {}
        }
        if !matches!(self.state, State::JumpAddress) {
            body = body.child(code(&address_label(&self.address), columns));
        }
        let title = match &self.state {
            State::JumpAddress => {
                body = body
                    .child(tr(
                        "输入跳板机主机名或 IP，可选端口，默认 22。",
                        "Enter the jump hostname or IP address. The port defaults to 22.",
                    ))
                    .child(self.field(cx))
                    .when(self.invalid, |b| {
                        b.child(div().text_color(rgb(0xf48771)).child(tr(
                            "请检查地址与端口，例如 [::1]:2222。",
                            "Check the address and port, e.g. [::1]:2222.",
                        )))
                    })
                    .child(div().text_color(rgb(0xababab)).child(tr(
                        "先登录跳板机，再核验目标主机。",
                        "Log in to the jump host first, then verify the destination.",
                    )));
                actions = actions
                    .child(
                        button(tr("取消", "Cancel"), false)
                            .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
                    )
                    .child(
                        button(tr("核验", "Verify"), true)
                            .on_click(cx.listener(|this, _, _, cx| this.verify_jump(cx))),
                    );
                tr("核验 SSH 跳板机", "Verify SSH Jump Host")
            }
            State::Checking => {
                actions = actions.child(
                    button(tr("取消", "Cancel"), false)
                        .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
                );
                tr("正在核验 SSH 主机…", "Verifying SSH host…")
            }
            State::Confirm(prompt) => {
                body = body
                    .child(format!(
                        "{}  ·  {}",
                        prompt.algorithm,
                        tr("主机公钥指纹", "Host key fingerprint"),
                    ))
                    .child(code(&prompt.fingerprint, columns))
                    .child(tr(
                        "请通过可信渠道核对完整指纹。只有一致时才信任并保存。",
                        "Check the full fingerprint with a trusted source. Trust and save the key only if it matches.",
                    ))
                    .child(
                        div()
                            .text_color(rgb(0xababab))
                            .child(tr(
                                "Esc 取消　Ctrl+Enter 信任并保存",
                                "Esc Cancel   Ctrl+Enter Trust and Save",
                            )),
                    );
                actions =
                    actions
                        .child(button(tr("信任并保存", "Trust and Save"), true).on_click(
                            cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                                // A double click on the previous screen must never grant trust.
                                if event.click_count() == 1 {
                                    this.decide(true, cx);
                                }
                            }),
                        ))
                        .child(
                            button(tr("拒绝", "Reject"), false)
                                .on_click(cx.listener(|this, _, _, cx| this.decide(false, cx))),
                        );
                tr("首次连接此 SSH 主机", "First Connection to This SSH Host")
            }
            State::Login => {
                if self.reconnect {
                    body = body.child(tr(
                        "将建立新会话，之前的命令不会重放。请重新认证。",
                        "Log in again to start a new session. Previous commands will not be replayed.",
                    ));
                }
                body = body.child(self.login_fields(cx));
                actions = actions
                    .child(
                        button(tr("取消", "Cancel"), false)
                            .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
                    )
                    .child(
                        button(tr("登录", "Log In"), true)
                            .on_click(cx.listener(|this, _, _, cx| this.submit_login(cx))),
                    );
                if self.reconnect {
                    tr("重新连接 SSH", "Reconnect to SSH Host")
                } else {
                    tr("SSH 登录", "SSH Login")
                }
            }
            State::ReadingCredential | State::Authenticating | State::OpeningShell => {
                actions = actions.child(
                    button(tr("取消", "Cancel"), false)
                        .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
                );
                match self.state {
                    State::ReadingCredential => {
                        tr("正在读取登录凭据…", "Reading login credential…")
                    }
                    State::OpeningShell => tr("正在打开远程终端…", "Opening the remote terminal…"),
                    _ => tr("正在核对主机并登录…", "Verifying host and logging in…"),
                }
            }
            State::Done(status) => {
                let message = match status {
                    Ok(Verified::Saved) => tr(
                        "已保存主机公钥。下次连接时会自动核对。",
                        "Host key saved. TEM will check it automatically next time.",
                    ),
                    Ok(Verified::Matched) => tr(
                        "主机公钥与已保存的记录一致。",
                        "The host key matches the saved key.",
                    ),
                    Err(Failure::Rejected) => tr(
                        "已拒绝本次连接，未保存公钥。",
                        "Connection rejected. No key was saved.",
                    ),
                    Err(Failure::Storage) => tr(
                        "无法读取或安全保存主机记录，已阻止连接。请检查本地数据目录。",
                        "Connection blocked. TEM could not read or safely save the host key. Check the local data folder.",
                    ),
                    Err(Failure::Timeout) => tr(
                        "等待核验超时，已断开连接。",
                        "Verification timed out. The connection was closed.",
                    ),
                    Err(Failure::Jump) => tr(
                        "跳板连接中断或转发被拒绝。请检查目标地址和跳板机权限，必要时关闭并重新登录。",
                        "Jump connection lost or forwarding refused. Check the destination and permissions, then reconnect if needed.",
                    ),
                    Err(Failure::Certificate) => tr(
                        "暂不支持 SSH 主机证书，已阻止连接。",
                        "Connection blocked. TEM does not support SSH host certificates yet.",
                    ),
                    Err(Failure::Connection) => tr(
                        "无法完成 SSH 握手。请检查目标地址、端口和网络。",
                        "SSH handshake failed. Check the address, port and network.",
                    ),
                    Err(Failure::Untrusted) => tr(
                        "主机记录已丢失。请重新核验主机身份。",
                        "The saved host key is missing. Verify the host again.",
                    ),
                    Err(Failure::Authentication | Failure::KeyFile | Failure::PrivateKey) => tr(
                        "登录失败。请重新核验后重试。",
                        "Login failed. Verify the host again and retry.",
                    ),
                    Err(Failure::Changed { saved, received }) => {
                        body = body
                            .child(tr("已保存的指纹", "Saved fingerprint"))
                            .child(code(saved, columns))
                            .child(tr("本次收到的指纹", "Received fingerprint"))
                            .child(code(received, columns));
                        tr(
                            "主机公钥已变化，已阻止连接。请联系管理员核对，原记录未更改。",
                            "Connection blocked because the host key changed. Contact your administrator to verify the new key. The saved key is unchanged.",
                        )
                    }
                };
                body = body.child(message);
                actions = actions
                    .when(
                        status.is_err() && !matches!(status, Err(Failure::Jump)),
                        |line| {
                            let label = if self.can_edit_jump_address() {
                                tr("返回", "Back")
                            } else {
                                tr("重试", "Retry")
                            };
                            line.child(
                                button(label, false)
                                    .on_click(cx.listener(|this, _, w, cx| this.retry(w, cx))),
                            )
                        },
                    )
                    .child(
                        button(tr("关闭", "Close"), status.is_err())
                            .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
                    )
                    .when(status.is_ok(), |line| {
                        line.child(
                            button(tr("继续登录", "Continue to Login"), true)
                                .on_click(cx.listener(|this, _, _, cx| this.open_login(cx))),
                        )
                    });
                match status {
                    Ok(_) => tr("SSH 主机核验通过", "SSH Host Verified"),
                    Err(Failure::Changed { .. }) => {
                        tr("警告 · 主机密钥已变化", "Warning · Host Key Changed")
                    }
                    Err(Failure::Rejected) => tr("已取消核验", "Verification Cancelled"),
                    Err(_) => tr("SSH 主机核验失败", "SSH Host Verification Failed"),
                }
            }
        };
        let danger = matches!(self.state, State::Done(Err(Failure::Changed { .. })));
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
            .child(
                div()
                    .id("ssh-dialog")
                    .w_full()
                    .max_w(px(550.))
                    .max_h_full()
                    .overflow_y_scroll()
                    .bg(rgb(0x222222))
                    .rounded_md()
                    .shadow_lg()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .text_color(rgb(0xd4d4d4))
                    .text_size(px(14.))
                    .child(
                        div()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(if danger { 0xf48771 } else { 0xf0f0f0 }))
                                    .child(title),
                            )
                            .child(body)
                            .child(actions),
                    ),
            )
    }
}
