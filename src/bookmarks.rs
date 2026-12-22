//! Search and edit connection parameters without ever accepting a credential.
#[cfg(all(test, windows))]
pub(crate) mod desktop_test;
mod input;
mod store;

use crate::{
    Tem,
    frame::{ACCENT, BORDER, CHROME, FOREGROUND, MUTED},
    i18n::tr,
    ssh::Endpoint,
};
use gpui::{
    Context, Div, Entity, FocusHandle, KeyDownEvent, PathPromptOptions, ScrollStrategy, Stateful,
    Task, UniformListScrollHandle, WeakEntity, Window, div, prelude::*, px, rgb, rgba,
    uniform_list,
};
use input::{Cursor, Field};
use store::Book;
pub(crate) use store::Bookmark;

#[derive(PartialEq, Eq, Clone, Copy)]
enum Mode {
    List,
    Edit(Option<usize>),
    Remove(usize),
}

pub(crate) struct BookmarkDialog {
    parent: WeakEntity<Tem>,
    focus: FocusHandle,
    book: Option<Book>,
    mode: Mode,
    query: String,
    results: Vec<usize>,
    selected: usize,
    scroll: UniformListScrollHandle,
    draft: Bookmark,
    cursor: Cursor,
    picker: Option<Task<()>>,
    error: Option<&'static str>,
}

impl Tem {
    pub(crate) fn open_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bookmarks.is_some()
            || self.host_dialog.is_some()
            || self.remote.is_some()
            || !self.composition.text.is_empty()
        {
            return;
        }
        self.bookmarks = Some(BookmarkDialog::open(Book::local(), window, cx));
        cx.notify();
    }
}

fn empty() -> Bookmark {
    Bookmark {
        name: String::new(),
        address: String::new(),
        username: String::new(),
        key_path: None,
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
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            let book = book.ok();
            let results = book.as_ref().map(|b| b.search("")).unwrap_or_default();
            Self {
                parent,
                focus,
                book,
                results,
                query: String::new(),
                selected: 0,
                scroll: Default::default(),
                mode: Mode::List,
                draft: empty(),
                cursor: Cursor::default(),
                picker: None,
                error: None,
            }
        })
    }

    fn dismiss(&mut self, bookmark: Option<Bookmark>, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.parent.update(cx, |tem, cx| {
            tem.bookmarks = None;
            window.focus(&tem.focus, cx);
            if let Some(bookmark) = bookmark {
                tem.connect_bookmark(bookmark, window, cx);
            }
            cx.notify();
        });
    }

    fn connect(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::List
            && self.results.contains(&index)
            && let Some(item) = self.book.as_ref().and_then(|b| b.items().get(index))
        {
            self.dismiss(Some(item.clone()), window, cx);
        }
    }

    fn filter(&mut self) {
        if let Some(book) = &self.book {
            self.results = book.search(&self.query);
            self.selected = 0;
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
    }

    fn list(&mut self, cx: &mut Context<Self>) {
        self.picker = None;
        self.error = None;
        self.mode = Mode::List;
        self.focus_field(Field::Query);
        self.filter();
        cx.notify();
    }

    fn edit(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(book) = &self.book else { return };
        self.draft = match index {
            Some(i) => book.items()[i].clone(),
            None => empty(),
        };
        self.error = None;
        self.mode = Mode::Edit(index);
        self.focus_field(Field::Name);
        cx.notify();
    }

    fn choose_key(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr("选择 SSH 私钥", "Choose SSH Private Key").into()),
        });
        self.picker = Some(cx.spawn(async move |view, cx| {
            let paths = paths.await;
            let _ = view.update(cx, |this, cx| {
                match paths {
                    Ok(Ok(Some(mut files))) => this.draft.key_path = files.pop(),
                    Ok(Ok(None)) => return,
                    _ => {
                        this.error = Some(tr(
                            "无法打开文件选择器。",
                            "Could not open the file picker.",
                        ))
                    }
                }
                cx.notify();
            });
        }));
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let (Some(book), Mode::Edit(index)) = (&mut self.book, self.mode) else {
            return;
        };
        let error = if self.draft.name.trim().is_empty() {
            tr("请输入书签名称。", "Enter a bookmark name.")
        } else if Endpoint::parse(&self.draft.address).is_err() {
            tr(
                "请检查主机名或 IP 和端口。",
                "Check the hostname or IP address and port.",
            )
        } else if self.draft.username.trim().is_empty() {
            tr("请输入用户名。", "Enter a username.")
        } else if book.save(index, self.draft.clone()).is_err() {
            tr(
                "无法保存，请检查输入或重新打开书签。",
                "Could not save. Check your entries or reopen Host Bookmarks.",
            )
        } else {
            self.query.clear();
            self.list(cx);
            return;
        };
        self.error = Some(error);
        cx.notify();
    }

    fn confirm_remove(&mut self, index: usize, cx: &mut Context<Self>) {
        self.error = None;
        self.mode = Mode::Remove(index);
        cx.notify();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let (Some(book), Mode::Remove(i)) = (&mut self.book, self.mode) else {
            return;
        };
        if book.remove(i).is_ok() {
            self.list(cx);
        } else {
            self.error = Some(tr(
                "无法删除，请重新打开书签。",
                "Could not delete. Reopen Host Bookmarks and try again.",
            ));
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.cursor.marked.is_some() {
            return;
        }
        let key = event.keystroke.key.as_str();
        match (self.mode, key) {
            (Mode::List, "escape") => self.dismiss(None, window, cx),
            (_, "escape") => self.list(cx),
            (Mode::List, "up" | "down") if !self.results.is_empty() => {
                self.selected = if key == "up" {
                    self.selected.saturating_sub(1)
                } else {
                    (self.selected + 1).min(self.results.len() - 1)
                };
                self.scroll
                    .scroll_to_item(self.selected, ScrollStrategy::Nearest);
            }
            (Mode::List, "enter") if !event.is_held => {
                if let Some(&index) = self.results.get(self.selected) {
                    self.connect(index, window, cx);
                }
            }
            (Mode::Edit(_), "enter") if !event.is_held => self.save(cx),
            (Mode::Edit(_), "tab") => self.cycle(event.keystroke.modifiers.shift),
            (Mode::Remove(_), _) => {}
            _ if !self.input_key(event, cx) => return,
            _ => {}
        }
        cx.stop_propagation();
        cx.notify();
    }
}

