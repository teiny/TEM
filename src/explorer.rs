//! Directory browsing belongs to the active connection, independently of shell input.
#[cfg(all(test, windows))]
pub(crate) mod desktop_test;
mod icons;
#[cfg(all(test, windows))]
pub(crate) mod tab_test;
#[cfg(test)]
mod tests;
mod transfers;
mod view;

use std::{collections::BTreeSet, fs, io, path::PathBuf, rc::Rc};

use gpui::{Context, PathPromptOptions, Pixels, Point, Task, Window};

use crate::{
    Tem,
    i18n::tr,
    preferences::files::{Files, Sort},
    ssh::{FileError, RemoteListing, valid_name},
};

pub(crate) use icons::{Icon, icon};
pub(crate) use transfers::Transfers;
pub(crate) use view::{Hint, Layout, TAB};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Local,
    Remote,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Location {
    Local(PathBuf),
    // Always use server separators, including on Windows clients.
    Remote(String),
}

impl Location {
    fn parent(&self) -> Option<Self> {
        match self {
            Self::Local(path) => path.parent().map(|p| Self::Local(p.to_owned())),
            Self::Remote(path) => {
                let (parent, _) = path.trim_end_matches('/').rsplit_once('/')?;
                Some(Self::Remote(if parent.is_empty() {
                    "/".into()
                } else {
                    parent.to_owned()
                }))
            }
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Local(path) => path.to_string_lossy().into_owned(),
            Self::Remote(path) => path.clone(),
        }
    }
}

struct Entry {
    name: String,
    directory: bool,
    symlink: bool,
    transferable: bool,
    size: Option<u64>,
    modified: Option<i64>,
    permissions: Option<u32>,
    hidden: bool,
    // Keep the original OS path even if its display name is lossy.
    local_target: Option<PathBuf>,
}

struct Directory {
    path: Location,
    entries: Vec<Entry>,
    skipped: usize,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Order {
    hide_hidden: bool,
    sort: Sort,
    descending: bool,
}

impl Order {
    fn current() -> Self {
        let files = Files::current();
        Self {
            hide_hidden: files.hide_hidden,
            sort: files.sort,
            descending: files.descending,
        }
    }

