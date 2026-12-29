use super::*;
use crate::explorer::{Hint, Icon, icon};
use gpui::MouseButton;

fn tool(id: &'static str, kind: Icon, hint: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(24.))
        .flex_none()
        .rounded_sm()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x404040)))
        .tooltip(move |_, cx| cx.new(|_| Hint(hint.to_owned())).into())
        .child(icon(kind, 16., FOREGROUND))
}

struct DragRow {
    owner: gpui::EntityId,
    row: Row,
    label: String,
}

impl BookmarkDialog {
    pub(super) fn edit_row(&mut self, row: Row, cx: &mut Context<Self>) {
        match row {
            Row::Host(i) => self.edit(Some(i), cx),
            Row::Group(i) => self.edit_group(
                Some(i),
                row.group(self.book.as_ref().unwrap()).to_owned(),
                cx,
            ),
        }
    }

    fn move_to(&mut self, drag: &DragRow, path: &str, cx: &mut Context<Self>) {
        if self.mode != Mode::List
            || drag.owner != cx.entity_id()
            || !self.results.contains(&drag.row)
        {
            return;
        }
        let Some(book) = &mut self.book else { return };
        if drag.label != drag.row.title(book) {
            return;
        }
        let moved = match drag.row {
            Row::Host(i) => {
                let mut item = book.items()[i].clone();
                if item.group == path {
                    return;
                }
                item.group = path.to_owned();
                book.save(Some(i), item).map(|_| Row::Host(i))
            }
            Row::Group(i) => {
                let from = book.groups()[i].clone();
                if tree::parent(&from) == path {
                    return;
                }
                let to = tree::under(path, &drag.label);
                book.rename_group(&from, &to)
                    .map(|_| Row::Group(book.groups().binary_search(&to).unwrap()))
            }
        };
        match moved {
            Ok(row) => {
                self.query.clear();
                self.reveal(path);
                self.list(cx);
                self.select(row);
            }
            Err(_) => {
                self.error = Some(tr(
                    "移动失败。请检查目标分组，或重新打开书签。",
                    "Move failed. Check the group or reopen bookmarks.",
                ));
                cx.notify();
            }
        }
    }

