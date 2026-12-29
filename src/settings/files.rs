use super::*;
use preferences::files::{Conflict, DoubleClick, Files, Local, SizeUnit, Sort};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OptionId {
    Local,
    Remote,
    Hidden,
    Refresh,
    Units,
    Columns,
    Sort,
    Conflict,
    DoubleClick,
    Drop,
}

impl OptionId {
    pub(super) const ALL: [Self; 10] = [
        Self::Local,
        Self::Remote,
        Self::Hidden,
        Self::Refresh,
        Self::Units,
        Self::Columns,
        Self::Sort,
        Self::Conflict,
        Self::DoubleClick,
        Self::Drop,
    ];

    pub(super) fn title(self) -> (&'static str, &'static str) {
        match self {
            Self::Local => ("本地起始目录", "Local starting folder"),
            Self::Remote => ("远程起始目录", "Remote starting folder"),
            Self::Hidden => ("隐藏文件", "Hidden files"),
            Self::Refresh => ("切换时自动刷新", "Refresh on switch"),
            Self::Units => ("文件大小单位", "File size units"),
            Self::Columns => ("文件列表显示列", "File list columns"),
            Self::Sort => ("目录排序", "Folder sorting"),
            Self::Conflict => ("同名文件冲突", "File conflicts"),
            Self::DoubleClick => ("双击远程文件", "Double-click remote files"),
            Self::Drop => ("拖放上传", "Drag and drop uploads"),
        }
    }

    pub(super) fn description(self) -> (&'static str, &'static str) {
        match self {
            Self::Local => (
                "首次打开文件面板时使用。目录不可用时回到主目录。",
                "Used when opening the panel for the first time. Falls back to Home if unavailable.",
            ),
            Self::Remote => (
                "书签目录优先。可粘贴绝对路径，或在远程面板将当前目录设为默认。",
                "Bookmarks take precedence. Paste an absolute path or set the default from the remote panel.",
            ),
            Self::Hidden => (
                "刷新后生效。传输文件夹时始终包含隐藏项。",
                "Takes effect on refresh. Folder transfers always include hidden items.",
            ),
            Self::Refresh => (
                "切换标签页或分屏、重新打开面板或展开目录时刷新列表。",
                "Reload on tab or pane switches, when reopening the panel or expanding a section.",
            ),
            Self::Units => (
                "每级按 1024 换算。自动模式按文件大小选择单位。",
                "Each unit is 1,024 times the previous one. Auto picks a unit per file.",
            ),
            Self::Columns => (
                "始终显示名称。修改时间按 UTC 显示。",
                "Names are always visible. Timestamps use UTC.",
            ),
            Self::Sort => (
                "刷新后生效。文件夹始终在前。",
                "Takes effect on refresh. Folders always come first.",
            ),
            Self::Conflict => (
                "上传和下载均适用。自动覆盖会替换已有文件，无法撤销。",
                "Applies to uploads and downloads. Overwrite permanently replaces existing files.",
            ),
            Self::DoubleClick => (
                "打开和编辑仅支持 2 MiB 以内的 UTF-8 文本。编辑后请在队列中手动回传。",
                "Open and Edit support UTF-8 text up to 2 MiB. Send edits back manually from the queue.",
            ),
            Self::Drop => (
                "从系统文件管理器拖到远程目录上传。",
                "Drop files from your file manager onto the remote panel to upload.",
            ),
        }
    }

