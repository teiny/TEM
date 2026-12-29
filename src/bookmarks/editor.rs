use super::*;
mod parameters;

impl BookmarkDialog {
    fn choose_key(&mut self, jump: bool, cx: &mut Context<Self>) {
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
                    Ok(Ok(Some(mut files))) => {
                        if jump {
                            if let Some(j) = &mut this.draft.jump {
                                j.key_path = files.pop();
                            }
                        } else {
                            this.draft.key_path = files.pop();
                        }
                    }
                    Ok(Ok(None)) => return,
                    _ => {
                        this.error =
                            Some(tr("无法打开文件选择器。", "Cannot open the file picker."))
                    }
                }
                cx.notify();
            });
        }));
    }

    fn auth(&self, jump: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let path = if jump {
            self.draft.jump.as_ref().and_then(|j| j.key_path.as_ref())
        } else {
            self.draft.key_path.as_ref()
        };
        div()
            .id(if jump { "jump-auth" } else { "host-auth" })
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                button(tr("选择私钥", "Choose Key"), false)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_key(jump, cx))),
            )
            .when_some(path, |d, p| {
                d.child(
                    button(tr("改用密码", "Use Password"), false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if jump {
                                if let Some(j) = &mut this.draft.jump {
                                    j.key_path = None;
                                }
                            } else {
                                this.draft.key_path = None;
                            }
                            cx.notify();
                        },
                    )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_start()
                        .child(p.display().to_string()),
                )
            })
            .when(path.is_none(), |d| {
                d.child(
                    div()
                        .text_color(rgb(MUTED))
                        .child(tr("密码登录", "Password login")),
                )
            })
    }

    pub(super) fn line(
        &self,
        field: Field,
        label: &'static str,
        hint: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .gap_2()
            .items_center()
            .child(div().w(px(78.)).flex_none().child(label))
            .child(self.field(field, hint, cx))
    }

    fn group_line(&self, cx: &mut Context<Self>) -> Div {
        let mut form = div().flex().flex_col().gap_1().child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().w(px(82.)).flex_none().child(tr("分组", "Group")))
                .child(self.field(
                    Field::Group,
                    tr(
                        "留空放在顶层，或填写 北京/生产",
                        "Root if blank, e.g. Team/Prod",
                    ),
                    cx,
                ))
                .child(button(tr("选择", "Choose"), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.choosing_group = !this.choosing_group;
                        cx.notify();
                    },
                ))),
        );
        if self.choosing_group
            && let Some(book) = &self.book
        {
            let count = book.groups().len() + 1;
            let weak = cx.weak_entity();
            form = form.child(
                uniform_list("pick-group", count, move |range, _, cx| {
                    let Some(view) = weak.upgrade() else {
                        return vec![];
                    };
                    let Some(book) = &view.read(cx).book else {
                        return vec![];
                    };
                    range
                        .map(|i| {
                            let path = if i == 0 {
                                String::new()
                            } else {
                                book.groups()[i - 1].clone()
                            };
                            let label = if i == 0 {
                                tr("顶层", "Root").to_owned()
                            } else {
                                path.clone()
                            };
                            let owner = view.downgrade();
                            div()
                                .id(("choice", i))
                                .h(px(25.))
                                .flex()
                                .items_center()
                                .px_2()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(0x04395e)))
                                .child(div().truncate().text_ellipsis_start().child(label))
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.draft.group = path.clone();
                                        this.focus_field(Field::Group);
                                        this.choosing_group = false;
                                        cx.notify();
                                    });
                                })
                        })
                        .collect()
                })
                .ml(px(86.))
                .h(px(count.min(5) as f32 * 25.))
                .bg(rgb(CHROME)),
            );
        }
        form
    }

    fn editor(&self, cx: &mut Context<Self>) -> Div {
        let via = self.draft.jump.is_some();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.line(Field::Name, tr("名称", "Name"), tr("书签名称", "Bookmark name"), cx))
            .child(self.line(Field::Address, tr("主机", "Host"), "example.org:22", cx))
            .child(self.line(Field::User, tr("用户", "User"), tr("SSH 用户名", "SSH username"), cx))
            .child(self.auth(false, cx))
            .child(self.group_line(cx))
            .child(self.line(Field::Directory, tr("远程目录", "SFTP folder"), tr("/srv/app（可选）", "/srv/app (optional)"), cx))
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt_2()
                    .flex()
                    .gap_2()
                    .child(button(tr("直连", "Direct"), !via).on_click(cx.listener(|this, _, _, cx| {
                        this.draft.jump = None;
                        this.focus_field(Field::Address);
                        cx.notify();
                    })))
                    .child(button(tr("通过跳板机", "Via Jump Host"), via).on_click(cx.listener(|this, _, _, cx| {
                        this.draft.jump.get_or_insert_with(JumpBookmark::default);
                        this.focus_field(Field::JumpHost);
                        cx.notify();
                    }))),
            )
            .when(via, |d| {
                d.child(self.line(Field::JumpHost, tr("跳板机", "Jump host"), "gateway.example.org:22", cx))
                    .child(self.line(Field::JumpUser, tr("跳板用户", "Jump user"), tr("跳板机用户名", "Jump username"), cx))
                    .child(self.auth(true, cx))
            })
            .child(self.terminal_parameters(cx))
            .child(div().text_color(rgb(MUTED)).text_size(px(12.)).child(tr(
                "仅保存配置和私钥路径。如需记住密码或口令，请先从书签侧栏解锁凭据库。",
                "Bookmarks store settings and key paths. Unlock the vault in Bookmarks to save credentials.",
            )))
    }
}

