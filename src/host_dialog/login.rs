use super::*;
use crate::{
    explorer::Layout,
    remote::ShellConnection,
    ssh::{Credentials, Login, LoginAttempt, ShellEnd},
};
use gpui::{MouseButton, PathPromptOptions};
use std::path::PathBuf;
use zeroize::Zeroizing;

mod credentials;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Field {
    #[default]
    Username,
    Secret,
}

// Only these non-secret fields survive a login. Reconnect asks for fresh credentials.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct JumpInfo {
    pub address: String,
    pub username: String,
    pub key_path: Option<PathBuf>,
}

#[derive(Clone)]
pub(crate) struct LoginTarget {
    pub bookmarked: bool,
    pub bookmark_name: String,
    pub bookmark_group: String,
    pub terminal: TerminalOverrides,
    pub directory: String,
    pub address: String,
    pub username: String,
    pub store: HostStore,
    pub(crate) key_path: Option<PathBuf>,
    pub via: Option<JumpInfo>,
}

impl LoginTarget {
    pub(crate) fn bookmark(&self) -> Option<crate::bookmarks::Bookmark> {
        self.bookmarked.then(|| crate::bookmarks::Bookmark {
            name: self.bookmark_name.clone(),
            group: self.bookmark_group.clone(),
            terminal: self.terminal,
            username: self.username.clone(),
            address: self.address.clone(),
            key_path: self.key_path.clone(),
            directory: self.directory.clone(),
            jump: self.via.as_ref().map(|hop| crate::bookmarks::JumpBookmark {
                address: hop.address.clone(),
                username: hop.username.clone(),
                key_path: hop.key_path.clone(),
            }),
        })
    }
}

#[derive(Default)]
pub(super) struct LoginForm {
    username: String,
    secret: Zeroizing<String>,
    use_key: bool,
    path: Option<PathBuf>,
    active: Field,
    // Byte offsets internally, UTF-16 only at the platform boundary.
    selection: Range<usize>,
    error: Option<&'static str>,
    invalid_username: bool,
    invalid_secret: bool,
    credentials: credentials::Controls,
}

fn byte_offset(text: &str, mut units: usize) -> Option<usize> {
    for (i, ch) in text.char_indices() {
        if units == 0 {
            return Some(i);
        }
        units = units.checked_sub(ch.len_utf16())?;
    }
    (units == 0).then_some(text.len())
}

