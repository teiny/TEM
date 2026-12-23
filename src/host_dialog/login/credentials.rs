use super::*;
use crate::bookmarks::vault::{self, CredentialsVault};
use sha2::{Digest, Sha256};
use std::{
    fmt::Write,
    path::Path,
    rc::Rc,
    sync::{Arc, Weak},
};

type Error = &'static str;
type Secret = Zeroizing<String>;
type Unlock = Weak<CredentialsVault>;
type Entry = (String, Zeroizing<Vec<u8>>);

fn unlock_hint() -> Error {
    tr("请在书签侧栏解锁凭据库。", "Unlock the vault in Bookmarks.")
}

fn same_unlock<T>(saved: &Weak<T>, current: Option<&Arc<T>>) -> bool {
    current.is_some_and(|vault| Weak::ptr_eq(saved, &Arc::downgrade(vault)))
}

#[derive(Default)]
pub(super) struct Controls {
    // Consent and filled secrets belong to one unlock. Never keep the vault alive.
    save: Option<Unlock>,
    filled: Option<Unlock>,
    notice: Option<&'static str>,
    pending: Option<Rc<()>>,
}

impl Controls {
    pub(super) fn edited(&mut self, replaces_all: bool) {
        self.pending = None;
        self.notice = None;
        // A partial edit can still contain bytes from the old unlock.
        if replaces_all {
            self.filled = None;
        }
    }

    fn secret_to_save(&self, bookmarked: bool, login: &Login) -> Option<Secret> {
        if !bookmarked || self.save.is_none() {
            return None;
        }
        let secret = match &login.credentials {
            Credentials::Password(password) => password,
            Credentials::PrivateKey { passphrase, .. } => passphrase,
        };
        (!secret.is_empty()).then(|| secret.clone())
    }

    fn hint(&self) -> &'static str {
        if let Some(notice) = self.notice {
            notice
        } else if self.save.is_some() {
            tr(
                "认证成功后将密码或非空私钥口令存入凭据库。",
                "After authentication, TEM saves the password or nonempty passphrase in the vault.",
            )
        } else {
            tr(
                "默认不保存。从凭据库填入后，仍需确认登录。",
                "Saving is off. Filling from the vault still requires you to confirm login.",
            )
        }
    }
}

// The key includes both endpoints and distinguishes a jump login from a
// destination login, even when they share a host and account. None means password.
#[derive(serde::Serialize)]
enum Scope<'a> {
    Direct,
    Jump(&'a str, &'a str, Option<&'a Path>),
    Via(&'a str, &'a str, Option<&'a Path>),
}

impl LoginForm {
    fn slot(&self, address: &str, scope: Scope<'_>) -> Result<String, Error> {
        let username = self.username.trim();
        if username.is_empty() || self.invalid_username {
            return Err(tr("请输入有效的用户名。", "Enter a valid username."));
        }
        let key = if self.use_key {
            Some(
                self.path
                    .as_deref()
                    .ok_or(tr("请先选择私钥。", "Choose a key first."))?,
            )
        } else {
            None
        };
        let identity = serde_json::to_vec(&(address, username, key, scope))
            .map_err(|_| tr("无法识别私钥路径。", "Cannot encode the key path."))?;
        let mut slot = String::from("tem://ssh/v1/");
        for byte in Sha256::digest(identity) {
            write!(&mut slot, "{byte:02x}").unwrap();
        }
        Ok(slot)
    }

    pub(super) fn check_vault(&mut self, cx: &gpui::App) -> Result<(), Error> {
        if self.credentials.pending.is_some() {
            return Err(tr("正在访问凭据库，请稍候。", "Please wait for the vault."));
        }
        if let Some(source) = &self.credentials.filled
            && !same_unlock(source, vault::active(cx).as_ref())
        {
            self.reset_identity();
            return Err(tr(
                "凭据库已锁定或更换，请重新填写。",
                "The vault was locked or replaced. Enter the credential again.",
            ));
        }
        Ok(())
    }

    fn begin_access(&mut self, forget: bool) -> Result<Rc<()>, Error> {
        if !forget && !self.secret.is_empty() {
            return Err(tr(
                "请先清空当前输入的密码或口令。",
                "Clear the password or passphrase first.",
            ));
        }
        if forget {
            self.credentials.save = None;
        }
        let id = Rc::new(());
        self.credentials.pending = Some(id.clone());
        self.credentials.notice = Some(tr("正在访问凭据库…", "Accessing the vault…"));
        self.error = None;
        Ok(id)
    }

    fn complete_access(
        &mut self,
        id: Rc<()>,
        source: Unlock,
        result: Result<Option<Secret>, Error>,
    ) {
        // An edit, a submit or an identity change invalidates the request.
        if !self
            .credentials
            .pending
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, &id))
        {
            return;
        }
        self.credentials.pending = None;
        self.credentials.notice = None;
        self.error = None;
        match result {
            Ok(Some(secret)) => {
                self.secret = secret;
                self.invalid_secret = false;
                self.focus(Field::Secret);
                self.credentials.filled = Some(source);
                self.credentials.notice = Some(tr(
                    "已从凭据库填入。请确认后登录。",
                    "Filled from the vault. Confirm with Log In.",
                ));
            }
            Ok(None) => {
                if self.credentials.filled.is_some() {
                    self.reset_identity();
                }
                self.credentials.notice =
                    Some(tr("已从凭据库删除。", "Credential removed from the vault."));
            }
            Err(error) => self.error = Some(error),
        }
    }
}

