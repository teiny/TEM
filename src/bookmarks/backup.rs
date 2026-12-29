use super::*;
use std::path::PathBuf;
use vault::CredentialsVault;
use zeroize::Zeroizing;

mod restore;

#[derive(Default)]
pub(super) struct Form {
    pub password: Zeroizing<String>,
    pub confirm: Zeroizing<String>,
    pub busy: bool,
    keys: Vec<PathBuf>,
    source: Option<PathBuf>,
    restore: Option<archive::Restore>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum Action {
    Create,
    Unlock,
    Export,
    Preview,
    Restore,
}

impl Action {
    fn needs_confirmation(self) -> bool {
        matches!(self, Self::Create | Self::Export | Self::Restore)
    }

    pub fn button(self) -> &'static str {
        match self {
            Self::Create => tr("创建凭据库", "Create Vault"),
            Self::Unlock => tr("解锁", "Unlock"),
            Self::Export => tr("加密导出…", "Export Encrypted…"),
            Self::Preview => tr("解密并预览", "Decrypt and Preview"),
            Self::Restore => tr("确认覆盖并恢复", "Overwrite and Restore"),
        }
    }
}

impl BookmarkDialog {
    fn vault_path(&self) -> PathBuf {
        self.book
            .as_ref()
            .unwrap()
            .directory()
            .join("credentials.temvault")
    }