impl LoginForm {
    #[cfg(all(test, windows))]
    pub(super) fn error_for_test(&self) -> Option<&'static str> {
        self.error
    }

    pub(super) fn reconnect(target: &LoginTarget) -> Self {
        Self::prefilled(target.username.clone(), target.key_path.clone())
    }

    pub(super) fn prefilled(username: String, path: Option<PathBuf>) -> Self {
        Self {
            active: if username.is_empty() {
                Field::Username
            } else {
                Field::Secret
            },
            username,
            use_key: path.is_some(),
            path,
            ..Default::default()
        }
    }

    fn value(&self, field: Field) -> &str {
        match field {
            Field::Username => &self.username,
            Field::Secret => &self.secret,
        }
    }

    fn focus(&mut self, field: Field) {
        self.active = field;
        let end = self.value(field).len();
        self.selection = end..end;
    }

    fn set_method(&mut self, use_key: bool) {
        if self.use_key != use_key {
            self.use_key = use_key;
            self.reset_identity();
            self.invalid_secret = false;
            if !self.invalid_username {
                self.error = None;
            }
            self.focus(if self.username.is_empty() {
                Field::Username
            } else {
                Field::Secret
            });
        }
    }

    fn reset_identity(&mut self) {
        self.secret = Zeroizing::default();
        self.credentials = Default::default();
        if self.active == Field::Secret {
            self.selection = 0..0;
        }
    }

    fn set_key_path(&mut self, path: Option<PathBuf>) {
        self.reset_identity();
        self.path = path;
        self.invalid_secret = false;
        self.focus(Field::Secret);
        self.error = None;
    }

    pub(super) fn selection(&self) -> Range<usize> {
        let value = self.value(self.active);
        let offset = |i| value[..i].encode_utf16().count();
        offset(self.selection.start)..offset(self.selection.end)
    }

    pub(super) fn text_for_range(&self, range: Range<usize>) -> Option<String> {
        let value = self.value(self.active);
        let start = byte_offset(value, range.start)?;
        let end = byte_offset(value, range.end)?;
        let part = value.get(start..end)?;
        Some(match self.active {
            Field::Username => part.to_owned(),
            // Never expose a password to platform text services.
            Field::Secret => "•".repeat(range.len()),
        })
    }

    pub(super) fn edit(&mut self, range: Option<Range<usize>>, text: &str) {
        let value = self.value(self.active);
        let range = match range {
            Some(r) => {
                let (Some(start), Some(end)) =
                    (byte_offset(value, r.start), byte_offset(value, r.end))
                else {
                    return;
                };
                if start > end {
                    return;
                }
                start..end
            }
            None => self.selection.clone(),
        };
        let replaces_all = range.start == 0 && range.end == value.len();
        match self.active {
            Field::Username => self.reset_identity(),
            Field::Secret => self.credentials.edited(replaces_all),
        }
        if text.chars().any(char::is_control) {
            match self.active {
                Field::Username => self.invalid_username = true,
                Field::Secret => {
                    // An invalid replacement must never submit the previous secret.
                    self.secret = Zeroizing::default();
                    self.selection = 0..0;
                    self.invalid_secret = true;
                }
            }
            self.error = Some(tr(
                "请输入单行文本，不含换行或控制字符。",
                "Enter one line without control characters.",
            ));
            return;
        }
        let caret = range.start + text.len();
        match self.active {
            Field::Username => self.username.replace_range(range, text),
            Field::Secret => {
                let value = &self.secret;
                let mut next = Zeroizing::new(String::with_capacity(
                    value.len() - range.len() + text.len(),
                ));
                next.push_str(&value[..range.start]);
                next.push_str(text);
                next.push_str(&value[range.end..]);
                self.secret = next;
            }
        }
        self.selection = caret..caret;
        match self.active {
            Field::Username => self.invalid_username = false,
            Field::Secret => self.invalid_secret = false,
        }
        if !self.invalid_username && !self.invalid_secret {
            self.error = None;
        }
    }

    fn navigate(&mut self, key: &str) {
        let value = self.value(self.active);
        let mut range = self.selection.clone();
        let prev = value[..range.start]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = range.end + value[range.end..].chars().next().map_or(0, char::len_utf8);
        let caret = match key {
            "left" if range.is_empty() => prev,
            "left" => range.start,
            "right" if range.is_empty() => next,
            "right" => range.end,
            "home" => 0,
            "end" => value.len(),
            _ => {
                if range.is_empty() {
                    range = if key == "delete" {
                        range.start..next
                    } else {
                        prev..range.end
                    };
                }
                self.selection = range;
                self.edit(None, "");
                return;
            }
        };
        self.selection = caret..caret;
    }

    fn take_login(&mut self) -> Result<Login, &'static str> {
        if self.invalid_username || self.invalid_secret {
            self.focus(if self.invalid_username {
                Field::Username
            } else {
                Field::Secret
            });
            return Err(tr(
                "请修正被拒绝的输入后重试。",
                "Correct the invalid input and try again.",
            ));
        }
        if self.username.trim().is_empty() {
            self.focus(Field::Username);
            return Err(tr("请输入用户名。", "Enter a username."));
        }
        self.focus(Field::Secret);
        let credentials = if self.use_key {
            Credentials::PrivateKey {
                path: self.path.clone().ok_or(tr(
                    "请选择本地私钥文件。",
                    "Choose a local private key file.",
                ))?,
                passphrase: std::mem::take(&mut self.secret),
            }
        } else {
            if self.secret.is_empty() {
                return Err(tr("请输入密码。", "Enter a password."));
            }
            Credentials::Password(std::mem::take(&mut self.secret))
        };
        self.selection = 0..0;
        self.error = None;
        self.credentials.edited(true);
        Ok(Login {
            username: self.username.trim().to_owned(),
            credentials,
        })
    }
}

