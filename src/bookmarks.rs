//! Persistent SSH profiles. Credentials are handled only by the login screen.
mod archive;
mod backup;
#[cfg(all(test, windows))]
pub(crate) mod desktop_test;
mod editor;
mod exchange;
mod input;
mod panel;
mod store;
pub(crate) mod terminal;
mod tree;
pub(crate) mod vault;
pub(crate) mod vault_file;

use crate::appearance::{px, rgb};
use crate::{
    Tem,
    frame::{ACCENT, BORDER, CHROME, FOREGROUND, MUTED},
    i18n::tr,
    ssh::Endpoint,
};
use gpui::{
    Context, Div, Entity, FocusHandle, KeyDownEvent, PathPromptOptions, ScrollStrategy, Stateful,
    Task, UniformListScrollHandle, WeakEntity, Window, div, prelude::*, rgba, uniform_list,
};
use input::{Cursor, Field};
use std::collections::HashSet;
pub(crate) use store::{Book, Bookmark, JumpBookmark, local_key_path};
use tree::Row;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoginMode {
    Automatic,
    Manual,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Mode {
    List,
    Edit(Option<usize>),
    Group(Option<usize>),
    Remove(Row),
    Import,
    Vault(backup::Action),
}

pub(crate) struct BookmarkDialog {
    parent: WeakEntity<Tem>,
    focus: FocusHandle,
    book: Option<Book>,
    mode: Mode,
    query: String,
    results: Vec<Row>,
    selected: usize,
    closed: HashSet<String>,
    menu: Option<Row>,
    scroll: UniformListScrollHandle,
    draft: Bookmark,
    cursor: Cursor,
    picker: Option<Task<()>>,
    preview: Option<exchange::Preview>,
    error: Option<&'static str>,
    notice: Option<&'static str>,
    choosing_group: bool,
    parameters_open: bool,
    protected: backup::Form,
}

impl Tem {
    pub(crate) fn local_book(&self) -> anyhow::Result<Book> {
        #[cfg(all(test, windows))]
        if let Some(root) = &self.bookmark_test_root {
            return Book::open(root.join("bookmarks.json"));
        }
        Book::local()
    }

    pub(crate) fn draft_bookmark(
        &mut self,
        bookmark: Bookmark,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bookmarks.is_none() {
            self.open_bookmarks(window, cx);
        }
        if let Some(dialog) = self.bookmarks.clone() {
            // Editing also updates the parent pane's modal state.
            window.defer(cx, move |window, cx| {
                dialog.update(cx, |dialog, cx| {
                    if dialog.mode == Mode::List
                        && let Some(book) = &dialog.book
                    {
                        // Reopening an unchanged profile must not create a second
                        // indistinguishable identity and disable URI auto-login.
                        let existing = book.items().iter().position(|item| *item == bookmark);
                        dialog.draft = bookmark;
                        dialog.mode(Mode::Edit(existing), cx);
                        dialog.focus_field(Field::Name);
                        window.focus(&dialog.focus, cx);
                    }
                });
            });
        }
    }

    pub(crate) fn open_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.page, crate::Page::Settings(_)) {
            return self.show_bookmarks(window, cx);
        }
        if self.dialog_open() || !self.composition.text.is_empty() {
            return;
        }
        if self.bookmarks.take().is_some() {
            window.focus(&self.focus, cx);
        } else {
            if self.files_open {
                self.toggle_files(window, cx);
            }
            let book = self.local_book();
            self.bookmarks = Some(BookmarkDialog::open(book, window, cx));
        }
        window.invalidate_character_coordinates();
        cx.notify();
    }
}

impl BookmarkDialog {
    fn open(
        book: anyhow::Result<Book>,
        window: &mut Window,
        cx: &mut Context<Tem>,
    ) -> Entity<Self> {
        let parent = cx.weak_entity();
        cx.new(|cx| {
            Self::observe_restores(cx);
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            let mut dialog = Self {
                parent,
                focus,
                book: book.ok(),
                results: Vec::new(),
                query: String::new(),
                selected: 0,
                closed: Default::default(),
                menu: None,
                scroll: Default::default(),
                mode: Mode::List,
                draft: Bookmark::default(),
                cursor: Cursor::default(),
                picker: None,
                preview: None,
                error: None,
                notice: None,
                choosing_group: false,
                parameters_open: false,
                protected: Default::default(),
            };
            dialog.filter();
            dialog
        })
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.parent.update(cx, |tem, cx| {
            tem.bookmark_modal = false;
            tem.bookmarks = None;
            window.focus(&tem.focus, cx);
            cx.notify();
        });
    }