    pub(super) fn import(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let book = self.book.clone();
        w.focus(&self.focus, cx);
        let file = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                tr(
                    "选择 TEM 备份 (.tem) 或书签 JSON",
                    "Choose a TEM backup (.tem) or bookmarks JSON",
                )
                .into(),
            ),
        });
        self.picker = Some(cx.spawn(async move |view, cx| {
            let result = match file.await {
                Ok(Ok(Some(mut paths))) => {
                    let Some(path) = paths.pop() else { return };
                    if path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("tem"))
                    {
                        let _ = view.update_in(cx, |this, w, cx| {
                            if this.mode == Mode::List {
                                this.begin_restore(path, w, cx);
                            }
                        });
                        return;
                    }
                    cx.background_executor()
                        .spawn(async move { exchange::preview(&path, book.as_ref()?).ok() })
                        .await
                }
                Ok(Ok(None)) => return,
                _ => None,
            };
            let _ = view.update_in(cx, |this, w, cx| {
                if this.mode != Mode::List {
                    return;
                }
                if let Some(preview) = result {
                    w.focus(&this.focus, cx);
                    this.preview = Some(preview);
                    this.mode(Mode::Import, cx);
                } else {
                    this.error = Some(tr(
                        "无法读取书签。请选择 .tem 备份或检查书签 JSON。",
                        "Cannot read bookmarks. Choose a .tem backup or check the JSON.",
                    ));
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn import_preview(&self) -> Div {
        let p = self.preview.as_ref().unwrap();
        let (items, groups, duplicates, skipped) =
            (p.items.len(), p.groups.len(), p.duplicates, p.skipped);
        let source = if p.electerm { "Electerm" } else { "TEM" };
        let mut panel = div().flex().flex_col().gap_2().child(tr(
            format!("{source} · 新增 {items} 台主机、{groups} 个分组，重复 {duplicates}，跳过 {skipped}。"),
            format!("{source} · {items} new hosts, {groups} new groups, {duplicates} duplicates, {skipped} skipped."),
        ));
        let network = crate::preferences::network::current();
        for item in p.items.iter().take(6) {
            panel = panel.child(div().truncate().child(format!(
                "{}  {}@{}",
                tree::under(&item.group, &network.name(&item.name, &item.address)),
                item.username,
                network.address(&item.address)
            )));
        }
        panel.child(div().text_color(rgb(MUTED)).child(if p.electerm {
            tr(
                "保留已有数据。不会导入密码、密钥、代理、多跳或启动命令。",
                "Keeps existing data. Excludes passwords, keys, proxies, multiple hops and startup commands.",
            )
        } else {
            tr(
                "将合并书签和分组，现有内容保留。请核对来源，TEM 书签可能包含本机私钥路径。",
                "Merges bookmarks and groups. Only trust files you recognize. TEM bookmarks may refer to local key paths.",
            )
        }))
    }

    pub(super) fn merge(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::Import {
            return;
        }
        let (Some(book), Some(p)) = (&mut self.book, &self.preview) else {
            return;
        };
        if book.append(p.groups.clone(), p.items.clone()).is_ok() {
            self.query.clear();
            self.list(cx);
            self.notice = Some(tr("已导入书签。", "Bookmarks imported."));
        } else {
            self.error = Some(tr(
                "未导入。请刷新书签后重试。",
                "Nothing imported. Refresh bookmarks and try again.",
            ));
        }
        cx.notify();
    }

    fn export_json(&mut self, cx: &mut Context<Self>) {
        let Some(book) = self.book.clone() else {
            return;
        };
        let dest = cx.prompt_for_new_path(
            &dirs::document_dir().unwrap_or_default(),
            Some("TEM-bookmarks.json"),
        );
        self.picker = Some(cx.spawn(async move |view, cx| {
            let saved = match dest.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move { exchange::export(&path, &book).is_ok() })
                        .await
                }
                Ok(Ok(None)) => return,
                _ => false,
            };
            let _ = view.update(cx, |this, cx| {
                if saved {
                    this.list(cx);
                    this.notice = Some(tr("已导出书签 JSON。", "Bookmarks exported as JSON."));
                } else {
                    this.error = Some(tr(
                        "无法导出。请确认有书签或分组，选择新的文件名。",
                        "Cannot export. Check for bookmarks or groups and choose a new filename.",
                    ));
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn backup_actions(&self, cx: &mut Context<Self>) -> Div {
        let unlocked = vault::active(cx).is_some();
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_2()
            .py_2()
            .border_t_1()
            .border_color(rgb(BORDER))
            .flex_none()
            .text_size(px(12.))
            .gap_1()
            .flex_wrap()
            .child(
                button(
                    if unlocked {
                        tr("锁定凭据库", "Lock Vault")
                    } else {
                        tr("凭据库", "Vault")
                    },
                    false,
                )
                .on_click(cx.listener(|this, _, w, cx| {
                    if vault::active(cx).is_some() {
                        vault::activate(None, cx);
                        this.notice = Some(tr("凭据库已锁定。", "Vault locked."));
                        cx.notify();
                    } else {
                        let action = if matches!(this.vault_path().try_exists(), Ok(false)) {
                            Action::Create
                        } else {
                            Action::Unlock
                        };
                        this.show_protected(action, w, cx);
                    }
                })),
            )
            .child(
                button(tr("导入", "Import"), false)
                    .on_click(cx.listener(|this, _, w, cx| this.import(w, cx))),
            )
            .child(
                button(tr("导出", "Export"), false).on_click(
                    cx.listener(|this, _, w, cx| this.show_protected(Action::Export, w, cx)),
                ),
            )
    }

    pub(super) fn show_protected(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mode(Mode::Vault(action), cx);
        self.focus_field(Field::Master);
        w.focus(&self.focus, cx);
        w.notify_text_input_changed(&self.focus);
    }

    pub(super) fn vault_action(&self) -> Option<Action> {
        if let Mode::Vault(action) = self.mode
            && !self.protected.busy
        {
            Some(action)
        } else {
            None
        }
    }

    pub(super) fn vault_cycle(&mut self, action: Action) {
        let field = if action.needs_confirmation() && self.cursor.field() == Field::Master {
            Field::Confirm
        } else {
            Field::Master
        };
        self.focus_field(field);
    }

    fn choose_keys(&mut self, cx: &mut Context<Self>) {
        let files = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(
                tr(
                    "选入书签引用的私钥",
                    "Include private keys referenced by bookmarks",
                )
                .into(),
            ),
        });
        self.picker = Some(cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(keys))) = files.await {
                let _ = view.update(cx, |this, cx| {
                    this.protected.keys = keys;
                    cx.notify();
                });
            }
        }));
    }

    pub(super) fn protected_view(
        &self,
        action: Action,
        cx: &mut Context<Self>,
    ) -> (&'static str, Div) {
        let title = match action {
            Action::Create => tr("创建加密凭据库", "Create Encrypted Vault"),
            Action::Unlock => tr("解锁凭据库", "Unlock Vault"),
            Action::Export => tr("导出用户数据", "Export User Data"),
            Action::Preview => tr("打开加密备份", "Open Encrypted Backup"),
            Action::Restore => tr("恢复用户数据", "Restore User Data"),
        };
        if self.protected.busy {
            return (title, div().child(tr("正在处理，请稍候…", "Working…")));
        }
        let mut body = div().flex().flex_col().gap_2();
        if action == Action::Preview {
            body = body.child(self.source_label()).child(tr(
                "输入导出时设置的备份密码。预览不会更改本机数据。",
                "Use the password set when exporting. Preview leaves local data unchanged.",
            ));
        }
        if action == Action::Restore {
            body = self.restore_preview(cx);
            if !self.accepts_password() {
                return (title, body);
            }
        }
        if action == Action::Export {
            let n = self.protected.keys.len();
            body = body
                .child(tr(
                    "完整备份包括书签、分组、已保存的凭据、主机公钥及应用设置。排除日志和缓存。",
                    "Back up bookmarks, groups, saved credentials, trusted host keys and settings. Logs and caches are excluded.",
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(button(tr("选入私钥…", "Include Keys…"), false).on_click(cx.listener(|this, _, _, cx| this.choose_keys(cx))))
                        .child(tr(format!("已选 {n} 个外部私钥文件"), format!("{n} external key files selected")))
                        .when(n > 0, |d| {
                            d.child(button(tr("清空", "Clear"), false).on_click(cx.listener(|this, _, _, cx| {
                                this.protected.keys.clear();
                                cx.notify();
                            })))
                        }),
                )
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .child(tr(
                            "自动包含书签引用的 TEM 内部私钥。外部私钥需手动选入，否则仅保存路径。",
                            "Includes TEM-managed keys used by bookmarks. For external keys, only paths are saved unless you select the files.",
                        )),
                );
            for key in self.protected.keys.iter().take(4) {
                body = body.child(
                    div()
                        .text_size(px(12.))
                        .truncate()
                        .text_ellipsis_start()
                        .child(key.display().to_string()),
                );
            }
            if vault::active(cx).is_none() && self.vault_path().exists() {
                body = body.child(div().text_color(rgb(0xe7b777)).child(tr(
                    "请先从书签面板解锁凭据库，再进行完整备份。",
                    "Unlock the vault in Bookmarks before making a full backup.",
                )));
            }
        }
        let label = match action {
            Action::Export | Action::Preview => tr("备份密码", "Password"),
            Action::Restore => tr("新主密码", "New master"),
            _ => tr("主密码", "Password"),
        };
        body = body.child(self.line(
            Field::Master,
            label,
            match action {
                Action::Unlock => tr("输入主密码", "Enter master password"),
                Action::Preview => tr("输入备份密码", "Enter backup password"),
                _ => tr("至少 12 个字符", "At least 12 characters"),
            },
            cx,
        ));
        if action.needs_confirmation() {
            body = body
                .child(self.line(
                    Field::Confirm,
                    tr("确认密码", "Confirm"),
                    tr("再次输入密码", "Re-enter password"),
                    cx,
                ))
                .child(div().text_color(rgb(MUTED)).child(tr(
                    "请妥善保管密码，TEM 无法找回。",
                    "Keep your password safe. TEM cannot recover it.",
                )));
        }
        if action == Action::Export {
            body = body.child(
                div()
                    .mt_1()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(button(tr("仅导出书签 JSON（未加密）", "Bookmarks Only · Unencrypted JSON"), false).on_click(cx.listener(|this, _, _, cx| this.export_json(cx))))
                    .child(div().text_size(px(12.)).mt_1().text_color(rgb(MUTED)).child(tr(
                        "包含主机、账号及私钥路径，不含凭据和密钥内容。",
                        "Includes hosts, usernames and key paths. Excludes credentials and key contents.",
                    ))),
            );
        }
        (title, body)
    }

    pub(super) fn submit_protected(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.vault_action() != Some(action) {
            return;
        }
        let form = &self.protected;
        let current = vault::active(cx);
        self.error = if action == Action::Export && current.is_none() && self.vault_path().exists()
        {
            Some(tr("请先解锁凭据库。", "Unlock the vault first."))
        } else if !self.accepts_password() {
            None
        } else if form.password.trim().is_empty() {
            Some(tr("请输入密码。", "Enter a password."))
        } else if action.needs_confirmation() && form.password.chars().count() < 12 {
            Some(tr(
                "新密码至少 12 个字符。",
                "New passwords must have at least 12 characters.",
            ))
        } else if action.needs_confirmation() && form.password != form.confirm {
            Some(tr("两次输入的密码不一致。", "Passwords do not match."))
        } else {
            None
        };
        cx.notify();
        if self.error.is_some() {
            return;
        }
        if action == Action::Preview {
            return self.decrypt_backup(cx);
        }
        if action == Action::Restore {
            return self.apply_backup(cx);
        }
        let path = self.vault_path();
        let root = self.book.as_ref().unwrap().directory().to_owned();
        let form = std::mem::take(&mut self.protected);
        self.focus_field(Field::Master);
        self.protected.busy = true;
        let dest = (action == Action::Export).then(|| {
            cx.prompt_for_new_path(
                &dirs::document_dir().unwrap_or_default(),
                Some("TEM-backup.tem"),
            )
        });
        self.picker = Some(cx.spawn(async move |view, cx| {
            let dest = if let Some(file) = dest {
                match file.await {
                    Ok(Ok(Some(p))) => Some(p),
                    response => {
                        let _ = view.update(cx, |this, cx| {
                            this.protected.busy = false;
                            if !matches!(response, Ok(Ok(None))) {
                                this.error = Some(tr("无法选择备份路径。", "Could not select a destination."));
                            }
                            cx.notify();
                        });
                        return;
                    }
                }
            } else {
                None
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    match action {
                        Action::Create => CredentialsVault::create(path, &form.password).map(Some),
                        Action::Unlock => CredentialsVault::open(path, &form.password).map(Some),
                        Action::Export => archive::export(&root, &dest.unwrap(), &form.password, &form.keys, current.as_deref()).map(|_| None),
                        Action::Preview | Action::Restore => unreachable!(),
                    }
                })
                .await;
            let _ = view.update(cx, |this, cx| {
                this.protected.busy = false;
                match result {
                    Ok(store) => {
                        this.list(cx);
                        if store.is_some() {
                            vault::activate(store, cx);
                            this.notice = Some(tr("凭据库已解锁，退出 TEM 时锁定。", "Vault unlocked until you lock it or quit TEM."));
                        } else {
                            this.notice = Some(tr("已导出加密备份。", "Encrypted backup exported."));
                        }
                    }
                    Err(_) => {
                        this.error = Some(match action {
                            Action::Create => tr("未能创建凭据库。请检查权限或已有文件。", "Could not create the vault. Check permissions and existing files."),
                            Action::Unlock => tr("密码不正确或凭据库已损坏。", "Incorrect password or damaged vault."),
                            Action::Export => tr(
                                "导出失败。请选择新文件名，并检查所选私钥、权限和凭据库。",
                                "Export failed. Choose a new filename and check keys, permissions and the vault.",
                            ),
                            Action::Preview | Action::Restore => unreachable!(),
                        })
                    }
                }
                cx.notify();
            });
        }));
    }
}
