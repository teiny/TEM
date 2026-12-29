//! Per-pane SSH address bar. The terminal and address editor have separate
//! focus handles and input handlers so a pasted URI can never reach the PTY.
use super::*;
use crate::{
    bookmarks::{Bookmark, JumpBookmark},
    preferences::network,
};
use gpui::{Entity, FocusHandle, WeakEntity};

mod editor;
mod uri;

const SHORTCUT: &str = if cfg!(target_os = "macos") {
    "⌘L"
} else {
    "Ctrl+Alt+L"
};

pub(super) fn visible(window: &Window, tem: &Tem) -> bool {
    height(window) > px(0.)
        && window.viewport_size().width >= px(360.)
        && !matches!(tem.page, Page::Settings(_))
}

pub(crate) struct AddressBar {
    owner: WeakEntity<Tem>,
    pub(super) focus: FocusHandle,
    previous: Option<FocusHandle>,
    field: editor::Field,
    bookmark_selected: bool,
    error: Option<&'static str>,
}

fn active_target(tem: &Tem) -> Option<Bookmark> {
    let target = &tem.remote.as_ref()?.target;
    Some(target.bookmark().unwrap_or_else(|| Bookmark {
        name: target.address.clone(),
        username: target.username.clone(),
        address: target.address.clone(),
        directory: target.directory.clone(),
        key_path: target.key_path.clone(),
        jump: target.via.as_ref().map(|hop| JumpBookmark {
            address: hop.address.clone(),
            username: hop.username.clone(),
            key_path: hop.key_path.clone(),
        }),
        ..Default::default()
    }))
}

impl AddressBar {
    pub(crate) fn new(cx: &mut Context<Tem>) -> Entity<Self> {
        let owner = cx.weak_entity();
        cx.new(|cx| Self {
            owner,
            focus: cx.focus_handle(),
            previous: None,
            field: Default::default(),
            bookmark_selected: false,
            error: None,
        })
    }

    pub(crate) fn focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let tem = owner.read(cx);
        if !visible(w, tem)
            || tem.dialog_open()
            || !tem.composition.text.is_empty()
            || self.field.marked.is_some()
        {
            return;
        }
        if !self.focus.is_focused(w) {
            self.previous = w.focused(cx);
            // Hidden hosts stay hidden even when the field receives focus.
            let value = tem
                .remote
                .as_ref()
                .filter(|_| !network::current().hide_address)
                .map(|r| uri::display(&r.target.username, &r.target.address, false))
                .unwrap_or_default();
            self.field = editor::Field::new(value);
            self.error = None;
            w.focus(&self.focus, cx);
        }
        self.bookmark_selected = false;
        self.field.select_all();
        w.notify_text_input_changed(&self.focus);
        w.invalidate_character_coordinates();
        cx.notify();
    }

    pub(super) fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.focus.is_focused(w) {
            if let Some(previous) = self.previous.take() {
                w.focus(&previous, cx);
            } else if let Some(owner) = self.owner.upgrade() {
                let focus = owner.read(cx).focus.clone();
                w.focus(&focus, cx);
            }
        }
        self.field = Default::default();
        self.bookmark_selected = false;
        self.error = None;
        cx.notify();
    }

    fn submit(&mut self, save: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let tem = owner.read(cx);
        if tem.dialog_open() || !tem.composition.text.is_empty() || self.field.marked.is_some() {
            return;
        }
        let current = active_target(tem);
        let target = if self.focus.is_focused(w) {
            uri::parse(&self.field.text).map(|input| {
                current
                    .filter(|target| {
                        target.username == input.username && target.address == input.address
                    })
                    .unwrap_or(input)
            })
        } else {
            current
        };
        let Some(target) = target else {
            if !self.focus.is_focused(w) {
                self.focus(w, cx);
            }
            self.bookmark_selected = false;
            if self.error.is_none() {
                self.error = Some(tr(
                    "地址无效，请输入 ssh://用户@主机:端口",
                    "Enter ssh://user@host:port",
                ));
            }
            cx.notify();
            return;
        };
        self.dismiss(w, cx);
        owner.update(cx, |tem, cx| tem.open_ssh_uri(target, save, w, cx));
    }
}