    fn activate(&mut self, row: Row, mode: LoginMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::List {
            return;
        }
        let Some(pos) = self.results.iter().position(|r| *r == row) else {
            return;
        };
        self.selected = pos;
        self.menu = None;
        let Some(book) = self.book.as_ref() else {
            return;
        };
        match row {
            Row::Group(i) => {
                let path = book.groups()[i].clone();
                if !self.query.is_empty() {
                    self.query.clear();
                    self.focus_field(Field::Query);
                    self.reveal(&path);
                } else if !self.closed.remove(&path) {
                    self.closed.insert(path);
                }
                self.filter();
                self.select(row);
                window.focus(&self.focus, cx);
                cx.notify();
            }
            Row::Host(i) => {
                let item = book.items()[i].clone();
                let Some(parent) = self.parent.upgrade() else {
                    return;
                };
                let tem = parent.read(cx);
                if tem.dialog_open() || !tem.composition.text.is_empty() {
                    return;
                }
                if let Some(workspace) = tem.workspace.as_ref().and_then(|ws| ws.upgrade()) {
                    workspace.update(cx, |ws, cx| ws.open_bookmark(item, mode, window, cx));
                } else {
                    self.close(window, cx);
                    parent.update(cx, |tem, cx| {
                        tem.connect_bookmark(
                            item,
                            mode,
                            crate::host_dialog::ShellPlacement::Pane,
                            window,
                            cx,
                        )
                    });
                }
            }
        }
    }

    fn reveal(&mut self, mut path: &str) {
        while !path.is_empty() {
            self.closed.remove(path);
            path = tree::parent(path);
        }
    }
    fn select(&mut self, row: Row) {
        if let Some(i) = self.results.iter().position(|r| *r == row) {
            self.selected = i;
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    fn filter(&mut self) {
        self.menu = None;
        self.notice = None;
        if let Some(book) = &self.book {
            self.results = tree::rows(book, &self.query, &self.closed);
            self.selected = if self.query.trim().is_empty() {
                0
            } else {
                self.results
                    .iter()
                    .position(|row| matches!(row, Row::Host(_)))
                    .unwrap_or(0)
            };
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Top);
        }
    }

    fn mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.protected = Default::default();
        self.picker = None;
        self.menu = None;
        self.error = None;
        self.notice = None;
        self.mode = mode;
        self.choosing_group = false;
        self.parameters_open = false;
        let _ = self.parent.update(cx, |tem, cx| {
            tem.bookmark_modal = mode != Mode::List;
            cx.notify();
        });
        cx.notify();
    }

    fn list(&mut self, cx: &mut Context<Self>) {
        self.preview = None;
        self.mode(Mode::List, cx);
        self.focus_field(Field::Query);
        self.filter();
    }

    fn edit(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(book) = self.book.as_ref() else {
            return;
        };
        self.draft = match index {
            Some(i) => book.items()[i].clone(),
            None => Bookmark::default(),
        };
        self.mode(Mode::Edit(index), cx);
        self.focus_field(Field::Name);
    }

    fn edit_group(&mut self, index: Option<usize>, path: String, cx: &mut Context<Self>) {
        self.draft = Bookmark {
            group: path,
            ..Default::default()
        };
        self.mode(Mode::Group(index), cx);
        self.focus_field(Field::Group);
    }

