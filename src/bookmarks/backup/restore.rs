use super::*;
use crate::preferences::{self, Language};

struct Restored {
    root: PathBuf,
    owner: gpui::EntityId,
}
impl gpui::Global for Restored {}

impl BookmarkDialog {
    fn data_root(&self) -> Option<PathBuf> {
        // A damaged bookmarks.json can prevent opening the sidebar's book.
        self.book
            .as_ref()
            .map(|book| book.directory().to_owned())
            .or_else(|| dirs::data_local_dir().map(|dir| dir.join("TEM")))
    }

    pub(in crate::bookmarks) fn observe_restores(cx: &mut Context<Self>) {
        cx.observe_global::<Restored>(|this, cx| {
            let event = cx.global::<Restored>();
            if event.owner == cx.entity_id() || this.data_root().as_ref() != Some(&event.root) {
                return;
            }
            // Clear old row indices, pending pickers and forms in other tabs.
            let book = Book::open(event.root.join("bookmarks.json")).ok();
            this.refresh_book(book, cx);
        })
        .detach();
    }

    fn refresh_book(&mut self, book: Option<Book>, cx: &mut Context<Self>) {
        self.book = book;
        self.query.clear();
        self.closed.clear();
        self.results.clear();
        self.draft = Bookmark::default();
        self.list(cx);
        self.notice = Some(tr("已恢复用户数据。", "User data restored."));
    }

    pub(in crate::bookmarks) fn begin_restore(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_protected(Action::Preview, w, cx);
        self.protected.source = Some(path);
    }

    pub(in crate::bookmarks) fn accepts_password(&self) -> bool {
        self.protected.restore.as_ref().is_none_or(|p| p.has_vault)
    }

    pub(super) fn source_label(&self) -> Div {
        div()
            .truncate()
            .text_ellipsis_start()
            .text_color(rgb(MUTED))
            .child(
                self.protected
                    .source
                    .as_ref()
                    .unwrap()
                    .display()
                    .to_string(),
            )
    }

    pub(super) fn decrypt_backup(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.data_root() else {
            self.error = Some(tr(
                "无法定位本机数据目录。",
                "Cannot locate the local data folder.",
            ));
            return;
        };
        let source = self.protected.source.clone().unwrap();
        let password = std::mem::take(&mut self.protected.password);
        self.focus_field(Field::Master);
        self.protected.busy = true;
        self.picker = Some(cx.spawn(async move |view, cx| {
            let result = cx.background_executor().spawn(async move {
                archive::Restore::preview(&root, &source, &password)
            }).await;
            let _ = view.update_in(cx, |this, w, cx| {
                this.protected.busy = false;
                match result {
                    Ok(preview) => {
                        this.mode = Mode::Vault(Action::Restore);
                        this.protected.restore = Some(preview);
                    }
                    Err(_) => this.error = Some(tr(
                        "无法打开备份。请检查密码、备份格式和本机数据目录。",
                        "Cannot open backup. Check the password, backup format and local data folder.",
                    )),
                }
                w.notify_text_input_changed(&this.focus);
                cx.notify();
            });
        }));
    }

