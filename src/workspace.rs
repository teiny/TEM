//! Switch the rendered view, never the input/output channels of a session.
#[cfg(all(test, windows))]
pub(crate) mod desktop_test;

use crate::{
    SHELL, Tem,
    explorer::{Hint, Icon, icon},
    frame::{ACCENT, BORDER, CHROME, FOREGROUND, MUTED},
    screen::BACKGROUND,
};
use gpui::{Context, Div, Entity, KeyDownEvent, Window, div, prelude::*, px, rgb};

pub(crate) struct Workspace {
    tabs: Vec<Entity<Tem>>,
    active: usize,
}

#[derive(Clone, Copy)]
enum Action {
    New,
    Select(usize),
    Close(usize),
}

impl Workspace {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            tabs: vec![Self::tab(window, cx)],
            active: 0,
        }
    }

    fn tab(window: &mut Window, cx: &mut Context<Self>) -> Entity<Tem> {
        let parent = cx.weak_entity();
        cx.new(|cx| {
            let mut tab = Tem::new(window, cx);
            tab.workspace = Some(parent);
            tab
        })
    }

    fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.tabs[self.active].read(cx);
        if old.host_dialog.is_some() || old.bookmarks.is_some() || !old.composition.text.is_empty()
        {
            return;
        }
        match action {
            Action::New => {
                self.tabs.push(Self::tab(window, cx));
                self.active = self.tabs.len() - 1;
            }
            Action::Select(index) if index < self.tabs.len() => self.active = index,
            Action::Close(index) if index < self.tabs.len() => {
                if self.tabs.len() == 1 {
                    window.remove_window();
                    return;
                }
                self.tabs.remove(index);
                if index < self.active || self.active == self.tabs.len() {
                    self.active -= 1;
                }
            }
            _ => return,
        }
        let tab = self.tabs[self.active].read(cx);
        let focus = tab
            .find
            .as_ref()
            .map_or(&tab.focus, |bar| &bar.read(cx).focus)
            .clone();
        window.focus(&focus, cx);
        window.notify_text_input_changed(&focus);
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let mods = key.modifiers;
        if !mods.control || mods.alt || mods.platform {
            return;
        }
        let action = match (key.key.as_str(), mods.shift) {
            ("t", true) => Action::New,
            ("w", true) => Action::Close(self.active),
            ("tab", previous) => {
                let n = self.tabs.len();
                Action::Select((self.active + if previous { n - 1 } else { 1 }) % n)
            }
            _ => return,
        };
        if !event.is_held {
            self.act(action, window, cx);
        }
        cx.stop_propagation();
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .capture_key_down(cx.listener(Self::key_down))
            .child(self.tabs[self.active].clone())
    }
}

impl Tem {
    pub(crate) fn tab_strip(&self, cx: &Context<Self>) -> Div {
        let Some(workspace) = self.workspace.as_ref().and_then(|w| w.upgrade()) else {
            return self.terminal_tab();
        };
        let ws = workspace.read(cx);
        let click = |action| {
            let owner = workspace.downgrade();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| {
                let _ = owner.update(cx, |ws, cx| ws.act(action, window, cx));
                cx.stop_propagation();
            }
        };
        let mut strip = div()
            .flex()
            .flex_none()
            .h(px(crate::explorer::TAB))
            .bg(rgb(CHROME))
            .text_size(px(12.))
            .overflow_hidden();
        for (index, entity) in ws.tabs.iter().enumerate() {
            let selected = index == ws.active;
            let tab = if selected { self } else { entity.read(cx) };
            let label = match &tab.remote {
                Some(r) => format!("{}@{}", r.target.username, r.target.address),
                None => format!("{SHELL} {}", index + 1),
            };
            let title = label.clone();
            strip = strip.child(
                div()
                    .id(("tab", index))
                    .flex()
                    .items_center()
                    .min_w_0()
                    .max_w(px(220.))
                    .flex_1()
                    .pl_2()
                    .pr_1()
                    .gap_1()
                    .border_r_1()
                    .border_color(rgb(BORDER))
                    .border_t_1()
                    .bg(rgb(if selected { BACKGROUND } else { CHROME }))
                    .when(selected, |d| d.border_color(rgb(ACCENT)))
                    .text_color(rgb(if selected { FOREGROUND } else { MUTED }))
                    .when(!selected, |d| d.hover(|s| s.bg(rgb(0x292929))))
                    .cursor_pointer()
                    .on_click(click(Action::Select(index)))
                    .tooltip(move |_, cx| cx.new(|_| Hint(title.clone())).into())
                    .child(icon(
                        if tab.remote.is_some() {
                            Icon::Host
                        } else {
                            Icon::Terminal
                        },
                        15.,
                        0x75beff,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .child(label),
                    )
                    .child(
                        div()
                            .id("close-tab")
                            .flex_none()
                            .p_1()
                            .rounded_sm()
                            .hover(|s| s.bg(rgb(0x444444)))
                            .on_click(click(Action::Close(index)))
                            .child(icon(Icon::Close, 13., FOREGROUND)),
                    ),
            );
        }
        strip.child(
            div()
                .id("add-tab")
                .flex_none()
                .w(px(32.))
                .flex()
                .justify_center()
                .items_center()
                .cursor_pointer()
                .text_size(px(19.))
                .text_color(rgb(FOREGROUND))
                .hover(|s| s.bg(rgb(0x383838)))
                .tooltip(|_, cx| {
                    cx.new(|_| {
                        Hint(
                            crate::i18n::tr("新建终端  Ctrl+Shift+T", "New Terminal  Ctrl+Shift+T")
                                .into(),
                        )
                    })
                    .into()
                })
                .on_click(click(Action::New))
                .child("+"),
        )
    }
}