    // Presentation only. Never filter the traversal of a selected folder.
    fn arrange(self, mut directory: Directory) -> Directory {
        if self.hide_hidden {
            directory
                .entries
                .retain(|e| !e.hidden && !e.name.starts_with('.'));
        }
        if self.sort != Sort::Name || self.descending {
            directory.entries.sort_by(|a, b| {
                b.directory.cmp(&a.directory).then_with(|| {
                    let order = match self.sort {
                        Sort::Name => a.name.cmp(&b.name),
                        Sort::Size => a.size.cmp(&b.size),
                        Sort::Modified => a.modified.cmp(&b.modified),
                    }
                    .then_with(|| a.name.cmp(&b.name));
                    if self.descending {
                        order.reverse()
                    } else {
                        order
                    }
                })
            });
        }
        directory
    }
}

#[cfg(unix)]
fn local_permissions(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode()
}

#[cfg(windows)]
fn local_permissions(meta: &fs::Metadata) -> u32 {
    if meta.permissions().readonly() {
        0o444
    } else {
        0o666
    }
}

fn local_directory(path: PathBuf) -> io::Result<Directory> {
    let mut entries = Vec::new();
    for file in fs::read_dir(&path)? {
        let file = file?;
        let kind = file.file_type()?;
        let directory = kind.is_dir();
        let symlink = kind.is_symlink();
        let name = file.file_name();
        let metadata = file.metadata().ok();
        #[cfg(windows)]
        let hidden = metadata.as_ref().is_some_and(|meta| {
            use std::os::windows::fs::MetadataExt;
            meta.file_attributes() & 2 != 0
        });
        #[cfg(not(windows))]
        let hidden = false;
        // A lossy display label might identify a different local file or folder.
        let transferable =
            (directory || kind.is_file()) && !symlink && name.to_str().is_some_and(valid_name);
        #[cfg(windows)]
        let transferable = transferable
            && metadata.as_ref().is_some_and(|meta| {
                use std::os::windows::fs::MetadataExt;
                // Some reparse points look like ordinary files or folders to FileType.
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            });
        entries.push(Entry {
            name: name.to_string_lossy().into_owned(),
            directory,
            symlink,
            transferable,
            hidden,
            size: metadata
                .as_ref()
                .filter(|_| kind.is_file())
                .map(|m| m.len()),
            modified: metadata.as_ref().and_then(|m| {
                Some(
                    m.modified()
                        .ok()?
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()?
                        .as_secs() as i64,
                )
            }),
            permissions: metadata.as_ref().map(local_permissions),
            local_target: (directory || symlink).then(|| file.path()),
        });
    }
    entries.sort_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(Directory {
        path: Location::Local(path),
        entries,
        skipped: 0,
    })
}

impl From<RemoteListing> for Directory {
    fn from(listing: RemoteListing) -> Self {
        let entries = listing
            .entries
            .into_iter()
            .map(|file| Entry {
                local_target: None,
                transferable: (file.regular || file.directory)
                    && !file.symlink
                    && valid_name(&file.name),
                name: file.name,
                directory: file.directory,
                symlink: file.symlink,
                size: file.size.filter(|_| file.regular),
                modified: file.modified.map(i64::from),
                permissions: file.permissions,
                hidden: false,
            })
            .collect();
        Self {
            path: Location::Remote(listing.path),
            entries,
            skipped: listing.skipped,
        }
    }
}

// A listing can finish on a worker thread or survive a language switch.
// Pick the translation when the panel renders.
type DirectoryMessage = (&'static str, &'static str);

fn local_message(error: io::Error) -> DirectoryMessage {
    match error.kind() {
        io::ErrorKind::PermissionDenied => (
            "没有权限读取此目录。",
            "You don’t have permission to read this folder.",
        ),
        io::ErrorKind::NotFound => (
            "目录不存在，请返回上级。",
            "Folder not found. Go up one level.",
        ),
        io::ErrorKind::NotADirectory => ("此路径不是目录。", "This path is not a folder."),
        _ => (
            "无法读取目录，请重新选择。",
            "Can’t read this folder. Choose another folder.",
        ),
    }
}

fn remote_message(error: FileError) -> DirectoryMessage {
    match error {
        FileError::ChannelDenied => (
            "服务器限制并发通道。可另开连接使用 SFTP，当前终端仍可用。",
            "The server limits concurrent channels. Try another connection for SFTP. Your SSH terminal is still available.",
        ),
        FileError::Unsupported => (
            "服务器未启用 SFTP。当前 SSH 终端仍可用。",
            "SFTP is unavailable on this server. You can still use the SSH terminal.",
        ),
        FileError::PermissionDenied => (
            "没有权限读取此远程目录。",
            "You don’t have permission to read this remote folder.",
        ),
        FileError::NotFound => (
            "远程目录不存在，请返回上级。",
            "Remote folder not found. Go up one level.",
        ),
        FileError::NotDirectory => ("此远程路径不是目录。", "This remote path is not a folder."),
        FileError::Disconnected => (
            "SFTP 通道已断开，请刷新重试。",
            "SFTP disconnected. Refresh to reconnect.",
        ),
        FileError::Timeout => (
            "读取远程目录超时，请刷新重试。",
            "Reading the remote folder timed out. Refresh to retry.",
        ),
        FileError::TooLarge => (
            "远程目录过大，文件列表超过 32 MiB。",
            "The remote file list exceeds 32 MiB.",
        ),
        FileError::Other => (
            "无法读取远程目录，请刷新重试。",
            "Can’t read this remote folder. Refresh to retry.",
        ),
    }
}

#[derive(Default)]
pub(super) struct Pane {
    notice: Option<DirectoryMessage>,
    loaded: Option<Order>,
    path: Option<Location>,
    entries: Rc<Vec<Entry>>,
    scroll: gpui::UniformListScrollHandle,
    skipped: usize,
    selected: Rc<BTreeSet<usize>>,
    anchor: Option<usize>,
    menu: Option<Point<Pixels>>,
    folded: bool,
    error: Option<DirectoryMessage>,
    // Dropping the pane cancels the callback and its SFTP receiver on disconnect.
    pending: Option<Task<()>>,
}

impl Pane {
    fn select(&mut self, index: usize, additive: bool, range: bool) {
        if !self
            .entries
            .get(index)
            .is_some_and(|entry| entry.transferable)
        {
            return;
        }
        if !additive {
            self.selected = Rc::default();
        }
        let selected = Rc::make_mut(&mut self.selected);
        if range {
            let anchor = *self.anchor.get_or_insert(index);
            selected.extend(
                (anchor.min(index)..=anchor.max(index)).filter(|&i| self.entries[i].transferable),
            );
        } else if additive && selected.remove(&index) {
            self.anchor = selected.last().copied();
        } else {
            selected.insert(index);
            self.anchor = Some(index);
        }
    }

    fn select_for_menu(&mut self, index: usize) -> bool {
        if !self.selected.contains(&index) {
            self.select(index, false, false);
        }
        self.selected.contains(&index)
    }
}

impl Tem {
    fn pane_mut(&mut self, side: Side) -> Option<&mut Pane> {
        match side {
            Side::Local => Some(&mut self.local_files),
            Side::Remote => self.remote.as_mut().map(|remote| &mut remote.files),
        }
    }

    pub(crate) fn close_file_menu(&mut self) -> bool {
        let local = self.local_files.menu.take().is_some();
        let remote = self
            .remote
            .as_mut()
            .is_some_and(|remote| remote.files.menu.take().is_some());
        local || remote
    }