    fn copy(&mut self, index: usize, cx: &mut Context<Self>) {
        self.edit(Some(index), cx);
        self.mode = Mode::Edit(None);
        self.draft.name.push_str(tr(" 副本", " Copy"));
        self.focus_field(Field::Name);
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(book) = self.book.as_mut() else {
            return;
        };
        let group = self.draft.group.trim().to_owned();
        self.draft.group = group.clone();
        let row = match self.mode {
            Mode::Edit(index) => {
                let error = if self.draft.name.trim().is_empty() {
                    Some(tr("请输入书签名称。", "Enter a bookmark name."))
                } else if Endpoint::parse(&self.draft.address).is_err() {
                    Some(tr(
                        "请检查主机名或 IP 和端口。",
                        "Check the hostname or IP and port.",
                    ))
                } else if self.draft.username.trim().is_empty() {
                    Some(tr("请输入用户名。", "Enter a username."))
                } else if self.draft.jump.as_ref().is_some_and(|j| {
                    j.username.trim().is_empty() || Endpoint::parse(&j.address).is_err()
                }) {
                    Some(tr(
                        "请填写跳板机地址和用户名。",
                        "Enter the jump host and username.",
                    ))
                } else if !self.draft.directory.is_empty() && !self.draft.directory.starts_with('/')
                {
                    Some(tr(
                        "远程目录须以 / 开头。",
                        "Start the remote folder with /.",
                    ))
                } else if book.save(index, self.draft.clone()).is_err() {
                    Some(tr(
                        "保存失败，请检查分组路径或重新打开书签。",
                        "Cannot save. Check the group path or reopen bookmarks.",
                    ))
                } else {
                    None
                };
                if let Some(error) = error {
                    self.error = Some(error);
                    cx.notify();
                    return;
                }
                Row::Host(index.unwrap_or(book.items().len() - 1))
            }
            Mode::Group(index) => {
                let saved = match index {
                    Some(i) => book.rename_group(&book.groups()[i].clone(), &group),
                    None => book.add_group(&group),
                };
                if saved.is_err() {
                    self.error = Some(tr(
                        "请检查分组路径是否有效、重名或移动到了自身下级。",
                        "Check for invalid, duplicate or nested target paths.",
                    ));
                    cx.notify();
                    return;
                }
                Row::Group(book.groups().binary_search(&group).unwrap())
            }
            _ => return,
        };
        self.query.clear();
        self.reveal(&group);
        self.list(cx);
        self.select(row);
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let (Some(book), Mode::Remove(row)) = (&mut self.book, self.mode) else {
            return;
        };
        let result = match row {
            Row::Host(i) => book.remove(i),
            Row::Group(i) => book.remove_group(&book.groups()[i].clone()),
        };
        if result.is_ok() {
            self.list(cx);
        } else {
            self.error = Some(tr(
                "只能删除空组。若书签已更改，请重新打开面板。",
                "Only empty groups can be deleted. Reopen bookmarks if the file changed.",
            ));
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.cursor.marked.is_some() {
            cx.stop_propagation();
            return;
        }
        let key = event.keystroke.key.as_str();
        let selected = self.results.get(self.selected).copied();
        match (self.mode, key) {
            (Mode::List, "escape") if self.menu.is_some() => self.menu = None,
            (Mode::List, "escape") => self.close(window, cx),
            (Mode::Vault(_), _) if self.protected.busy => {}
            (_, "escape") => self.list(cx),
            (Mode::Vault(backup::Action::Restore), "enter") => {}
            (Mode::Vault(_), _) if !self.accepts_password() => {}
            (Mode::List, "up" | "down") if !self.results.is_empty() => {
                self.menu = None;
                self.selected = if key == "up" {
                    self.selected.saturating_sub(1)
                } else {
                    (self.selected + 1).min(self.results.len() - 1)
                };
                self.scroll
                    .scroll_to_item(self.selected, ScrollStrategy::Nearest);
            }
            (Mode::List, "enter") if !event.is_held => {
                if let Some(row) = selected {
                    self.activate(row, LoginMode::Automatic, window, cx);
                }
            }
            (Mode::List, "f2") if !event.is_held => {
                if let Some(row) = selected {
                    self.edit_row(row, cx);
                }
            }
            (Mode::Edit(_) | Mode::Group(_), "enter") if !event.is_held => self.save(cx),
            (Mode::Edit(_), "tab") => self.cycle(event.keystroke.modifiers.shift),
            (Mode::Vault(action), "enter") if !event.is_held => self.submit_protected(action, cx),
            (Mode::Vault(action), "tab") => self.vault_cycle(action),
            (Mode::Remove(_) | Mode::Import, _) => {}
            _ if !self.input_key(event, cx) => return,
            _ => {}
        }
        cx.stop_propagation();
        cx.notify();
    }
}
fn button(label: &'static str, primary: bool) -> Stateful<Div> {
    let (base, hover) = if primary {
        (ACCENT, 0x026ec1)
    } else {
        (0x353535, 0x474747)
    };
    colored_button(label, base, hover)
}

fn colored_button(label: &'static str, base: u32, hover: u32) -> Stateful<Div> {
    div()
        .id(label)
        .flex_none()
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded_sm()
        .bg(rgb(base))
        .hover(move |s| s.bg(rgb(hover)))
        .text_color(rgb(if base == 0x353535 { 0xf0f0f0 } else { 0xffffff }))
        .child(label)
}