fn button(label: &'static str, primary: bool) -> Stateful<Div> {
    div()
        .id(label)
        .flex_none()
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded_sm()
        .bg(rgb(if primary { ACCENT } else { 0x353535 }))
        .hover(move |s| s.bg(rgb(if primary { 0x026ec1 } else { 0x474747 })))
        .text_color(rgb(0xffffff))
        .child(label)
}

impl BookmarkDialog {
    fn listing(&self, cx: &mut Context<Self>) -> Div {
        let Some(book) = &self.book else {
            return div().text_color(rgb(0xf48771)).child(tr(
                "无法读取书签，请检查本地数据目录。",
                "Could not read bookmarks. Check the local data folder.",
            ));
        };
        let mut body = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.field(
                    Field::Query,
                    tr("搜索名称、地址或用户", "Search by name, host or user"),
                    cx,
                ))
                .child(
                    button(tr("新建", "New"), true)
                        .on_click(cx.listener(|this, _, _, cx| this.edit(None, cx))),
                ),
        );
        let count = self.results.len();
        if count == 0 {
            return body.child(div().p_3().text_color(rgb(MUTED)).child(
                if book.items().is_empty() {
                    tr(
                        "新建书签，以便下次快速连接。",
                        "Create a bookmark to connect faster next time.",
                    )
                } else {
                    tr("没有匹配的书签。", "No matching bookmarks.")
                },
            ));
        }
        let view = cx.weak_entity();
        body = body.child(
            uniform_list("bookmarks", count, move |range, _, cx| {
                let Some(view) = view.upgrade() else {
                    return vec![];
                };
                let this = view.read(cx);
                let Some(book) = &this.book else {
                    return vec![];
                };
                range
                    .filter_map(|row| {
                        let i = *this.results.get(row)?;
                        let item = &book.items()[i];
                        let target = format!("{}@{}", item.username, item.address);
                        let connect = view.downgrade();
                        let edit = view.downgrade();
                        let delete = view.downgrade();
                        Some(
                            div()
                                .id(("bookmark", i))
                                .flex()
                                .items_center()
                                .w_full()
                                .h(px(46.))
                                .gap_1()
                                .pr_1()
                                .rounded_sm()
                                .when(row == this.selected, |d| d.bg(rgb(0x04395e)))
                                .hover(|s| s.bg(rgb(0x333333)))
                                .child(
                                    div()
                                        .id("connect")
                                        .cursor_pointer()
                                        .flex_1()
                                        .min_w_0()
                                        .px_2()
                                        .on_click(move |_, w, cx| {
                                            let _ = connect
                                                .update(cx, |this, cx| this.connect(i, w, cx));
                                        })
                                        .child(div().truncate().child(item.name.clone()))
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(rgb(0xb2b2b2))
                                                .truncate()
                                                .text_ellipsis_middle()
                                                .child(target),
                                        ),
                                )
                                .child(button(tr("编辑", "Edit"), false).on_click(
                                    move |_, _, cx| {
                                        let _ = edit.update(cx, |this, cx| this.edit(Some(i), cx));
                                    },
                                ))
                                .child(button(tr("删除", "Delete"), false).on_click(
                                    move |_, _, cx| {
                                        let _ = delete
                                            .update(cx, |this, cx| this.confirm_remove(i, cx));
                                    },
                                )),
                        )
                    })
                    .collect()
            })
            .track_scroll(&self.scroll)
            .h(px(count.min(6) as f32 * 46.))
            .w_full(),
        );
        body.child(div().text_color(rgb(MUTED)).text_size(px(12.)).child(tr(
            "↑ ↓ 选择　Enter 连接　Esc 关闭",
            "↑ ↓ Select   Enter Connect   Esc Close",
        )))
    }

    fn editor(&self, cx: &mut Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap_2();
        for (field, label, hint) in [
            (
                Field::Name,
                tr("名称", "Name"),
                tr("书签名称", "Bookmark name"),
            ),
            (Field::Address, tr("主机", "Host"), "example.org:22"),
            (
                Field::User,
                tr("用户", "User"),
                tr("SSH 用户名", "SSH username"),
            ),
        ] {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_none().child(label))
                    .child(self.field(field, hint, cx)),
            );
        }
        body.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    button(tr("选择私钥", "Choose Key"), false)
                        .on_click(cx.listener(|this, _, _, cx| this.choose_key(cx))),
                )
                .when(self.draft.key_path.is_some(), |row| {
                    row.child(
                        button(tr("改用密码", "Use Password"), false).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.draft.key_path = None;
                                cx.notify();
                            }),
                        ),
                    )
                })
                .when(self.draft.key_path.is_none(), |row| {
                    row.child(tr("使用密码登录", "Password login"))
                }),
        )
        .when_some(self.draft.key_path.as_ref(), |body, path| {
            body.child(div().truncate().text_ellipsis_start().child(path.display().to_string()))
        })
        .child(
            div()
                .text_color(rgb(MUTED))
                .child(tr(
                    "只保存连接参数和私钥路径，不保存密码或口令。",
                    "Bookmarks store connection details and the key path. Passwords and passphrases are never saved.",
                )),
        )
    }
}