fn decode(username: &str, value: Option<Entry>) -> Result<Secret, Error> {
    let (account, bytes) = value.ok_or(tr(
        "凭据库里没有匹配的凭据。",
        "No matching credential in the vault.",
    ))?;
    let invalid = tr(
        "凭据无效或账号不匹配。",
        "Invalid credential or account mismatch.",
    );
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid)?;
    if account != username || text.is_empty() || text.chars().any(char::is_control) {
        return Err(invalid);
    }
    Ok(Zeroizing::new(text.to_owned()))
}

impl HostDialog {
    pub(in crate::host_dialog) fn credential_slot(&self) -> Result<String, Error> {
        let scope = match &self.route {
            Route::Direct => Scope::Direct,
            Route::Jump { destination, form } => {
                Scope::Jump(destination, form.username.trim(), form.path.as_deref())
            }
            Route::Via { hop, .. } => {
                Scope::Via(&hop.address, &hop.username, hop.key_path.as_deref())
            }
        };
        self.login.slot(&self.address, scope)
    }

    pub(super) fn pending_save(&self, login: &Login) -> Option<Save> {
        Some(Save {
            secret: self
                .login
                .credentials
                .secret_to_save(self.bookmarked, login)?,
            source: self.login.credentials.save.clone()?,
            slot: self.credential_slot().ok()?,
            username: login.username.clone(),
        })
    }

