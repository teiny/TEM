use super::{
    Pane, Side,
    icons::{Icon, icon},
};
use crate::appearance::{px, rgb};
use crate::{
    PADDING, Page, Tem,
    frame::{self, ACCENT, BORDER, CHROME, FOREGROUND, MUTED, STATUS_HEIGHT},
    i18n::tr,
    preferences::files::{DoubleClick, Files, SizeUnit},
    screen::{BACKGROUND, GridSize},
};
use gpui::{
    Context, Div, MouseButton, Pixels, Size, Stateful, Window, anchored, deferred, div, prelude::*,
    uniform_list,
};
use std::rc::Rc;

const RAIL: f32 = 48.;
const PANEL: f32 = 280.;
pub(crate) const TAB: f32 = 35.;

pub(crate) struct Layout {
    pub rail: bool,
    pub overlay: bool,
    pub tab: bool,
    pub queue_height: Pixels,
    pub area: Size<Pixels>,
    pub grid: GridSize,
}

impl Layout {
    pub(crate) fn can_dock(width: Pixels) -> bool {
        width >= px(700.)
    }

    pub fn new(mut size: Size<Pixels>, open: bool, title_height: Pixels) -> Self {
        size.height -= title_height;
        let rail = size.width >= px(460.);
        let tab = rail && size.height >= px(300.);
        let overlay = open && !Self::can_dock(size.width);
        let mut width = size.width;
        if rail {
            width -= px(RAIL);
        }
        if open && !overlay {
            width -= px(PANEL);
        }
        let height = size.height - px(STATUS_HEIGHT + if tab { TAB } else { 0. });
        let pad = px(2. * PADDING);
        Self {
            rail,
            tab,
            overlay,
            queue_height: px(0.),
            area: gpui::size(width.max(px(0.)), height.max(px(0.))),
            grid: GridSize::fit(width - pad, height - pad),
        }
    }
}

pub(crate) struct Hint(pub(crate) String);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .max_w(px(450.))
            .rounded_sm()
            .shadow_md()
            .bg(rgb(0x252526))
            .border_1()
            .border_color(rgb(0x454545))
            .text_size(px(12.))
            .text_color(rgb(FOREGROUND))
            .child(self.0.clone())
    }
}

fn button(id: &'static str, kind: Icon, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(23.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x353535)))
        .tooltip(move |_, cx| cx.new(|_| Hint(label.to_owned())).into())
        .child(icon(kind, 16., FOREGROUND))
}

fn transfer_button(side: Side, selected: bool, enabled: bool, cx: &Context<Tem>) -> Stateful<Div> {
    let (kind, label, action) = match side {
        Side::Local => (
            Icon::Upload,
            tr("上传", "Upload"),
            tr("上传到当前远程目录", "Upload to the current remote folder"),
        ),
        Side::Remote => (
            Icon::Download,
            tr("下载", "Download"),
            tr("下载到当前本地目录", "Download to the current local folder"),
        ),
    };
    let hint = if enabled {
        action
    } else if selected {
        tr(
            "请先打开两端目录，并等待当前批次结束",
            "Open both folders and wait for the current batch to finish",
        )
    } else if cfg!(target_os = "macos") {
        tr(
            "单击选中文件或文件夹，按住 ⌘ 或 Shift 可多选",
            "Click files or folders to select. Hold ⌘ or Shift to select more",
        )
    } else {
        tr(
            "单击选中文件或文件夹，按住 Ctrl 或 Shift 可多选",
            "Click files or folders to select. Hold Ctrl or Shift to select more",
        )
    };
    let color = if enabled { 0xffffff } else { MUTED };
    div()
        .id("transfer")
        .w(px(tr(56., 88.)))
        .h(px(22.))
        .ml_1()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .rounded_sm()
        .text_size(px(12.))
        .text_color(rgb(color))
        .bg(rgb(if enabled { ACCENT } else { 0x292929 }))
        .tooltip(move |_, cx| cx.new(|_| Hint(hint.to_owned())).into())
        .when(enabled, |d| {
            d.cursor_pointer().hover(|s| s.bg(rgb(0x026ec1))).on_click(
                cx.listener(move |tem, _, window, cx| tem.start_transfer(side, window, cx)),
            )
        })
        .child(icon(kind, 15., color))
        .child(label)
}