    pub(super) fn keywords(self) -> &'static str {
        match self {
            Self::Local => "sftp directory home downloads 本地 主目录 下载",
            Self::Remote => "sftp directory login root bookmark 远程 根目录 登录 书签",
            Self::Hidden => "sftp dotfiles 点文件 隐藏",
            Self::Refresh => "sftp reload 刷新",
            Self::Units => "sftp bytes kb mb gb 字节",
            Self::Columns => "sftp name size modified permissions chmod 大小 名称 修改时间 权限",
            Self::Sort => "sftp name size modified asc desc 名称 大小 时间 升序 降序",
            Self::Conflict => "sftp ask skip rename overwrite 覆盖 跳过 询问 重命名",
            Self::DoubleClick => "sftp download open edit 下载 打开 编辑",
            Self::Drop => "sftp drag upload confirm 拖放 确认",
        }
    }

    pub(super) fn reset(self, s: &mut Settings) {
        let f = &mut s.files;
        let d = Files::default();
        match self {
            Self::Local => {
                f.local = d.local;
                f.custom_local.clear();
            }
            Self::Remote => f.remote.clear(),
            Self::Hidden => f.hide_hidden = d.hide_hidden,
            Self::Refresh => f.manual_refresh = d.manual_refresh,
            Self::Units => f.unit = d.unit,
            Self::Columns => {
                f.hide_size = d.hide_size;
                f.modified = d.modified;
                f.permissions = d.permissions;
            }
            Self::Sort => {
                f.sort = d.sort;
                f.descending = d.descending;
            }
            Self::Conflict => f.conflict = d.conflict,
            Self::DoubleClick => f.double_click = d.double_click,
            Self::Drop => f.upload_direct = d.upload_direct,
        }
    }

    pub(super) fn control(self, s: &Settings, cx: &Context<SettingsPage>) -> Div {
        let f = &s.files;
        let row = || div().flex().flex_wrap().items_center().gap_1();
        match self {
            Self::Local => row()
                .child(choices(
                    f.local,
                    [
                        (Local::Home, tr("主目录", "Home")),
                        (Local::Downloads, tr("下载", "Downloads")),
                    ],
                    |s, v| {
                        s.files.local = v;
                        s.files.custom_local.clear();
                    },
                    cx,
                ))
                .child(
                    button(tr("选择目录…", "Browse…"), f.local == Local::Custom)
                        .on_click(cx.listener(|_, _, _, cx| choose_folder(cx))),
                )
                .when(f.local == Local::Custom, |d| {
                    d.child(path_label(&f.custom_local))
                }),
            Self::Remote => row()
                .child(choices(
                    match f.remote.as_str() {
                        "" => Some(""),
                        "/" => Some("/"),
                        _ => None,
                    },
                    [
                        (Some(""), tr("登录目录", "Login folder")),
                        (Some("/"), tr("根目录", "Root")),
                    ],
                    |s, v| s.files.remote = v.unwrap_or_default().into(),
                    cx,
                ))
                .child(
                    button(tr("粘贴路径", "Paste path"), f.remote.len() > 1).on_click(cx.listener(
                        |page, _, _, cx| {
                            let mut s = preferences::current();
                            s.files.remote = cx
                                .read_from_clipboard()
                                .and_then(|item| item.text())
                                .unwrap_or_default();
                            if s.files.remote.is_empty() || s.files.validate().is_err() {
                                page.error = Some(
                                    tr(
                                        "请复制以 / 开头的绝对路径。",
                                        "Copy an absolute path starting with /.",
                                    )
                                    .into(),
                                );
                                cx.notify();
                                return;
                            }
                            page.save(s, cx);
                        },
                    )),
                )
                .when(f.remote.len() > 1, |d| d.child(path_label(&f.remote))),
            Self::Hidden => choices(
                f.hide_hidden,
                [(false, tr("显示", "Show")), (true, tr("隐藏", "Hide"))],
                |s, v| s.files.hide_hidden = v,
                cx,
            ),
            Self::Refresh => choices(
                f.manual_refresh,
                [(false, tr("自动", "Auto")), (true, tr("手动", "Manual"))],
                |s, v| s.files.manual_refresh = v,
                cx,
            ),
            Self::Units => choices(
                f.unit,
                [
                    (SizeUnit::Auto, tr("自动", "Auto")),
                    (SizeUnit::Bytes, "B"),
                    (SizeUnit::Kb, "KB"),
                    (SizeUnit::Mb, "MB"),
                    (SizeUnit::Gb, "GB"),
                ],
                |s, v| s.files.unit = v,
                cx,
            ),
            Self::Columns => row()
                .child(button(tr("名称", "Name"), true).opacity(0.7))
                .child(
                    button(tr("大小", "Size"), !f.hide_size).on_click(cx.listener(
                        |page, _, _, cx| {
                            let mut s = preferences::current();
                            s.files.hide_size = !s.files.hide_size;
                            page.save(s, cx);
                        },
                    )),
                )
                .child(
                    button(tr("修改时间", "Modified"), f.modified).on_click(cx.listener(
                        |page, _, _, cx| {
                            let mut s = preferences::current();
                            s.files.modified = !s.files.modified;
                            page.save(s, cx);
                        },
                    )),
                )
                .child(
                    button(tr("权限", "Permissions"), f.permissions).on_click(cx.listener(
                        |page, _, _, cx| {
                            let mut s = preferences::current();
                            s.files.permissions = !s.files.permissions;
                            page.save(s, cx);
                        },
                    )),
                ),
            Self::Sort => row()
                .child(choices(
                    f.sort,
                    [
                        (Sort::Name, tr("名称", "Name")),
                        (Sort::Size, tr("大小", "Size")),
                        (Sort::Modified, tr("修改时间", "Modified")),
                    ],
                    |s, v| s.files.sort = v,
                    cx,
                ))
                .child(choices(
                    f.descending,
                    [
                        (false, tr("升序", "Ascending")),
                        (true, tr("降序", "Descending")),
                    ],
                    |s, v| s.files.descending = v,
                    cx,
                )),
            Self::Conflict => choices(
                f.conflict,
                [
                    (Conflict::Ask, tr("询问", "Ask")),
                    (Conflict::Overwrite, tr("覆盖", "Overwrite")),
                    (Conflict::Skip, tr("跳过", "Skip")),
                    (Conflict::Rename, tr("自动重命名", "Auto rename")),
                ],
                |s, v| s.files.conflict = v,
                cx,
            ),
            Self::DoubleClick => choices(
                f.double_click,
                [
                    (DoubleClick::Download, tr("下载", "Download")),
                    (DoubleClick::Open, tr("打开", "Open")),
                    (DoubleClick::Edit, tr("编辑", "Edit")),
                ],
                |s, v| s.files.double_click = v,
                cx,
            ),
            Self::Drop => choices(
                f.upload_direct,
                [
                    (false, tr("先确认", "Confirm first")),
                    (true, tr("直接上传", "Upload directly")),
                ],
                |s, v| s.files.upload_direct = v,
                cx,
            ),
        }
    }
}

fn choose_folder(cx: &mut Context<SettingsPage>) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("选择本地目录", "Choose Local Folder").into()),
    });
    cx.spawn(async move |owner, cx| {
        let selected = paths.await;
        let _ = owner.update(cx, |page, cx| {
            let path = match selected {
                Ok(Ok(Some(mut paths))) => paths
                    .pop()
                    .and_then(|p| p.into_os_string().into_string().ok()),
                Ok(Ok(None)) => return,
                _ => None,
            };
            let mut s = preferences::current();
            s.files.local = Local::Custom;
            s.files.custom_local = path.unwrap_or_default();
            if s.files.validate().is_err() {
                page.error =
                    Some(tr("请选择有效的本地目录。", "Choose a valid local folder.").into());
                cx.notify();
                return;
            }
            page.save(s, cx);
        });
    })
    .detach();
}
