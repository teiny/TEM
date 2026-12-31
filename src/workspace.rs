//! Tabs share window chrome, but each pane owns a complete terminal session.
mod address;
#[cfg(all(test, windows))]
pub(crate) mod desktop_test;
mod pages;
mod panes;
pub(crate) mod session;
mod split;

pub(crate) use address::AddressConnection;

use crate::appearance::{px, rgb};
use crate::{
    Page, Tem,
    bookmarks::{Bookmark, LoginMode},
    explorer::{Hint, Icon, Layout, icon},
    frame::{ACCENT, BORDER, CHROME, FOREGROUND, MUTED},
    host_dialog::ShellPlacement,
    i18n::tr,
    preferences::{self, ExitPolicy, LastTab, Startup},
    remote::ShellConnection,
    screen::BACKGROUND,
    settings::SettingsPage,
};
use gpui::{Context, Div, Entity, KeyDownEvent, Pixels, Point, Window, div, prelude::*};
use split::{Axis, Divider, Tree};

const MAX_PANES: usize = 8;

struct Tab {
    panes: Vec<Entity<Tem>>,
    focused: usize,
    tree: Tree,
}

impl Tab {
    fn new(pane: Entity<Tem>) -> Self {
        Self {
            panes: vec![pane],
            focused: 0,
            tree: Tree::default(),
        }
    }

    fn current(&self) -> &Entity<Tem> {
        &self.panes[self.focused]
    }

    fn label(&self, index: usize, pane: &Tem) -> String {
        match &pane.remote {
            Some(remote) => remote.title(),
            None if matches!(pane.page, Page::Settings(_)) => tr("设置", "Settings").to_owned(),
            None if matches!(pane.page, Page::Welcome) => tr("欢迎", "Welcome").to_owned(),
            None if self.panes.len() > 1 => tr(
                format!("终端组 {}", index + 1),
                format!("Terminal Group {}", index + 1),
            ),
            None => format!("{} {}", pane.shell_name, index + 1),
        }
    }

    fn split(&mut self, axis: Axis, pane: Entity<Tem>) {
        self.tree.split(self.focused, axis);
        self.focused += 1;
        self.panes.insert(self.focused, pane);
    }

    fn close(&mut self, index: usize) {
        self.tree.close(index);
        self.panes.remove(index);
        if index < self.focused || self.focused == self.panes.len() {
            self.focused -= 1;
        }
    }
}

pub(crate) struct Workspace {
    tabs: Vec<Tab>,
    active: usize,
    drag: Option<(Divider, Point<Pixels>)>,
    confirming_exit: bool,
    previous: Option<gpui::WeakEntity<Tem>>,
}

#[derive(Clone, Copy)]
enum Action {
    New,
    Settings,
    Terminal,
    Bookmarks,
    Files,
    Connect,
    Select(usize),
    CloseTab(usize),
    Split(Axis),
    Focus(usize),
    ClosePane(usize),
}