impl Render for AddressBar {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(w);
        let owner = self.owner.upgrade();
        let parent = owner.as_ref().map(|owner| owner.read(cx));
        let enabled =
            parent.is_some_and(|tem| !tem.dialog_open() && tem.composition.text.is_empty());
        let target = parent
            .and_then(|tem| tem.remote.as_ref())
            .map(|r| &r.target);
        if !focused {
            self.previous = None;
            self.error = None;
            self.bookmark_selected = false;
            self.field = Default::default();
        }
        let warning = self.error;
        let accent = if warning.is_some() {
            0xf48771
        } else if focused {
            ACCENT
        } else {
            0x414141
        };
        let placeholder = target
            .map(|t| uri::display(&t.username, &t.address, network::current().hide_address))
            .unwrap_or_else(|| "ssh://user@host:port".into());
        let hint = warning.unwrap_or_else(|| {
            tr(
                "输入 SSH 地址，按 Enter 连接，按 Tab 选中书签按钮",
                "Enter an SSH address. Enter to connect, Tab to select Bookmark",
            )
        });
        div()
            .id("ssh-address")
            .size_full()
            .flex()
            .items_center()
            .gap_1()
            .pl_2()
            .pr_1()
            .track_focus(&self.focus)
            // The editor explicitly takes focus. GPUI's default mouse focus on
            // the surrounding div would turn a bookmark click into a blank edit.
            .capture_any_mouse_down(|_, w, _| w.prevent_default())
            .rounded(px(5.))
            .bg(rgb(0x252525))
            .border_1()
            .border_color(rgb(accent))
            .when(enabled && !focused, |d| {
                d.hover(|s| s.bg(rgb(0x303030)).border_color(rgb(0x606060)))
            })
            .when(!enabled, |d| d.opacity(0.6))
            .on_key_down(cx.listener(Self::key_down))
            .when(focused, |d| {
                d.on_mouse_down_out(cx.listener(|bar, _, w, cx| {
                    if bar.focus.is_focused(w) {
                        bar.dismiss(w, cx);
                    }
                }))
            })
            .child(
                div()
                    .id("edit-ssh")
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(enabled, |d| {
                        d.cursor_text()
                            .tooltip(move |_, cx| cx.new(|_| Hint(hint.into())).into())
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                            .on_mouse_move(cx.listener(Self::mouse_move))
                    })
                    .child(icon(
                        Icon::Host,
                        15.,
                        if focused { 0x75beff } else { MUTED },
                    ))
                    .when(focused, |d| d.child(self.input(cx)))
                    .when(!focused, |d| {
                        d.child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_ellipsis_middle()
                                .text_color(rgb(if target.is_some() { FOREGROUND } else { MUTED }))
                                .child(placeholder),
                        )
                    })
                    .when(
                        !focused && target.is_none() && w.viewport_size().width >= px(680.),
                        |d| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED))
                                    .child(SHORTCUT),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .id("bookmark-ssh")
                    .flex_none()
                    .size(px(20.))
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(self.bookmark_selected, |d| {
                        d.bg(rgb(0x264f78)).border_1().border_color(rgb(ACCENT))
                    })
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(rgb(0x414141)))
                            .tooltip(|_, cx| {
                                cx.new(|_| {
                                    Hint(
                                        tr("新建或编辑 SSH 书签", "Create or Edit SSH Bookmark")
                                            .into(),
                                    )
                                })
                                .into()
                            })
                            .on_click(cx.listener(|bar, _, w, cx| bar.submit(true, w, cx)))
                    })
                    .child(icon(
                        Icon::Bookmark,
                        15.,
                        if target.is_some_and(|t| t.bookmarked) && !focused {
                            0x75beff
                        } else {
                            FOREGROUND
                        },
                    )),
            )
    }
}