fn activity(id: &'static str, kind: Icon, label: &'static str, active: bool) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .h(px(RAIL))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .border_l_2()
        .border_color(rgb(if active { ACCENT } else { CHROME }))
        .when(!active, |d| d.opacity(0.56).hover(|s| s.opacity(1.)))
        .tooltip(move |_, cx| cx.new(|_| Hint(label.to_owned())).into())
        .child(icon(kind, 24., 0xf0f0f0))
}

pub(super) fn size_label(bytes: u64) -> String {
    formatted_size(bytes, Files::current().unit)
}

pub(super) fn formatted_size(bytes: u64, unit: SizeUnit) -> String {
    let fixed = match unit {
        SizeUnit::Bytes => return format!("{bytes} B"),
        SizeUnit::Kb => Some((1024., "KB")),
        SizeUnit::Mb => Some((1048576., "MB")),
        SizeUnit::Gb => Some((1073741824., "GB")),
        SizeUnit::Auto => None,
    };
    if let Some((scale, label)) = fixed {
        let value = bytes as f64 / scale;
        return if bytes > 0 && value < 0.01 {
            format!("<0.01 {label}")
        } else {
            format!("{value:.2} {label}")
        };
    }
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut size = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB", "PB", "EB"] {
        if size < 1024. {
            break;
        }
        size /= 1024.;
        unit = next;
    }
    format!("{size:.1} {unit}")
}

fn rows(pane: &Pane, side: Side, cx: &Context<Tem>) -> impl IntoElement {
    let files = Files::current();
    let details = files.modified || files.permissions;
    let entries = pane.entries.clone();
    let selected = pane.selected.clone();
    let view = cx.weak_entity();
    uniform_list("entries", entries.len(), move |range, _, _| {
        range
            .map(|index| {
                let entry = &entries[index];
                let (kind, color) = if entry.symlink {
                    (Icon::Link, 0x75beff)
                } else if entry.directory {
                    (Icon::Folder, 0xe8b66a)
                } else {
                    (Icon::File, 0x9cdcfe)
                };
                let active = selected.contains(&index);
                let available = entry.directory || entry.symlink || entry.transferable;
                let label = if entry.transferable {
                    entry.name.clone()
                } else {
                    format!(
                        "{} · {}",
                        entry.name,
                        tr("此项不支持传输", "This item can’t be transferred")
                    )
                };
                let row_view = view.clone();
                let row_listing = entries.clone();
                let menu_view = view.clone();
                let menu_listing = entries.clone();
                div()
                    .id(("file", index))
                    .h(px(if details { 40. } else { 24. }))
                    .w_full()
                    .flex()
                    .items_center()
                    .pl(px(18.))
                    .pr_3()
                    .gap_2()
                    .when(available, |d| d.cursor_pointer())
                    .when(!available, |d| d.opacity(0.6))
                    .when(active, |d| d.bg(rgb(0x094771)))
                    .when(!active, |d| d.hover(|s| s.bg(rgb(0x2a2d2e))))
                    .tooltip(move |_, cx| cx.new(|_| Hint(label.clone())).into())
                    .on_click(move |event, window, cx| {
                        let modifiers = event.modifiers();
                        let additive = modifiers.secondary(cx);
                        let _ = row_view.update(cx, |tem, cx| {
                            let Some(pane) = tem.pane_mut(side) else {
                                return;
                            };
                            // A refresh can finish between painting a row and clicking it.
                            if !Rc::ptr_eq(&row_listing, &pane.entries) {
                                return;
                            }
                            let entry = &row_listing[index];
                            if event.click_count() == 2 && !additive && !modifiers.shift {
                                if entry.directory || entry.symlink {
                                    tem.activate_entry(side, index, cx);
                                    return;
                                }
                                if side == Side::Remote && entry.transferable {
                                    tem.remote_file(index, window, cx);
                                    return;
                                }
                            }
                            pane.select(index, additive, modifiers.shift);
                            cx.notify();
                        });
                    })
                    .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                        let _ = menu_view.update(cx, |tem, cx| {
                            let Some(pane) = tem.pane_mut(side) else {
                                return;
                            };
                            if Rc::ptr_eq(&menu_listing, &pane.entries)
                                && pane.select_for_menu(index)
                            {
                                pane.menu = Some(event.position);
                                window.focus(&tem.focus, cx);
                                cx.notify();
                            }
                        });
                    })
                    .child(icon(kind, 16., color))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_ellipsis_middle()
                                    .child(entry.name.clone()),
                            )
                            .when(details, |d| {
                                let mut metadata = Vec::new();
                                if files.modified {
                                    metadata.push(
                                        entry
                                            .modified
                                            .and_then(|t| {
                                                time::OffsetDateTime::from_unix_timestamp(t).ok()
                                            })
                                            .map(|t| {
                                                format!(
                                                    "{} {:02}:{:02}",
                                                    t.date(),
                                                    t.hour(),
                                                    t.minute()
                                                )
                                            })
                                            .unwrap_or_else(|| "—".into()),
                                    );
                                }
                                if files.permissions {
                                    metadata.push(match entry.permissions {
                                        None => "—".into(),
                                        Some(mode) if cfg!(windows) && side == Side::Local => {
                                            if mode & 0o200 != 0 {
                                                "RW".into()
                                            } else {
                                                "R".into()
                                            }
                                        }
                                        Some(mode) => format!("{:04o}", mode & 0o7777),
                                    });
                                }
                                d.child(
                                    div()
                                        .text_color(rgb(MUTED))
                                        .text_size(px(11.))
                                        .truncate()
                                        .child(metadata.join("   ")),
                                )
                            }),
                    )
                    .when_some(
                        entry
                            .size
                            .filter(|_| !files.hide_size && !entry.directory && !entry.symlink),
                        |d, size| {
                            d.child(
                                div()
                                    .flex_none()
                                    .text_color(rgb(MUTED))
                                    .text_size(px(11.))
                                    .child(formatted_size(size, files.unit)),
                            )
                        },
                    )
            })
            .collect()
    })
    .track_scroll(&pane.scroll)
    .flex_1()
    .min_h_0()
    .w_full()
}