    fn menu(&self, row: Row, cx: &mut Context<Self>) -> Stateful<Div> {
        let group = row.group(self.book.as_ref().unwrap()).to_owned();
        let sub = group.clone();
        let mut actions = div()
            .id("actions")
            .max_h(px(192.))
            .overflow_y_scroll()
            .p_1()
            .bg(rgb(0x252526))
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .pl_2()
                    .text_color(rgb(MUTED))
                    .child(
                        div()
                            .truncate()
                            .child(row.display_title(self.book.as_ref().unwrap())),
                    )
                    .child(
                        tool("dismiss-actions", Icon::Close, tr("收起", "Dismiss")).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.menu = None;
                                cx.notify();
                            }),
                        ),
                    ),
            );
        let action = |label: &'static str| {
            div()
                .id(label)
                .cursor_pointer()
                .py_1()
                .px_2()
                .rounded_sm()
                .hover(|s| s.bg(rgb(0x04395e)))
                .child(label)
        };
        match row {
            Row::Host(i) => {
                actions = actions
                    .child(action(tr("在新标签中连接", "Connect in New Tab")).on_click(
                        cx.listener(move |this, _, w, cx| {
                            this.activate(row, LoginMode::Automatic, w, cx)
                        }),
                    ))
                    .child(
                        action(tr("手动登录…", "Log In Manually…")).on_click(cx.listener(
                            move |this, _, w, cx| this.activate(row, LoginMode::Manual, w, cx),
                        )),
                    )
                    .child(
                        action(tr("复制书签…", "Duplicate…"))
                            .on_click(cx.listener(move |this, _, _, cx| this.copy(i, cx))),
                    );
            }
            Row::Group(_) => {
                actions =
                    actions
                        .child(action(tr("在此新建书签…", "New Bookmark Here…")).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.edit(None, cx);
                                this.draft.group = group.clone();
                            }),
                        ))
                        .child(
                            action(tr("新建子组…", "New Subgroup…")).on_click(cx.listener(
                                move |this, _, _, cx| this.edit_group(None, format!("{sub}/"), cx),
                            )),
                        );
            }
        }
        actions
            .child(
                action(tr("编辑或移动…", "Edit or Move…"))
                    .on_click(cx.listener(move |this, _, _, cx| this.edit_row(row, cx))),
            )
            .child(
                action(tr("删除…", "Delete…"))
                    .text_color(rgb(0xf48771))
                    .on_click(cx.listener(move |this, _, _, cx| this.mode(Mode::Remove(row), cx))),
            )
    }

    fn open_menu(&mut self, row: Row, w: &mut Window, cx: &mut Context<Self>) {
        w.focus(&self.focus, cx);
        self.select(row);
        self.menu = (self.menu != Some(row)).then_some(row);
        cx.notify();
    }

    fn row(&self, index: usize, view: &Entity<Self>) -> Option<Stateful<Div>> {
        let row = *self.results.get(index)?;
        let book = self.book.as_ref()?;
        let group = row.group(book);
        let label = row.display_title(book);
        let settings = crate::preferences::network::current();
        let (level, tooltip, subtitle) = match row {
            Row::Group(_) => (group.matches('/').count(), group.to_owned(), None),
            Row::Host(i) => {
                let item = &book.items()[i];
                let target = format!("{}@{}", item.username, settings.address(&item.address));
                (
                    group.split_terminator('/').count(),
                    format!("{}\n{target}", tree::under(group, &label)),
                    Some(target),
                )
            }
        };
        let action = view.downgrade();
        let right = view.downgrade();
        let menu = view.downgrade();
        let dest = view.downgrade();
        let path = group.to_owned();
        let closed = self.closed.contains(group) && self.query.is_empty();
        let drag = DragRow {
            owner: view.entity_id(),
            row,
            label: row.title(book).to_owned(),
        };
        let drag_preview = label.clone();
        let mut line = div()
            .id(("bookmark", index))
            .flex()
            .items_center()
            .h(px(40.))
            .w_full()
            .gap_1()
            .pl(px(7. + level.min(6) as f32 * 12.))
            .pr_1()
            .cursor_pointer()
            .when(index == self.selected, |d| d.bg(rgb(0x04395e)))
            .when(index != self.selected, |d| d.hover(|s| s.bg(rgb(0x2a2d2e))))
            .on_mouse_down(MouseButton::Right, move |_, w, cx| {
                let _ = right.update(cx, |this, cx| this.open_menu(row, w, cx));
            })
            .on_drag(drag, move |_, _, _, cx| {
                cx.new(|_| Hint(drag_preview.clone()))
            })
            .tooltip(move |_, cx| cx.new(|_| Hint(tooltip.clone())).into())
            .on_click(move |event, w, cx| {
                if row.activates(event.click_count(), settings.double_click) {
                    let _ = action.update(cx, |this, cx| {
                        this.activate(row, LoginMode::Automatic, w, cx)
                    });
                } else if event.click_count() == 1 {
                    let _ = action.update(cx, |this, cx| {
                        this.select(row);
                        this.menu = None;
                        w.focus(&this.focus, cx);
                        cx.notify();
                    });
                }
            });
        line = match row {
            Row::Group(_) => line
                .drag_over::<DragRow>(|s, _, _, _| s.bg(rgb(0x094771)))
                .on_drop(move |drag: &DragRow, _, cx| {
                    let _ = dest.update(cx, |this, cx| this.move_to(drag, &path, cx));
                })
                .child(icon(
                    if closed { Icon::Right } else { Icon::Down },
                    13.,
                    FOREGROUND,
                ))
                .child(icon(Icon::Folder, 16., 0xdcb67a)),
            Row::Host(_) => {
                line.child(div().w(px(13.)).flex_none())
                    .child(icon(Icon::Host, 16., 0x75beff))
            }
        };
        Some(
            line.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ml_1()
                    .child(div().truncate().child(label))
                    .when_some(subtitle, |d, sub| {
                        d.child(
                            div()
                                .truncate()
                                .text_ellipsis_middle()
                                .text_size(px(11.))
                                .text_color(rgb(0xb8b8b8))
                                .child(sub),
                        )
                    }),
            )
            .child(
                tool("more", Icon::More, tr("更多操作", "More Actions")).on_click(
                    move |_, w, cx| {
                        cx.stop_propagation();
                        let _ = menu.update(cx, |this, cx| this.open_menu(row, w, cx));
                    },
                ),
            ),
        )
    }

    pub(super) fn listing(&self, cx: &mut Context<Self>) -> Div {
        let header = div()
            .flex()
            .items_center()
            .h(px(35.))
            .flex_none()
            .px_2()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_size(px(12.))
                    .child(tr("主机书签", "BOOKMARKS")),
            )
            .when(self.book.is_some(), |d| {
                d.child(
                    tool("new-host", Icon::Add, tr("新建书签", "New Bookmark")).on_click(
                        cx.listener(|this, _, w, cx| {
                            w.focus(&this.focus, cx);
                            this.edit(None, cx);
                        }),
                    ),
                )
                .child(
                    tool("new-group", Icon::AddFolder, tr("新建分组", "New Group")).on_click(
                        cx.listener(|this, _, w, cx| {
                            w.focus(&this.focus, cx);
                            this.edit_group(None, String::new(), cx);
                        }),
                    ),
                )
            })
            .child(
                tool(
                    "reload",
                    Icon::Refresh,
                    tr("重新读取书签", "Reload Bookmarks"),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let latest = this.book.as_ref().map_or_else(Book::local, Book::reload);
                    if let Ok(book) = latest {
                        this.book = Some(book);
                        this.error = None;
                        this.filter();
                    } else {
                        this.error = Some(tr("无法刷新书签。", "Could not refresh bookmarks."));
                    }
                    cx.notify();
                })),
            )
            .child(
                tool("close", Icon::Close, tr("关闭书签", "Close Bookmarks"))
                    .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
            );
        let mut panel = div()
            .w(px(280.))
            .max_w_full()
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .occlude()
            .overflow_hidden()
            .bg(rgb(0x181818))
            .text_size(px(13.))
            .text_color(rgb(FOREGROUND))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(header);
        let Some(book) = self.book.as_ref() else {
            return panel.child(
                div().p_3().flex().flex_col().gap_2().child(
                    div().text_color(rgb(0xf48771)).child(self.error.unwrap_or_else(|| tr(
                        "无法读取书签。请检查数据文件后刷新，或从 .tem 备份恢复。",
                        "Cannot read bookmarks. Check the file and refresh or restore a .tem backup.",
                    ))),
                ).child(button(tr("恢复备份…", "Restore Backup…"), false)
                    .on_click(cx.listener(|this, _, w, cx| this.import(w, cx)))),
            );
        };
        let count = self.results.len();
        let view = cx.weak_entity();
        panel = panel
            .child(div().px_2().pb_1().flex().flex_none().child(self.field(
                Field::Query,
                tr("搜索分组、主机或用户", "Search groups, hosts or users"),
                cx,
            )))
            .child(
                div()
                    .id("root")
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .h(px(25.))
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(tr("全部主机", "ALL HOSTS"))
                    .child(book.items().len().to_string())
                    .drag_over::<DragRow>(|s, _, _, _| s.bg(rgb(0x094771)))
                    .on_drop(cx.listener(|this, drag: &DragRow, _, cx| this.move_to(drag, "", cx))),
            );
        if count == 0 {
            panel = panel.child(div().flex_1().min_h_0().p_3().text_color(rgb(MUTED)).child(
                if self.query.is_empty() {
                    tr(
                        "点击 + 添加主机，或导入已有书签。",
                        "Use + to add a host or import bookmarks.",
                    )
                } else {
                    tr("没有匹配项。", "No matches.")
                },
            ));
        } else {
            panel = panel.child(
                uniform_list("bookmark-tree", count, move |range, _, cx| {
                    let Some(view) = view.upgrade() else {
                        return vec![];
                    };
                    range.filter_map(|i| view.read(cx).row(i, &view)).collect()
                })
                .track_scroll(&self.scroll)
                .w_full()
                .flex_1()
                .min_h_0(),
            );
        }
        panel
            .when_some(self.menu, |d, row| d.child(self.menu(row, cx)))
            .when_some(self.error.or(self.notice), |d, text| {
                d.child(
                    div()
                        .p_2()
                        .text_color(rgb(if self.error.is_some() {
                            0xf48771
                        } else {
                            0x89d185
                        }))
                        .child(text),
                )
            })
            .child(self.backup_actions(cx))
    }
}