impl Render for BookmarkDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, body) = match self.mode {
            Mode::List => return self.listing(cx),
            Mode::Edit(i) => (if i.is_some() { tr("编辑书签", "Edit Bookmark") } else { tr("新建书签", "New Bookmark") }, self.editor(cx)),
            Mode::Group(i) => (
                if i.is_some() {
                    tr("重命名或移动分组", "Rename or Move Group")
                } else {
                    tr("新建分组", "New Group")
                },
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.line(Field::Group, tr("分组路径", "Path"), tr("北京/生产", "Team/Prod"), cx))
                    .child(div().text_color(rgb(MUTED)).child(tr(
                        "用 / 隔开各级名称。移动分组会保留其中的书签和子组。",
                        "Use / between levels. Moving a group keeps all its bookmarks and subgroups.",
                    ))),
            ),
            Mode::Import => (tr("导入书签", "Import Bookmarks"), self.import_preview()),
            Mode::Vault(action) => self.protected_view(action, cx),
            Mode::Remove(row) => {
                let book = self.book.as_ref().unwrap();
                let text = match row {
                    Row::Host(i) => format!("{}@{}", book.items()[i].username, crate::preferences::network::display_address(&book.items()[i].address)),
                    Row::Group(_) => row.group(book).to_owned(),
                };
                let name = row.display_title(book);
                (
                    tr("确认删除", "Confirm Deletion"),
                    div().child(tr(format!("确定删除“{name}”？"), format!("Delete “{name}”?"))).child(div().text_color(rgb(MUTED)).child(text)).child(
                        div()
                            .text_color(rgb(MUTED))
                            .child(tr("只能删除空组。主机信任记录和库中凭据将保留。", "Only empty groups can be deleted. Host keys and saved credentials are kept.")),
                    ),
                )
            }
        };
        let restoring = self.mode == Mode::Vault(backup::Action::Restore);
        // Keep the explicit overwrite action visible as a long preview scrolls.
        let body = if restoring {
            div()
                .id("restore-preview")
                .min_h_0()
                .overflow_y_scroll()
                .child(body)
                .into_any_element()
        } else {
            body.into_any_element()
        };
        let actions =
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .justify_end()
                .gap_2()
                .child(
                    button(tr("取消", "Cancel"), false)
                        .on_click(cx.listener(|this, _, _, cx| this.list(cx))),
                )
                .when(matches!(self.mode, Mode::Edit(_) | Mode::Group(_)), |d| {
                    d.child(
                        button(tr("保存", "Save"), true)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
                })
                .when_some(self.vault_action(), |d, action| {
                    let submit = if action == backup::Action::Restore {
                        colored_button(action.button(), 0x993d34, 0xb64a40)
                    } else {
                        button(action.button(), true)
                    };
                    d.child(submit.on_click(cx.listener(
                        move |this, e: &gpui::ClickEvent, _, cx| {
                            if e.click_count() == 1 {
                                this.submit_protected(action, cx);
                            }
                        },
                    )))
                })
                .when(
                    self.mode == Mode::Import
                        && self
                            .preview
                            .as_ref()
                            .is_some_and(|p| !p.groups.is_empty() || !p.items.is_empty()),
                    |d| {
                        d.child(button(tr("确认导入", "Confirm Import"), true).on_click(
                            cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                                if e.click_count() == 1 {
                                    this.merge(cx);
                                }
                            }),
                        ))
                    },
                )
                .when(matches!(self.mode, Mode::Remove(_)), |d| {
                    d.child(
                        button(tr("确认删除", "Confirm Delete"), false)
                            .bg(rgb(0x993d34))
                            .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                                if e.click_count() == 1 {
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
                    .when(restoring, |d| d.flex().flex_col())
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
                            .when(restoring, |d| d.min_h_0())
                            .gap_3()
                            .p_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(title),
                                    )
                                    .when(!self.protected.busy, |d| {
                                        d.child(
                                            button(tr("关闭", "Close"), false).on_click(
                                                cx.listener(|this, _, _, cx| this.list(cx)),
                                            ),
                                        )
                                    }),
                            )
                            .child(body)
                            .when_some(self.error, |d, error| {
                                d.child(div().text_color(rgb(0xf48771)).child(error))
                            })
                            .when(!self.protected.busy, |d| d.child(actions)),
                    ),
            )
    }
}