#[derive(Clone, Copy)]
enum FileAction {
    OpenFolder(usize),
    OpenRemoteFile(usize),
    Transfer,
}

fn file_menu(
    pane: &Pane,
    side: Side,
    can_transfer: bool,
    cx: &Context<Tem>,
) -> Option<impl IntoElement> {
    let position = pane.menu?;
    let settings = Files::current();
    let action = |label: &'static str, enabled: bool, action: FileAction| {
        let entries = pane.entries.clone();
        let selected = pane.selected.clone();
        div()
            .id(label)
            .h(px(26.))
            .px_2()
            .flex()
            .items_center()
            .rounded_sm()
            .child(label)
            .when(!enabled, |d| d.text_color(rgb(MUTED)))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(0x04395e)))
                    .on_click(cx.listener(move |tem, _, window, cx| {
                        let Some(pane) = tem.pane_mut(side) else {
                            return;
                        };
                        // A menu drawn for an older listing or selection cannot act on a new one.
                        if pane.menu != Some(position)
                            || !Rc::ptr_eq(&entries, &pane.entries)
                            || !Rc::ptr_eq(&selected, &pane.selected)
                        {
                            return;
                        }
                        pane.menu = None;
                        match action {
                            FileAction::OpenFolder(index) => tem.activate_entry(side, index, cx),
                            FileAction::OpenRemoteFile(index) => tem.remote_file(index, window, cx),
                            FileAction::Transfer => tem.start_transfer(side, window, cx),
                        }
                        cx.notify();
                    }))
            })
    };
    let mut menu = div()
        .id("file-menu")
        .occlude()
        .min_w(px(182.))
        .p_1()
        .rounded_md()
        .shadow_lg()
        .bg(rgb(0x252526))
        .border_1()
        .border_color(rgb(BORDER))
        .on_mouse_down_out(cx.listener(move |tem, _, _, cx| {
            if let Some(pane) = tem.pane_mut(side) {
                pane.menu = None;
                cx.notify();
            }
        }));
    if pane.selected.len() == 1
        && let Some(&index) = pane.selected.first()
        && let Some(entry) = pane.entries.get(index)
    {
        if entry.directory {
            menu = menu.child(action(
                tr("打开文件夹", "Open Folder"),
                true,
                FileAction::OpenFolder(index),
            ));
        } else if side == Side::Remote && settings.double_click != DoubleClick::Download {
            let label = if settings.double_click == DoubleClick::Edit {
                tr("编辑文本", "Edit Text")
            } else {
                tr("预览文本", "Preview Text")
            };
            menu = menu.child(action(label, true, FileAction::OpenRemoteFile(index)));
        }
    }
    let transfer = match side {
        Side::Local => tr("上传到当前远程目录", "Upload to Remote Folder"),
        Side::Remote => tr("下载到当前本地目录", "Download to Local Folder"),
    };
    Some(deferred(
        anchored()
            .position(position)
            .snap_to_window()
            .child(menu.child(action(transfer, can_transfer, FileAction::Transfer))),
    ))
}