impl HostDialog {
    pub(super) fn open_login(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, State::Done(Ok(_))) {
            self.state = State::Login;
            cx.notify();
        }
    }

    fn choose_key(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Login) || !self.login.use_key {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr("选择 SSH 私钥", "Choose SSH Private Key").into()),
        });
        self.task = Some(cx.spawn(async move |view, cx| {
            let paths = paths.await;
            let _ = view.update(cx, |this, cx| {
                if !matches!(this.state, State::Login) || !this.login.use_key {
                    return;
                }
                match paths {
                    Ok(Ok(Some(mut files))) => {
                        this.login.set_key_path(files.pop());
                    }
                    Ok(Ok(None)) => return,
                    _ => {
                        this.login.error = Some(tr(
                            "无法打开文件选择器。",
                            "Could not open the file picker.",
                        ))
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn submit_login(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Login) {
            return;
        }
        let Ok(endpoint) = Endpoint::parse(&self.address) else {
            return;
        };
        let login = match self
            .login
            .check_vault(cx)
            .and_then(|_| self.login.take_login())
        {
            Ok(login) => login,
            Err(message) => {
                self.login.error = Some(message);
                cx.notify();
                return;
            }
        };
        let Some(store) = self.store.clone() else {
            self.login_failed(Failure::Storage);
            cx.notify();
            return;
        };
        let target = LoginTarget {
            bookmarked: self.bookmarked,
            bookmark_name: self.bookmark_name.clone(),
            bookmark_group: self.bookmark_group.clone(),
            terminal: self.terminal,
            directory: self.directory.clone(),
            address: endpoint.to_string(),
            username: login.username.clone(),
            key_path: match &login.credentials {
                Credentials::PrivateKey { path, .. } => Some(path.clone()),
                Credentials::Password(_) => None,
            },
            store: store.clone(),
            via: match &self.route {
                Route::Via { hop, .. } => Some(hop.clone()),
                _ => None,
            },
        };
        let save = self.pending_save(&login);
        let attempt = LoginAttempt::start(
            endpoint,
            store,
            login,
            self.jump_handle(),
            self.terminal.network(),
        );
        let attempt = match attempt {
            Ok(attempt) => attempt,
            Err(error) => {
                self.login_failed(error);
                cx.notify();
                return;
            }
        };
        self.state = State::Authenticating;
        self.task = Some(cx.spawn(async move |view, cx| {
            let status = attempt
                .events
                .recv()
                .await
                .unwrap_or(Err(Failure::Connection));
            let connection = view.update_in(cx, |this, window, cx| {
                if !matches!(this.state, State::Authenticating) {
                    return None;
                }
                let parent = this.parent.upgrade()?;
                if status.is_ok()
                    && let Some(save) = save
                {
                    save.write(window, cx);
                }
                if matches!(this.route, Route::Jump { .. }) {
                    match status.and_then(|()| attempt.into_jump()) {
                        Ok(handle) => {
                            let Route::Jump { destination, form } = std::mem::take(&mut this.route)
                            else {
                                unreachable!()
                            };
                            let hop = JumpInfo {
                                address: target.address,
                                username: target.username,
                                key_path: target.key_path,
                            };
                            let same_hop = this.reconnect
                                && parent
                                    .read(cx)
                                    .remote
                                    .as_ref()
                                    .and_then(|r| r.target.via.as_ref())
                                    == Some(&hop);
                            this.route = Route::Via { hop, handle };
                            this.address = destination;
                            this.selection = this.address.len()..this.address.len();
                            this.login = form;
                            if same_hop {
                                this.state = State::Login;
                            } else {
                                this.probe(false, cx);
                            }
                            window.notify_text_input_changed(&this.focus);
                        }
                        Err(error) => this.login_failed(error),
                    }
                    cx.notify();
                    return None;
                }
                let grid = match this.placement {
                    ShellPlacement::Pane => parent.read(cx).pane_grid(window, cx),
                    ShellPlacement::Tab { show_bookmarks } => {
                        Layout::new(
                            window.viewport_size(),
                            show_bookmarks && Layout::can_dock(window.viewport_size().width),
                            crate::frame::height(window),
                        )
                        .grid
                    }
                };
                match status.and_then(|()| attempt.open_shell(grid.cols, grid.rows)) {
                    Ok((shell, events)) => {
                        this.state = State::OpeningShell;
                        cx.notify();
                        Some(ShellConnection::new(target, grid, shell, events))
                    }
                    Err(error) => {
                        this.login_failed(error);
                        cx.notify();
                        None
                    }
                }
            });
            let Ok(Some(mut connection)) = connection else {
                return;
            };
            let ready = connection.wait_ready().await;
            let _ = view.update_in(cx, |this, window, cx| {
                if !matches!(this.state, State::OpeningShell) {
                    return;
                }
                match ready {
                    Ok(()) => this.show_connected_shell(connection, window, cx),
                    Err(ShellEnd::PtyDenied) => {
                        this.shell_failed(tr(
                            "服务器拒绝分配终端。",
                            "Server refused to allocate a terminal.",
                        ));
                    }
                    Err(ShellEnd::ShellDenied) => {
                        this.shell_failed(tr(
                            "服务器拒绝启动 Shell。",
                            "Server refused to open a shell.",
                        ));
                    }
                    Err(ShellEnd::Timeout) => {
                        this.shell_failed(tr(
                            "打开远程终端超时。",
                            "Timed out opening the remote terminal.",
                        ));
                    }
                    _ => this.login_failed(Failure::Connection),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn show_connected_shell(
        &mut self,
        connection: ShellConnection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = self.parent.upgrade() else {
            return;
        };
        // The shell worker owns the jump handle after opening its session.
        self.route = Route::Direct;
        match self.placement {
            ShellPlacement::Pane => parent.update(cx, |tem, cx| {
                tem.host_dialog = None;
                tem.attach_shell(connection, true, cx);
                window.focus(&tem.focus, cx);
            }),
            ShellPlacement::Tab { show_bookmarks } => {
                let workspace = parent.read(cx).workspace.clone();
                parent.update(cx, |tem, cx| {
                    tem.host_dialog = None;
                    window.focus(&tem.focus, cx);
                    cx.notify();
                });
                if let Some(workspace) = workspace {
                    let _ = workspace.update(cx, |ws, cx| {
                        ws.show_connected_tab(
                            parent.entity_id(),
                            connection,
                            show_bookmarks,
                            window,
                            cx,
                        );
                    });
                }
            }
        }
    }

    fn shell_failed(&mut self, message: &'static str) {
        self.login.error = Some(message);
        self.state = State::Login;
    }

    fn login_failed(&mut self, failure: Failure) {
        // Never interpolate server messages, filenames or parser diagnostics.
        let message = match failure {
            Failure::Authentication => tr(
                "认证未通过。请检查用户名和登录方式后重试。",
                "Authentication failed. Check the username and login method, then try again.",
            ),
            Failure::KeyFile => tr(
                "无法读取私钥。请选择不超过 1 MiB 的本地文件。",
                "Cannot read the private key. Choose a local file up to 1 MiB.",
            ),
            Failure::PrivateKey => tr(
                "无法解锁私钥。请检查文件格式和私钥口令。",
                "Cannot unlock the private key. Check its format and passphrase.",
            ),
            Failure::Timeout => tr(
                "登录超时。请检查网络后重试。",
                "Login timed out. Check your connection and try again.",
            ),
            Failure::Connection => tr(
                "SSH 连接中断。请检查网络后重试。",
                "SSH connection lost. Check your network and try again.",
            ),
            _ => {
                self.login = LoginForm::default();
                self.state = State::Done(Err(failure));
                return;
            }
        };
        self.login.error = Some(message);
        self.state = State::Login;
    }

    pub(super) fn login_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = event.keystroke.modifiers;
        let shortcut = modifiers.control || modifiers.platform;
        let key = event.keystroke.key.as_str();
        match key {
            "tab" => self.login.focus(match self.login.active {
                Field::Username => Field::Secret,
                Field::Secret => Field::Username,
            }),
            "enter" if !event.is_held => {
                if self.login.active == Field::Username && !shortcut {
                    self.login.focus(Field::Secret);
                } else {
                    self.submit_login(cx);
                }
            }
            "a" if shortcut => self.login.selection = 0..self.login.value(self.login.active).len(),
            "v" if shortcut => {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.login.edit(None, &Zeroizing::new(text));
                }
            }
            "c" | "x" if shortcut => {}
            "left" | "right" | "home" | "end" | "delete" | "backspace" => self.login.navigate(key),
            _ => return false,
        }
        window.notify_text_input_changed(&self.focus);
        true
    }

    fn login_field(
        &self,
        field: Field,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.login.active == field;
        let value = self.login.value(field);
        let selection = if active {
            self.login.selection.clone()
        } else {
            value.len()..value.len()
        };
        let display = |part: &str| match field {
            Field::Username => part.to_owned(),
            Field::Secret => "•".repeat(part.chars().count()),
        };
        div()
            .relative()
            .flex()
            .items_center()
            .w_full()
            .px_2()
            .py_1()
            .min_h(px(31.))
            .bg(rgb(CHROME))
            .border_1()
            .border_color(rgb(if active { ACCENT } else { 0x454545 }))
            .overflow_hidden()
            .whitespace_nowrap()
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.login.focus(field);
                    window.notify_text_input_changed(&this.focus);
                    cx.notify();
                }),
            )
            .when(active, |line| {
                let focus = self.focus.clone();
                let view = cx.entity();
                line.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .child(
                div()
                    .text_ellipsis_start()
                    .child(display(&value[..selection.start])),
            )
            .when(active && selection.is_empty(), |line| {
                line.child(div().flex_none().w(px(1.)).h(px(17.)).bg(rgb(0xf1f1f1)))
            })
            .when(!selection.is_empty(), |line| {
                line.child(
                    div()
                        .bg(rgb(0x264f78))
                        .child(display(&value[selection.clone()])),
                )
            })
            .when(value.is_empty(), |line| {
                line.child(
                    div()
                        .truncate()
                        .text_color(rgb(0x969696))
                        .child(placeholder),
                )
            })
            .child(display(&value[selection.end..]))
    }

    pub(super) fn login_fields(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let key = self.login.use_key;
        let method = |label, use_key, cx: &mut Context<Self>| {
            button(label, key == use_key).on_click(cx.listener(move |this, _, _, cx| {
                this.login.set_method(use_key);
                cx.notify();
            }))
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(method(tr("密码", "Password"), false, cx))
                    .child(method(tr("私钥", "Private Key"), true, cx)),
            )
            .child(tr("用户名", "Username"))
            .child(self.login_field(Field::Username, tr("SSH 用户名", "SSH username"), cx))
            .when(key, |form| {
                let file = self
                    .login
                    .path
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_else(|| tr("未选择文件", "No file selected").into());
                form.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            button(tr("选择私钥", "Choose Key"), false)
                                .flex_none()
                                .on_click(cx.listener(|this, _, _, cx| this.choose_key(cx))),
                        )
                        .child(div().min_w_0().truncate().text_ellipsis_start().child(file)),
                )
            })
            .child(if key {
                tr("私钥口令", "Key passphrase")
            } else {
                tr("密码", "Password")
            })
            .child(self.login_field(
                Field::Secret,
                if key {
                    tr("未加密时留空", "Leave blank if unencrypted")
                } else {
                    tr("输入密码", "Enter password")
                },
                cx,
            ))
            .when_some(self.login.error, |line, error| {
                line.child(div().text_color(rgb(0xf48771)).child(error))
            })
            .when(self.bookmarked, |form| {
                form.child(self.credential_controls(cx))
            })
            .when(!self.bookmarked, |form| {
                form.child(div().text_color(rgb(0xababab)).child(tr(
                    "密码和私钥口令仅用于本次登录，不会保存。",
                    "TEM uses your password or passphrase only for this login and never saves it.",
                )))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> LoginForm {
        let mut form = LoginForm::default();
        form.edit(None, "测试用户");
        form.focus(Field::Secret);
        form
    }

    #[test]
    fn address_bar_focuses_first_missing_login_field() {
        let mut bare = LoginForm::prefilled(String::new(), None);
        bare.edit(None, "alice");
        assert_eq!(bare.username, "alice");
        assert!(bare.secret.is_empty());
        let mut named = LoginForm::prefilled("alice".into(), None);
        named.edit(None, "password");
        assert_eq!(named.take_login().unwrap().username, "alice");
    }

    #[test]
    fn platform_sees_only_masked_utf16_and_submit_clears_the_field() {
        let mut form = form();
        form.edit(None, " 中🙂 ");
        assert_eq!(form.selection(), 5..5);
        assert!(form.text_for_range(0..5).as_deref() == Some("•••••"));
        assert!(form.text_for_range(2..3).is_none());
        form.navigate("left");
        form.navigate("backspace");
        form.edit(Some(1..2), "文");
        let request = form.take_login().unwrap();
        assert!(matches!(request.credentials, Credentials::Password(p) if p.as_str() == " 文 "));
        assert!(form.secret.is_empty());
        assert_eq!(form.selection(), 0..0);
        assert!(form.take_login().is_err());
    }

    #[test]
    fn invalid_paste_cannot_submit_stale_credentials_in_either_mode() {
        for key in [false, true] {
            let mut form = form();
            form.set_method(key);
            form.path = Some("example".into());
            form.edit(None, "x");
            form.edit(Some(0..1), "y\n");
            assert!(form.secret.is_empty());
            form.focus(Field::Username);
            form.edit(None, "z");
            assert!(form.take_login().is_err());
            form.edit(None, "z");
            assert!(form.take_login().is_ok());
        }
    }

    #[test]
    fn changing_method_discards_secret_and_retry_preserves_only_nonsecret_fields() {
        let mut form = form();
        form.edit(None, "x");
        form.set_method(true);
        assert!(form.secret.is_empty());
        assert!(form.take_login().is_err());
        form.path = Some("example".into());
        form.edit(None, "y");
        let first = form.take_login().unwrap();
        assert!(
            matches!(first.credentials, Credentials::PrivateKey { passphrase, .. } if passphrase.as_str() == "y")
        );
        let retry = form.take_login().unwrap();
        assert_eq!(retry.username, first.username);
        assert!(
            matches!(retry.credentials, Credentials::PrivateKey { path, passphrase } if path == std::path::Path::new("example") && passphrase.is_empty())
        );
    }
}