    pub(in crate::host_dialog) fn access_credential(
        &mut self,
        forget: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.bookmarked || !matches!(self.state, State::Login) {
            return;
        }
        let request = self.login.check_vault(cx).and_then(|_| {
            let vault = vault::active(cx).ok_or_else(unlock_hint)?;
            let slot = self.credential_slot()?;
            let id = self.login.begin_access(forget)?;
            Ok((vault, slot, id))
        });
        cx.notify();
        let (vault, slot, id) = match request {
            Ok(request) => request,
            Err(error) => {
                self.login.error = Some(error);
                return;
            }
        };
        let source = Arc::downgrade(&vault);
        let key = slot.clone();
        let operation = cx.background_executor().spawn(async move {
            if forget {
                vault.forget(&key).map(|_| None)
            } else {
                vault
                    .get(&key)
                    .map(|value| value.map(|(account, bytes)| (account, Zeroizing::new(bytes))))
            }
        });
        cx.spawn(async move |view, cx| {
            let result = operation.await;
            let _ = view.update_in(cx, |this, window, cx| {
                if !this.bookmarked
                    || !matches!(this.state, State::Login)
                    || this.credential_slot().as_ref() != Ok(&slot)
                {
                    return;
                }
                let result = match result {
                    _ if !same_unlock(&source, vault::active(cx).as_ref()) => Err(unlock_hint()),
                    Ok(_) if forget => Ok(None),
                    Ok(value) => decode(this.login.username.trim(), value).map(Some),
                    Err(_) if forget => Err(tr(
                        "无法从凭据库删除。",
                        "Cannot remove this credential from the vault.",
                    )),
                    Err(_) => Err(tr("无法读取凭据库。", "Cannot read the vault.")),
                };
                this.login.complete_access(id, source, result);
                window.notify_text_input_changed(&this.focus);
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(all(test, windows))]
    pub(in crate::host_dialog) fn credential_ready(&self, expected: &str) -> bool {
        matches!(self.state, State::Login)
            && self.login.error.is_none()
            && self.login.credentials.pending.is_none()
            && self.login.secret.as_str() == expected
    }

    pub(in crate::host_dialog) fn toggle_credential_save(&mut self, cx: &mut Context<Self>) {
        if !self.bookmarked
            || !matches!(self.state, State::Login)
            || self.login.credentials.pending.is_some()
        {
            return;
        }
        let controls = &mut self.login.credentials;
        controls.notice = None;
        self.login.error = None;
        if controls.save.take().is_none() {
            match vault::active(cx)
                .ok_or_else(unlock_hint)
                .and_then(|vault| self.credential_slot().map(|_| vault))
            {
                Ok(vault) => self.login.credentials.save = Some(Arc::downgrade(&vault)),
                Err(error) => self.login.error = Some(error),
            }
        }
        cx.notify();
    }

    pub(super) fn credential_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let save = self.login.credentials.save.is_some();
        let label = if save {
            tr("✓ 登录后存入凭据库", "✓ Save to Vault")
        } else {
            tr("登录后存入凭据库", "Save to Vault")
        };
        let toggle = button(label, save)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_credential_save(cx)));
        let read = button(tr("从凭据库填入", "Fill from Vault"), false)
            .on_click(cx.listener(|this, _, _, cx| this.access_credential(false, cx)));
        let forget = button(tr("忘记凭据", "Forget"), false)
            .on_click(cx.listener(|this, _, _, cx| this.access_credential(true, cx)));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(toggle)
                    .child(read)
                    .child(forget),
            )
            .child(
                div()
                    .text_color(rgb(0xababab))
                    .child(self.login.credentials.hint()),
            )
    }
}

pub(super) struct Save {
    source: Unlock,
    slot: String,
    username: String,
    secret: Secret,
}

impl Save {
    pub(super) fn write(self, window: &Window, cx: &gpui::App) {
        let write = vault::active(cx)
            .filter(|vault| same_unlock(&self.source, Some(vault)))
            .map(|vault| {
                cx.background_executor().spawn(async move {
                    vault.set(&self.slot, &self.username, &self.secret).is_ok()
                })
            });
        // The dialog goes away on login. A storage failure must not end the session.
        window
            .spawn(cx, async move |cx| {
                let warning = match write {
                    Some(task) => {
                        if task.await {
                            return;
                        }
                        tr(
                            "SSH 认证成功，但凭据库写入失败。",
                            "SSH authentication succeeded, but saving to the vault failed.",
                        )
                    }
                    None => tr(
                        "SSH 认证成功。凭据库已锁定或更换，未保存凭据。",
                        "SSH login succeeded. The vault was locked or replaced. Nothing was saved.",
                    ),
                };
                let _ = cx
                    .prompt(
                        gpui::PromptLevel::Warning,
                        warning,
                        None,
                        &[tr("确定", "OK")],
                    )
                    .await;
            })
            .detach();
    }
}

#[cfg(test)]
mod tests;