fn note(text: &'static str) -> Div {
    div().px_4().py_2().text_color(rgb(MUTED)).child(text)
}

fn section(side: Side, pane: &Pane, enabled: bool, cx: &Context<Tem>) -> impl IntoElement {
    let local = side == Side::Local;
    let mut header = div()
        .h(px(30.))
        .flex_none()
        .flex()
        .items_center()
        .pr_1()
        .child(
            div()
                .id("section")
                .h_full()
                .min_w_0()
                .overflow_hidden()
                .pl_1()
                .flex()
                .flex_1()
                .items_center()
                .gap_1()
                .cursor_pointer()
                .on_click(cx.listener(move |tem, _, _, cx| {
                    let Some(pane) = tem.pane_mut(side) else {
                        return;
                    };
                    pane.folded = !pane.folded;
                    pane.menu = None;
                    if !pane.folded && pane.pending.is_none() {
                        tem.reopen_files(side, cx);
                    }
                    cx.notify();
                }))
                .child(icon(
                    if pane.folded { Icon::Right } else { Icon::Down },
                    14.,
                    FOREGROUND,
                ))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(if local {
                            tr("本地", "Local")
                        } else {
                            tr("远程 · SFTP", "SFTP")
                        }),
                )
                .when(pane.error.is_none() && pane.pending.is_none(), |d| {
                    d.child(
                        div()
                            .ml_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(if pane.selected.is_empty() {
                                MUTED
                            } else {
                                0x75beff
                            }))
                            .text_size(px(11.))
                            .child(if pane.selected.is_empty() {
                                pane.entries.len().to_string()
                            } else {
                                let count = pane.selected.len();
                                tr(format!("已选 {count}"), format!("{count} selected"))
                            }),
                    )
                }),
        );
    let panel = div()
        .id(("pane", side as usize))
        .border_t_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_col()
        .min_h_0()
        .overflow_hidden();
    if pane.folded {
        return panel.flex_none().child(header);
    }
    let panel = panel.when(!local, |d| {
        d.drag_over::<gpui::ExternalPaths>(|s, _, _, _| s.bg(rgb(0x094771)))
            .on_drop(cx.listener(|tem, paths: &gpui::ExternalPaths, window, cx| {
                tem.drop_files(&paths.0, window, cx)
            }))
    });
    if local {
        header = header.child(
            button(
                "choose",
                Icon::Open,
                tr("选择本地目录", "Choose Local Folder"),
            )
            .on_click(cx.listener(|tem, _, _, cx| tem.choose_directory(cx))),
        );
    }
    let path = pane.path.as_ref();
    if let Some(super::Location::Remote(folder)) = path.filter(|_| pane.loaded.is_some()) {
        let folder = folder.clone();
        let selected = folder == Files::current().remote;
        header = header.child(
            button(
                "default-remote",
                if selected {
                    Icon::Check
                } else {
                    Icon::Bookmark
                },
                tr("设为远程默认目录", "Set as default remote folder"),
            )
            .on_click(cx.listener(move |tem, _, _, cx| {
                let mut settings = crate::preferences::current();
                settings.files.remote = folder.clone();
                if crate::preferences::set(settings).is_err() {
                    if let Some(pane) = tem.pane_mut(Side::Remote) {
                        pane.notice = Some(("未能保存目录。", "Could not save the folder."));
                    }
                } else {
                    cx.refresh_windows();
                }
                cx.notify();
            })),
        );
    }
    if path.and_then(|p| p.parent()).is_some() {
        header = header.child(
            button("up", Icon::Up, tr("上级目录", "Go Up One Level"))
                .on_click(cx.listener(move |tem, _, _, cx| tem.parent_directory(side, cx))),
        );
    }
    header = header
        .child(
            button("refresh", Icon::Refresh, tr("刷新目录", "Refresh Folder"))
                .on_click(cx.listener(move |tem, _, _, cx| tem.refresh_files(side, cx))),
        )
        .child(transfer_button(
            side,
            !pane.selected.is_empty(),
            enabled,
            cx,
        ));
    let panel = panel
        .flex_1()
        .child(header)
        .when_some(pane.notice, |d, (zh, en)| {
            d.child(note(tr(zh, en)).text_color(rgb(0xe7b777)))
        })
        .when_some(path, |d, p| {
            let full = p.label();
            d.child(
                div()
                    .id("path")
                    .px_3()
                    .h(px(23.))
                    .flex_none()
                    .text_color(rgb(MUTED))
                    .text_size(px(12.))
                    .truncate()
                    .text_ellipsis_start()
                    .child(full.clone())
                    .tooltip(move |_, cx| cx.new(|_| Hint(full.clone())).into()),
            )
        })
        .when(pane.skipped != 0, |d| {
            d.child(
                div()
                    .px_3()
                    .text_color(rgb(0xe7b777))
                    .text_size(px(12.))
                    .child(tr(
                        format!("已略过 {} 个无效文件名", pane.skipped),
                        if pane.skipped == 1 {
                            "Skipped one invalid file name".to_owned()
                        } else {
                            format!("Skipped {} invalid file names", pane.skipped)
                        },
                    )),
            )
        });
    if pane.pending.is_some() {
        panel.child(note(tr("正在读取目录…", "Loading folder…")))
    } else if let Some((zh, en)) = pane.error {
        panel.child(note(tr(zh, en)).text_color(rgb(0xe7b777)))
    } else if pane.entries.is_empty() {
        panel.child(note(tr("空目录", "Empty folder")))
    } else {
        panel
            .child(rows(pane, side, cx))
            .children(file_menu(pane, side, enabled, cx))
    }
}

