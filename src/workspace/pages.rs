use super::*;
use gpui::{PromptButton, PromptLevel};

fn needs_confirmation(policy: ExitPolicy, active: bool) -> bool {
    match policy {
        ExitPolicy::Always => true,
        ExitPolicy::Active => active,
        ExitPolicy::Never => false,
    }
}

impl Workspace {
    pub(super) fn has_remote_work(&self, cx: &gpui::App) -> bool {
        self.tabs.iter().flat_map(|tab| &tab.panes).any(|pane| {
            pane.read(cx)
                .remote
                .as_ref()
                .is_some_and(|remote| !remote.ended() || remote.transfers.is_running())
        })
    }

    // Native close requests, the Linux title bar and the last-tab action
    // must all see the original panes until the user accepts.
    pub(super) fn allow_exit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.confirming_exit {
            return false;
        }
        let active = self.has_remote_work(cx);
        if !needs_confirmation(preferences::current().exit, active) {
            self.save_session(cx);
            return true;
        }
        let detail = if active {
            tr(
                "退出将断开 SSH 连接并停止未完成的文件传输。",
                "Quitting will disconnect SSH sessions and stop unfinished transfers.",
            )
        } else {
            tr(
                "所有标签页和本地终端都将关闭。",
                "All tabs and local terminals will close.",
            )
        };
        self.confirming_exit = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            tr("退出 TEM？", "Quit TEM?"),
            Some(detail),
            &[
                PromptButton::Cancel(tr("取消", "Cancel").into()),
                PromptButton::Ok(tr("退出", "Quit").into()),
            ],
            cx,
        );
        cx.spawn_in(window, async move |owner, cx| {
            let quit = matches!(answer.await, Ok(1));
            let _ = cx.update(|window, cx| {
                let _ = owner.update(cx, |ws, cx| {
                    ws.confirming_exit = false;
                    if quit {
                        ws.save_session(cx);
                    }
                });
                if quit {
                    window.remove_window();
                }
            });
        })
        .detach();
        false
    }

    pub(crate) fn request_exit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.allow_exit(window, cx) {
            window.remove_window();
        }
    }
}

impl Tem {
    fn navigate(&self, action: Action, window: &Window, cx: &mut Context<Self>) {
        let Some(owner) = self.workspace.clone() else {
            return;
        };
        // The workspace reads the current pane when checking focus and modals.
        window.defer(cx, move |w, cx| {
            let _ = owner.update(cx, |ws, cx| ws.act(action, w, cx));
        });
    }

    pub(crate) fn open_settings(&self, w: &Window, cx: &mut Context<Self>) {
        self.navigate(Action::Settings, w, cx);
    }

    pub(crate) fn show_files(&self, w: &Window, cx: &mut Context<Self>) {
        self.navigate(Action::Files, w, cx);
    }

    pub(crate) fn show_bookmarks(&self, w: &Window, cx: &mut Context<Self>) {
        self.navigate(Action::Bookmarks, w, cx);
    }

    pub(crate) fn new_connection(&self, w: &Window, cx: &mut Context<Self>) {
        self.navigate(Action::Connect, w, cx);
    }

    pub(crate) fn focus_terminal(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.remote.is_none() && !matches!(self.page, Page::Terminal) {
            self.navigate(Action::Terminal, w, cx);
        } else if self.sidebar_open() {
            self.toggle_sidebar(w, cx);
        } else {
            w.focus(&self.focus, cx);
        }
    }

    pub(crate) fn welcome(&self, cx: &Context<Self>) -> Div {
        let link = |glyph, label: &'static str, keys: &'static str| {
            div()
                .id(label)
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .text_color(rgb(0x75beff))
                .hover(|s| s.bg(rgb(0x2b2d2e)))
                .child(icon(glyph, 17., 0x75beff))
                .child(div().flex_1().child(label))
                .child(div().text_color(rgb(MUTED)).text_size(px(12.)).child(keys))
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px_4()
            .text_color(rgb(FOREGROUND))
            .text_size(px(14.))
            .child(
                div()
                    .w_full()
                    .max_w(px(390.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_size(px(36.)).pl_2().child("TEM"))
                    .child(
                        div()
                            .px_2()
                            .mb_4()
                            .text_color(rgb(MUTED))
                            .child(tr("开始", "Start")),
                    )
                    .child(
                        link(
                            Icon::Terminal,
                            tr("新建本地终端", "New Local Terminal"),
                            "Ctrl+Shift+T",
                        )
                        .on_click(cx.listener(|tem, _, w, cx| tem.navigate(Action::New, w, cx))),
                    )
                    .child(
                        link(
                            Icon::Host,
                            tr("连接到 SSH 主机", "Connect to SSH Host"),
                            "Ctrl+Shift+H",
                        )
                        .on_click(cx.listener(|tem, _, w, cx| tem.focus_ssh_address(w, cx))),
                    )
                    .child(
                        link(
                            Icon::Bookmark,
                            tr("主机书签", "Host Bookmarks"),
                            "Ctrl+Shift+B",
                        )
                        .on_click(cx.listener(|tem, _, w, cx| tem.open_bookmarks(w, cx))),
                    )
                    .child(
                        link(Icon::Settings, tr("设置", "Settings"), "Ctrl+,")
                            .on_click(cx.listener(|tem, _, w, cx| tem.open_settings(w, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_exit_for_the_selected_policy() {
        for active in [false, true] {
            assert!(needs_confirmation(ExitPolicy::Always, active));
            assert!(!needs_confirmation(ExitPolicy::Never, active));
            assert_eq!(needs_confirmation(ExitPolicy::Active, active), active);
        }
    }
}