impl Render for BookmarkDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, body) = match self.mode {
            Mode::List => (tr("主机书签", "Host Bookmarks"), self.listing(cx)),
            Mode::Edit(index) => (
                if index.is_some() {
                    tr("编辑书签", "Edit Bookmark")
                } else {
                    tr("新建书签", "New Bookmark")
                },
                self.editor(cx),
            ),
            Mode::Remove(index) => {
                let item = &self.book.as_ref().unwrap().items()[index];
                (
                    tr("删除书签", "Delete Bookmark"),
                    div()
                        .child(tr(
                            format!("确定删除“{}”？", item.name),
                            format!("Delete “{}”?", item.name),
                        ))
                        .child(
                            div()
                                .text_color(rgb(MUTED))
                                .child(format!("{}@{}", item.username, item.address)),
                        ),
                )
            }
        };
        let actions = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap_2()
            .child(
                button(tr("取消", "Cancel"), false)
                    .on_click(cx.listener(|this, _, _, cx| this.list(cx))),
            )
            .when(matches!(self.mode, Mode::Edit(_)), |d| {
                d.child(
                    button(tr("保存", "Save"), true)
                        .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                )
            })
            .when(matches!(self.mode, Mode::Remove(_)), |d| {
                d.child(
                    button(tr("确认删除", "Confirm Delete"), false)
                        .bg(rgb(0x993d34))
                        .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                            if event.click_count() == 1 {
                                this.remove(cx);
                            }
                        })),
                )
            });
        div()
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .bg(rgba(0x00000077))
            .flex()
            .items_center()
            .justify_center()
            .p_3()
            .child(
                div()
                    .id("bookmark-dialog")
                    .w_full()
                    .max_w(px(530.))
                    .max_h_full()
                    .overflow_y_scroll()
                    .bg(rgb(0x222222))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .rounded_md()
                    .shadow_lg()
                    .text_size(px(13.))
                    .text_color(rgb(FOREGROUND))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(title),
                                    )
                                    .child(button(tr("关闭", "Close"), false).on_click(
                                        cx.listener(|this, _, w, cx| this.dismiss(None, w, cx)),
                                    )),
                            )
                            .child(body)
                            .when_some(self.error, |d, error| {
                                d.child(div().text_color(rgb(0xf48771)).child(error))
                            })
                            .when(self.mode != Mode::List, |d| d.child(actions)),
                    ),
            )
    }
}