    fn pick_local_key(&mut self, index: usize, cx: &mut Context<Self>) {
        let file = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr("选择本机私钥", "Choose Local Private Key").into()),
        });
        self.picker = Some(cx.spawn(async move |view, cx| {
            let selected = file.await;
            let _ = view.update(cx, |this, cx| {
                let Some(preview) = this.protected.restore.as_mut() else {
                    return;
                };
                let mapped = match selected {
                    Ok(Ok(Some(mut paths))) => paths
                        .pop()
                        .is_some_and(|p| preview.map_path(index, p).is_ok()),
                    Ok(Ok(None)) => return,
                    _ => false,
                };
                this.error = (!mapped).then(|| {
                    tr(
                        "无法使用此路径。请选择本机私钥文件。",
                        "Invalid path. Choose a local private key file.",
                    )
                });
                cx.notify();
            });
        }));
    }

    fn key_rows(&self, count: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        uniform_list("restore-keys", count, move |range, _, cx| {
            let Some(view) = weak.upgrade() else {
                return vec![];
            };
            let Some(preview) = &view.read(cx).protected.restore else {
                return vec![];
            };
            range
                .filter_map(|i| {
                    let old = preview.missing_paths().get(i)?;
                    let mapped = preview.mapped_path(i);
                    let required = preview.path_requires_mapping(i);
                    let owner = view.downgrade();
                    Some(
                        div()
                            .id(("restore-key", i))
                            .flex()
                            .items_center()
                            .gap_2()
                            .h(px(45.))
                            .px_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div().truncate().text_ellipsis_start().child(old.clone()),
                                    )
                                    .when_some(mapped, |d, path| {
                                        d.child(
                                            div()
                                                .truncate()
                                                .text_ellipsis_start()
                                                .text_color(rgb(0x89d185))
                                                .child(format!("→ {}", path.display())),
                                        )
                                    }),
                            )
                            .child(
                                button(
                                    if required {
                                        tr("必须选择…", "Required…")
                                    } else {
                                        tr("选择…", "Choose…")
                                    },
                                    false,
                                )
                                .when(required, |b| b.text_color(rgb(0xe7b777)))
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |this, cx| this.pick_local_key(i, cx));
                                }),
                            ),
                    )
                })
                .collect()
        })
        .h(px(count.min(3) as f32 * 45.))
        .bg(rgb(CHROME))
    }

    pub(super) fn restore_preview(&self, cx: &mut Context<Self>) -> Div {
        let p = self.protected.restore.as_ref().unwrap();
        let language = match p.settings.language {
            Language::Chinese => "简体中文",
            Language::English => "English",
            Language::System => tr("跟随系统", "System language"),
        };
        let counts = [
            (tr("主机", "Hosts"), p.hosts),
            (tr("分组", "Groups"), p.groups),
            (tr("凭据", "Credentials"), p.credentials),
            (tr("信任的主机公钥", "Trusted host keys"), p.host_keys),
            (tr("内含私钥", "Bundled keys"), p.private_keys),
        ];
        let mut body = div().flex().flex_col().gap_2().child(self.source_label())
            .child(div().flex().flex_wrap().gap_2().p_2().bg(rgb(CHROME))
                .children(counts.map(|(label, value)| div().child(format!("{label}  {value}"))))
                .child(language))
            .child(div().border_l_2().border_color(rgb(0xf48771)).bg(rgb(0x362727)).px_2().py_1()
                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(rgb(0xf48771))
                    .child(if p.existing {
                        tr("将覆盖本机数据，无法撤销。请先备份。", "This will overwrite local data. Back up first. You cannot undo this.")
                    } else {
                        tr("仅恢复来自可信来源的备份。", "Restore only backups you trust.")
                    }))
                .child(tr(
                    "将替换书签、分组、凭据库、SSH 主机信任、TEM 内部私钥和应用设置。备份中缺少的记录会移除，缺少的设置将恢复默认值。",
                    "Replaces bookmarks, groups, vault, SSH host trust, TEM-managed keys and settings. Missing records will be removed and missing settings reset to defaults.",
                )))
            .child(div().text_color(rgb(MUTED)).child(tr(
                "请核实来源。恢复后将信任备份中的主机公钥。外部私钥文件、日志和缓存不受影响。",
                "Verify the source. Restored SSH host keys will be trusted. External key files, logs and caches are untouched.",
            )));
        if p.reset_shell {
            body = body.child(div().text_color(rgb(0xe7b777)).child(tr(
                "将使用本机默认 Shell。自定义程序或本机不可用的 Shell 需在设置中重新选择。",
                "TEM will use the default shell. Reselect custom or unavailable shells in Settings.",
            )));
        }
        if p.reset_directory {
            body = body.child(div().text_color(rgb(0xe7b777)).child(tr(
                "备份中的启动目录不可用，将改用用户主目录。",
                "The starting directory is unavailable. TEM will use your home directory.",
            )));
        }
        if p.missing_keys > 0 {
            body = body.child(tr(
                format!("{} 个私钥仅含路径。可重新选择本机文件，路径不兼容时必须选择。", p.missing_keys),
                format!("Path-only keys ({}) · Choose a local file if the path is incompatible or has changed.", p.missing_keys),
            )).child(self.key_rows(p.missing_keys, cx));
        }
        if p.has_vault {
            body = body.child(
                div()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt_2()
                    .child(tr(
                        "为恢复后的凭据库设置新主密码。恢复后需重新解锁。",
                        "Set a new master password. Unlock the restored vault before use.",
                    )),
            );
        } else if p.existing {
            body = body.child(div().text_color(rgb(0xe7b777)).child(tr(
                "备份不含凭据库，本机已有的凭据库将被删除。",
                "No vault in this backup. Any existing local vault will be deleted.",
            )));
        }
        body
    }

    pub(super) fn apply_backup(&mut self, cx: &mut Context<Self>) {
        if self.protected.restore.as_ref().unwrap().needs_mapping() {
            self.error = Some(tr(
                "请先为所有不兼容的路径选择本机私钥。",
                "Choose a local key for each incompatible path.",
            ));
            return;
        }
        let restore = self.protected.restore.take().unwrap();
        let settings = restore.settings.clone();
        let master = std::mem::take(&mut self.protected.password);
        self.protected.confirm = Default::default();
        self.focus_field(Field::Master);
        self.protected.busy = true;
        // Once confirmed, refresh app-wide state even if this tab closes.
        let owner = cx.entity_id();
        cx.spawn(async move |view, cx| {
            let result = cx.background_executor().spawn(async move { restore.apply(&master) }).await;
            if let Ok(book) = result {
                let root = book.directory().to_owned();
                cx.update(|cx| {
                    vault::activate(None, cx);
                    preferences::imported(settings);
                    cx.set_global(Restored { root, owner });
                    cx.refresh_windows();
                });
                let _ = view.update(cx, |this, cx| this.refresh_book(Some(book), cx));
            } else if let Err(err) = result {
                let incomplete = err.is::<archive::RollbackFailed>();
                if incomplete {
                    cx.update(|cx| vault::activate(None, cx));
                }
                let _ = view.update(cx, |this, cx| {
                    this.protected.busy = false;
                    this.mode = Mode::Vault(Action::Preview);
                    this.error = Some(if incomplete {
                        tr(
                            "回滚未完成，本机数据可能不完整。请停止操作并检查 TEM 数据目录中 .tem-restore-*/original 下保留的原文件。",
                            "Rollback incomplete. Stop using this profile and check .tem-restore-*/original in the TEM data folder for retained originals.",
                        )
                    } else { tr(
                        "恢复失败。请检查权限、可用空间和本机数据变化，再重新预览。",
                        "Restore failed. Check permissions, free space and local changes, then preview again.",
                    )});
                    cx.notify();
                });
            }
        }).detach();
    }
}