impl Workspace {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::appearance::apply(window, cx);
        cx.observe_window_appearance(window, |_, window, cx| {
            window.refresh();
            cx.notify();
        })
        .detach();
        let owner = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            owner
                .update(cx, |ws, cx| ws.allow_exit(w, cx))
                .unwrap_or(true)
        });
        let settings = preferences::current();
        if settings.restore_session
            && let Some(snapshot) = settings.session.filter(|s| s.valid())
        {
            return Self::restore(snapshot, window, cx);
        }
        let startup = settings.startup;
        let page = if startup == Startup::Welcome {
            Page::Welcome
        } else {
            Page::Terminal
        };
        let first = Self::pane(page, window, cx);
        if startup == Startup::Bookmarks {
            first.update(cx, |tem, cx| tem.open_bookmarks(window, cx));
        }
        Self {
            tabs: vec![Tab::new(first)],
            active: 0,
            drag: None,
            confirming_exit: false,
            previous: None,
        }
    }

    fn pane(page: Page, window: &mut Window, cx: &mut Context<Self>) -> Entity<Tem> {
        let parent = cx.weak_entity();
        cx.new(|cx| {
            let mut pane = Tem::new(page, window, cx);
            pane.workspace = Some(parent);
            pane
        })
    }

    pub(crate) fn open_bookmark(
        &mut self,
        bookmark: Bookmark,
        mode: LoginMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.confirming_exit {
            self.tabs[self.active].current().update(cx, |pane, cx| {
                let placement = ShellPlacement::Tab {
                    show_bookmarks: true,
                };
                pane.connect_bookmark(bookmark, mode, placement, window, cx);
            });
        }
    }

    pub(crate) fn show_connected_tab(
        &mut self,
        source: gpui::EntityId,
        connection: ShellConnection,
        show_bookmarks: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.tabs[self.active].current();
        if current.entity_id() != source {
            return;
        }
        #[cfg(all(test, windows))]
        let root = current.read(cx).bookmark_test_root.clone();
        let next = self.tabs.len();
        self.act(Action::New, window, cx);
        if let Some(tab) = self.tabs.get(next) {
            tab.current().update(cx, |pane, cx| {
                #[cfg(all(test, windows))]
                {
                    pane.bookmark_test_root = root;
                }
                if show_bookmarks && Layout::can_dock(window.viewport_size().width) {
                    pane.open_bookmarks(window, cx);
                }
                pane.attach_shell(connection, true, cx);
                window.focus(&pane.focus, cx);
            });
        }
    }

    fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        let previous_pane = tab.current().entity_id();
        let old = tab.current().read(cx);
        if self.confirming_exit || old.dialog_open() || !old.composition.text.is_empty() {
            return;
        }
        self.drag = None;
        let action = match action {
            Action::ClosePane(0) if tab.panes.len() == 1 => Action::CloseTab(self.active),
            action => action,
        };
        match action {
            Action::Split(axis)
                if tab.panes.len() < MAX_PANES && matches!(old.page, Page::Terminal) =>
            {
                tab.split(axis, Self::pane(Page::Terminal, window, cx));
            }
            Action::Focus(index) if index < tab.panes.len() => tab.focused = index,
            Action::ClosePane(index) if index < tab.panes.len() => tab.close(index),
            Action::New => {
                self.tabs
                    .push(Tab::new(Self::pane(Page::Terminal, window, cx)));
                self.active = self.tabs.len() - 1;
            }
            Action::Settings => {
                if !matches!(old.page, Page::Settings(_)) {
                    self.previous = Some(tab.current().downgrade());
                }
                self.active = if let Some(i) = self
                    .tabs
                    .iter()
                    .position(|tab| matches!(tab.current().read(cx).page, Page::Settings(_)))
                {
                    i
                } else {
                    let page = cx.new(|cx| SettingsPage::new(window, cx));
                    self.tabs
                        .push(Tab::new(Self::pane(Page::Settings(page), window, cx)));
                    self.tabs.len() - 1
                };
            }
            Action::Terminal | Action::Bookmarks | Action::Files | Action::Connect => {
                let index = self
                    .previous_tab()
                    .filter(|&i| {
                        !matches!(self.tabs[i].current().read(cx).page, Page::Settings(_))
                            && (!matches!(action, Action::Terminal)
                                || matches!(self.tabs[i].current().read(cx).page, Page::Terminal))
                    })
                    .or_else(|| {
                        self.tabs
                            .iter()
                            .rposition(|tab| match tab.current().read(cx).page {
                                Page::Terminal => true,
                                Page::Welcome => matches!(action, Action::Connect),
                                Page::Settings(_) => false,
                            })
                    });
                if index.is_none() && matches!(action, Action::Connect) {
                    let bar = self.tabs[self.active]
                        .current()
                        .read(cx)
                        .address_bar
                        .clone();
                    bar.update(cx, |bar, cx| bar.focus(window, cx));
                    return;
                }
                self.act(index.map_or(Action::New, Action::Select), window, cx);
                self.tabs[self.active]
                    .current()
                    .update(cx, |tem, cx| match action {
                        Action::Bookmarks if tem.bookmarks.is_none() => {
                            tem.open_bookmarks(window, cx)
                        }
                        Action::Files if !tem.files_open => tem.toggle_files(window, cx),
                        Action::Connect => tem.focus_ssh_address(window, cx),
                        _ => {}
                    });
                return;
            }
            Action::Select(index) if index < self.tabs.len() => {
                if index != self.active
                    && matches!(self.tabs[index].current().read(cx).page, Page::Settings(_))
                {
                    self.previous = Some(self.tabs[self.active].current().downgrade());
                }
                self.active = index;
            }
            Action::CloseTab(index) if index < self.tabs.len() => {
                if self.tabs.len() == 1 {
                    let replacement = match preferences::current().last_tab {
                        LastTab::Terminal => Page::Terminal,
                        LastTab::Welcome => Page::Welcome,
                        LastTab::Quit => {
                            self.request_exit(window, cx);
                            return;
                        }
                    };
                    self.tabs[0] = Tab::new(Self::pane(replacement, window, cx));
                } else {
                    let restore = index == self.active && matches!(old.page, Page::Settings(_));
                    self.tabs.remove(index);
                    if index < self.active || self.active == self.tabs.len() {
                        self.active -= 1;
                    }
                    if restore && let Some(i) = self.previous_tab() {
                        self.active = i;
                    }
                }
            }
            _ => return,
        }
        let target = self.tabs[self.active].current();
        if target.entity_id() != previous_pane && target.read(cx).files_open {
            target.update(cx, |tem, cx| tem.files_activated(cx));
        }
        let pane = target.read(cx);
        if let Page::Settings(page) = &pane.page {
            page.clone().update(cx, |page, cx| page.focus(window, cx));
            cx.notify();
            return;
        }
        let focus = pane
            .find
            .as_ref()
            .map_or(&pane.focus, |bar| &bar.read(cx).focus)
            .clone();
        window.focus(&focus, cx);
        Self::resume(target, window, cx);
        window.notify_text_input_changed(&focus);
        window.invalidate_character_coordinates();
        cx.notify();
    }

    fn previous_tab(&self) -> Option<usize> {
        let pane = self.previous.as_ref()?.upgrade()?;
        self.tabs.iter().position(|tab| tab.panes.contains(&pane))
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        crate::bookmarks::vault::activity(cx);
        let key = &event.keystroke;
        let mods = key.modifiers;
        let tab = &self.tabs[self.active];
        if key.key == "l"
            && !mods.shift
            && ((mods.control && mods.alt && !mods.platform)
                || (cfg!(target_os = "macos") && mods.platform && !mods.control && !mods.alt))
        {
            if !event.is_held {
                if matches!(tab.current().read(cx).page, Page::Settings(_)) {
                    self.act(Action::Connect, window, cx);
                } else {
                    let bar = tab.current().read(cx).address_bar.clone();
                    bar.update(cx, |bar, cx| bar.focus(window, cx));
                }
            }
            cx.stop_propagation();
            return;
        }
        if key.key == "escape"
            && mods == Default::default()
            && let Page::Settings(page) = &tab.current().read(cx).page
            && !tab.current().read(cx).dialog_open()
            && !tab
                .current()
                .read(cx)
                .address_bar
                .read(cx)
                .is_focused(window)
            && !page.read(cx).should_handle_escape()
        {
            if !event.is_held {
                self.act(Action::CloseTab(self.active), window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if !mods.control || mods.platform {
            return;
        }
        let action = match (key.key.as_str(), mods.shift, mods.alt) {
            // Some input methods consume Ctrl+, before GPUI receives it.
            // Windows can report Shift+comma as '<' with Shift cleared.
            ("," | "comma" | "，" | "<", _, false) => Action::Settings,
            ("e", true, false) if matches!(tab.current().read(cx).page, Page::Settings(_)) => {
                Action::Files
            }
            ("b", true, false) if matches!(tab.current().read(cx).page, Page::Settings(_)) => {
                Action::Bookmarks
            }
            ("h", true, false) if matches!(tab.current().read(cx).page, Page::Settings(_)) => {
                Action::Connect
            }
            ("t", true, false) => Action::New,
            ("w", true, false) => Action::ClosePane(tab.focused),
            ("d", true, false) => Action::Split(Axis::Right),
            ("s", true, false) => Action::Split(Axis::Down),
            ("left" | "right", false, true) if tab.panes.len() > 1 => {
                let n = tab.panes.len();
                Action::Focus((tab.focused + if key.key == "left" { n - 1 } else { 1 }) % n)
            }
            ("tab", previous, false) => {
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::appearance::apply(window, cx);
        div()
            .capture_any_mouse_down(|_, _, cx| crate::bookmarks::vault::activity(cx))
            .on_scroll(|_, _, cx| crate::bookmarks::vault::activity(cx))
            .size_full()
            .capture_key_down(cx.listener(Self::key_down))
            .relative()
            .child(self.tabs[self.active].current().clone())
            .when(self.tabs[self.active].panes.len() > 1, |d| {
                d.child(self.drag_listener(cx))
            })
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
        for (index, group) in ws.tabs.iter().enumerate() {
            let selected = index == ws.active;
            let tab = if selected {
                self
            } else {
                group.current().read(cx)
            };
            let count = group.panes.len();
            let label = group.label(index, tab);
            let title = if count > 1 {
                tr(
                    format!("{label} · {count} 个窗格"),
                    format!("{label} · {count} panes"),
                )
            } else {
                label.clone()
            };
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
                        } else if matches!(tab.page, Page::Settings(_)) {
                            Icon::Settings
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
                    .when(count > 1, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(17.))
                                .rounded_full()
                                .bg(rgb(if selected { 0x37373d } else { 0x303030 }))
                                .text_size(px(11.))
                                .text_color(rgb(FOREGROUND))
                                .child(count.to_string()),
                        )
                    })
                    .child(
                        div()
                            .id("close-tab")
                            .flex_none()
                            .p_1()
                            .rounded_sm()
                            .hover(|s| s.bg(rgb(0x444444)))
                            .tooltip(move |_, cx| {
                                let label = if count > 1 {
                                    tr("关闭标签及所有窗格", "Close Tab and All Panes")
                                } else {
                                    tr("关闭标签", "Close Tab")
                                };
                                cx.new(|_| Hint(label.into())).into()
                            })
                            .on_click(click(Action::CloseTab(index)))
                            .child(icon(Icon::Close, 13., FOREGROUND)),
                    ),
            );
        }
        strip = strip
            .child(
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
                                crate::i18n::tr(
                                    "新建终端  Ctrl+Shift+T",
                                    "New Terminal  Ctrl+Shift+T",
                                )
                                .into(),
                            )
                        })
                        .into()
                    })
                    .on_click(click(Action::New))
                    .child("+"),
            )
            .child(div().flex_1().min_w_0());
        let enabled = ws.tabs[ws.active].panes.len() < MAX_PANES;
        for (axis, glyph, title) in [
            (
                Axis::Right,
                Icon::SplitRight,
                tr("向右拆分  Ctrl+Shift+D", "Split Right  Ctrl+Shift+D"),
            ),
            (
                Axis::Down,
                Icon::SplitDown,
                tr("向下拆分  Ctrl+Shift+S", "Split Down  Ctrl+Shift+S"),
            ),
        ] {
            if !matches!(self.page, Page::Terminal) {
                break;
            }
            let hint = if enabled {
                title
            } else {
                tr("每个标签最多 8 个窗格", "Up to 8 panes per tab")
            };
            strip = strip.child(
                div()
                    .id(title)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(30.))
                    .tooltip(move |_, cx| cx.new(|_| Hint(hint.into())).into())
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(rgb(0x383838)))
                            .on_click(click(Action::Split(axis)))
                    })
                    .child(icon(
                        glyph,
                        17.,
                        if enabled { FOREGROUND } else { 0x555555 },
                    )),
            );
        }
        strip
    }
}