impl Tem {
    pub(crate) fn layout(&self, window: &Window) -> Layout {
        let mut size = window.viewport_size();
        let queue_height = self
            .remote
            .as_ref()
            .map_or(px(0.), |r| r.transfers.height(size.height));
        size.height -= queue_height;
        let mut layout = Layout::new(size, self.sidebar_open(), frame::height(window));
        layout.queue_height = queue_height;
        layout
    }

    pub(crate) fn activity_bar(&self, cx: &Context<Self>) -> Div {
        div()
            .w(px(RAIL))
            .bg(rgb(CHROME))
            .flex_none()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(
                activity(
                    "files",
                    Icon::Files,
                    tr("资源管理器  Ctrl+Shift+E", "Explorer  Ctrl+Shift+E"),
                    self.files_open,
                )
                .on_click(cx.listener(|tem, _, w, cx| tem.toggle_files(w, cx))),
            )
            .child(
                activity(
                    "terminal",
                    Icon::Terminal,
                    tr("返回终端", "Focus Terminal"),
                    !self.sidebar_open()
                        && (self.remote.is_some() || matches!(self.page, Page::Terminal)),
                )
                .on_click(cx.listener(|tem, _, w, cx| tem.focus_terminal(w, cx))),
            )
            .child(
                activity(
                    "bookmarks",
                    Icon::Bookmark,
                    tr("主机书签  Ctrl+Shift+B", "Host Bookmarks  Ctrl+Shift+B"),
                    self.bookmarks.is_some(),
                )
                .on_click(cx.listener(|tem, _, window, cx| tem.open_bookmarks(window, cx))),
            )
            .child(div().flex_1())
            .when(self.workspace.is_some(), |d| {
                d.child(
                    activity(
                        "settings",
                        Icon::Settings,
                        tr("设置  Ctrl+,", "Settings  Ctrl+,"),
                        matches!(self.page, Page::Settings(_)),
                    )
                    .on_click(cx.listener(|tem, _, w, cx| tem.open_settings(w, cx))),
                )
            })
    }