    fn browse(&mut self, path: Location, cx: &mut Context<Self>) {
        let side = match &path {
            Location::Local(_) => Side::Local,
            Location::Remote(_) => Side::Remote,
        };
        let Some(pane) = self.pane_mut(side) else {
            return;
        };
        *pane = Pane {
            path: Some(path.clone()),
            ..Default::default()
        };

        let order = Order::current();
        let work = match path {
            Location::Local(path) => cx.background_executor().spawn(async move {
                local_directory(path)
                    .map(|d| order.arrange(d))
                    .map_err(local_message)
            }),
            Location::Remote(path) => {
                let Some(remote) = self.remote.as_ref().filter(|r| r.active()) else {
                    return;
                };
                let request = remote.shell.list(path);
                cx.background_executor().spawn(async move {
                    let receiver = request.map_err(remote_message)?;
                    receiver
                        .recv()
                        .await
                        .unwrap_or(Err(FileError::Disconnected))
                        .map(Directory::from)
                        .map(|d| order.arrange(d))
                        .map_err(remote_message)
                })
            }
        };
        let task = cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |this, cx| {
                let Some(pane) = this.pane_mut(side) else {
                    return;
                };
                pane.pending = None;
                match result {
                    Ok(directory) => {
                        pane.loaded = Some(order);
                        pane.path = Some(directory.path);
                        pane.entries = directory.entries.into();
                        pane.skipped = directory.skipped;
                    }
                    Err(message) => pane.error = Some(message),
                }
                cx.notify();
            });
        });
        self.pane_mut(side).unwrap().pending = Some(task);
        cx.notify();
    }

    fn refresh_files(&mut self, side: Side, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_mut(side) else {
            return;
        };
        if pane.folded {
            return;
        }
        let current = pane.path.clone();
        let path = current.unwrap_or_else(|| match side {
            Side::Local => Location::Local(Files::current().local_path()),
            Side::Remote => Location::Remote(
                Files::current()
                    .remote_path(
                        self.remote
                            .as_ref()
                            .map(|remote| remote.target.directory.as_str())
                            .unwrap_or(""),
                    )
                    .to_owned(),
            ),
        });
        self.browse(path, cx);
    }

    pub(super) fn remote_ready(&mut self, cx: &mut Context<Self>) {
        if self.files_open && self.remote.as_ref().is_some_and(|r| r.active()) {
            self.reopen_files(Side::Remote, cx);
        }
    }

    pub(crate) fn files_activated(&mut self, cx: &mut Context<Self>) {
        self.close_file_menu();
        self.reopen_files(Side::Local, cx);
        self.remote_ready(cx);
    }

    fn reopen_files(&mut self, side: Side, cx: &mut Context<Self>) {
        if self.pane_mut(side).is_some_and(|pane| {
            pane.pending.is_none()
                && (!Files::current().manual_refresh || pane.loaded != Some(Order::current()))
        }) {
            self.refresh_files(side, cx);
        }
    }

    pub(super) fn sidebar_open(&self) -> bool {
        self.files_open || self.bookmarks.is_some()
    }

    pub(super) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bookmarks.is_some() {
            self.open_bookmarks(window, cx);
        } else {
            self.toggle_files(window, cx);
        }
    }

    pub(super) fn toggle_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.page, crate::Page::Settings(_)) {
            return self.show_files(window, cx);
        }
        if self.dialog_open() {
            return;
        }
        self.set_files_open(!self.files_open, cx);
        window.focus(&self.focus, cx);
        window.invalidate_character_coordinates();
        cx.notify();
    }

    pub(crate) fn set_files_open(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.bookmarks = None;
        self.files_open = visible;
        if self.files_open {
            self.files_activated(cx);
        } else {
            self.close_file_menu();
            self.local_files.pending = None;
            if let Some(remote) = &mut self.remote {
                remote.files.pending = None;
                remote.shell.close_files();
            }
        }
        cx.notify();
    }

    fn activate_entry(&mut self, side: Side, index: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_mut(side) else {
            return;
        };
        let Some(entry) = pane.entries.get(index) else {
            return;
        };
        if !entry.directory && !entry.symlink {
            pane.select(index, false, false);
            cx.notify();
            return;
        }
        // Store the common remote prefix only once, even for very large listings.
        let path = match (&pane.path, &entry.local_target) {
            (Some(Location::Local(_)), Some(path)) => Location::Local(path.clone()),
            (Some(Location::Remote(base)), _) => {
                Location::Remote(format!("{}/{}", base.trim_end_matches('/'), entry.name))
            }
            _ => return,
        };
        self.browse(path, cx);
    }

    fn parent_directory(&mut self, side: Side, cx: &mut Context<Self>) {
        if let Some(path) = self
            .pane_mut(side)
            .and_then(|pane| pane.path.as_ref()?.parent())
        {
            self.browse(path, cx);
        }
    }

    fn choose_directory(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("选择本地目录", "Choose Local Folder").into()),
        });
        cx.spawn(async move |view, cx| {
            let paths = paths.await;
            let _ = view.update(cx, |this, cx| {
                if !this.files_open {
                    return;
                }
                match paths {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.browse(Location::Local(path), cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        this.local_files.error =
                            Some(("无法打开目录选择器。", "Can’t open the folder picker."));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}