    pub(crate) fn terminal_tab(&self) -> Div {
        let name = if self.remote.is_some() {
            tr("SSH 终端", "SSH Terminal")
        } else {
            self.shell_name.as_str()
        };
        div()
            .h(px(TAB))
            .flex_none()
            .bg(rgb(CHROME))
            .flex()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .px_4()
                    .bg(rgb(BACKGROUND))
                    .border_t_1()
                    .border_color(rgb(ACCENT))
                    .text_color(rgb(FOREGROUND))
                    .text_size(px(13.))
                    .child(icon(Icon::Terminal, 16., 0x75beff))
                    .child(div().truncate().child(name.to_owned())),
            )
            .child(
                div()
                    .flex_1()
                    .border_l_1()
                    .border_b_1()
                    .border_color(rgb(BORDER)),
            )
    }

    pub(crate) fn sidebar(&self, layout: &Layout, cx: &Context<Self>) -> Div {
        let panel = div()
            .w(px(PANEL))
            .max_w_full()
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .when(layout.overlay, |d| {
                d.absolute()
                    .top_0()
                    .left(px(if layout.rail { RAIL } else { 0. }))
                    .occlude()
                    .shadow_lg()
            })
            .bg(rgb(CHROME));
        if !self.files_open {
            // During editing the same entity renders the full-window dialog.
            // Keep its column reserved so no terminal has to reflow.
            return panel
                .overflow_hidden()
                .when(!self.bookmark_modal, |d| d.children(self.bookmarks.clone()));
        }
        let remote = match self.remote.as_ref() {
            Some(remote) if remote.active() => section(
                Side::Remote,
                &remote.files,
                self.can_transfer(Side::Remote),
                cx,
            )
            .into_any_element(),
            remote => div()
                .flex_none()
                .border_t_1()
                .border_color(rgb(BORDER))
                .px_4()
                .py_3()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(tr("远程 · SFTP", "Remote · SFTP")),
                )
                .when(remote.is_none_or(|r| r.ended()), |d| {
                    d.child(
                        div()
                            .id("connect")
                            .mt_2()
                            .flex()
                            .items_center()
                            .justify_center()
                            .py_1()
                            .bg(rgb(ACCENT))
                            .rounded_sm()
                            .hover(|s| s.bg(rgb(0x026ec1)))
                            .cursor_pointer()
                            .text_color(rgb(0xffffff))
                            .on_click(cx.listener(|tem, _, w, cx| {
                                if tem.remote.is_some() {
                                    tem.reconnect_ssh(w, cx);
                                } else {
                                    tem.focus_ssh_address(w, cx);
                                }
                            }))
                            .child(if remote.is_some() {
                                tr("重新连接 SSH", "Reconnect SSH")
                            } else {
                                tr("连接 SSH", "Connect to SSH Host")
                            }),
                    )
                })
                .when(remote.is_some_and(|r| !r.ended()), |d| {
                    d.child(note(tr("正在打开 SSH…", "Connecting to SSH…")))
                })
                .into_any_element(),
        };
        panel
            .text_size(px(13.))
            .text_color(rgb(FOREGROUND))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .h(px(TAB))
                    .flex_none()
                    .pl(px(20.))
                    .pr_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .child(tr("资源管理器", "Explorer"))
                    .child(
                        button(
                            "close-files",
                            Icon::Close,
                            tr("收起侧栏  Ctrl+Shift+E", "Hide Side Bar  Ctrl+Shift+E"),
                        )
                        .on_click(cx.listener(|tem, _, w, cx| tem.toggle_files(w, cx))),
                    ),
            )
            .child(section(
                Side::Local,
                &self.local_files,
                self.can_transfer(Side::Local),
                cx,
            ))
            .child(remote)
    }
}
