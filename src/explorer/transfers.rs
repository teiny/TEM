//! One explicit batch at a time, owned by the SSH session that started it.
mod document;
mod drop_files;
use crate::appearance::{px, rgb};
use async_channel::{Receiver, Sender};
use document::Document;
use gpui::{
    Context, Div, Pixels, Stateful, Task, UniformListScrollHandle, WeakEntity, Window, div,
    prelude::*, relative, uniform_list,
};
use std::{path::PathBuf, rc::Rc};

use super::{
    Layout, Location, Pane, Side,
    icons::{Icon, icon},
    view::{Hint, size_label},
};
use crate::{
    Tem,
    frame::{ACCENT, BORDER, CHROME},
    i18n::tr,
    preferences::files::{Conflict, DoubleClick, Files},
    ssh::{Batch, Direction, RemoteShell, TransferError, TransferEvent},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Waiting,
    Copying,
    Committing,
    Verifying,
    Finished(Result<(), TransferError>),
}

struct Item {
    target: Option<String>,
    // Always relative to the original selection, with server-style separators.
    path: String,
    directory: bool,
    bytes: u64,
    total: Option<u64>,
    state: State,
    digest: Option<[u8; 32]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Recovery {
    Retry,
    Verify,
}

impl Item {
    fn queued(path: String, directory: bool, total: Option<u64>) -> Self {
        Self {
            target: None,
            path,
            directory,
            bytes: 0,
            total: if directory { None } else { total },
            state: State::Waiting,
            digest: None,
        }
    }

    fn recovery(&self) -> Option<Recovery> {
        if self.directory {
            return None;
        }
        match self.state {
            State::Finished(Err(TransferError::Uncertain)) => self.digest.map(|_| Recovery::Verify),
            State::Finished(Err(
                TransferError::Exists
                | TransferError::Cancelled
                | TransferError::InvalidName
                | TransferError::NameCollision
                | TransferError::Skipped
                | TransferError::TooLarge,
            )) => None,
            State::Finished(Err(_)) => Some(Recovery::Retry),
            _ => None,
        }
    }
}

// A retry belongs to the original pair of directories, even after browsing away.
struct Route {
    direction: Direction,
    local: PathBuf,
    remote: String,
}

impl Route {
    fn batch(&self, items: &[Item]) -> Batch {
        Batch {
            document: false,
            conflict: Files::current().conflict,
            direction: self.direction,
            local: self.local.clone(),
            remote: self.remote.clone(),
            names: items.iter().map(|item| item.path.clone()).collect(),
            folders: items
                .iter()
                .enumerate()
                .filter_map(|(index, item)| item.directory.then_some(index))
                .collect(),
            parents: Vec::new(),
            verify: None,
        }
    }

    fn destination(&self) -> Location {
        match self.direction {
            Direction::Upload => Location::Remote(self.remote.clone()),
            Direction::Download => Location::Local(self.local.clone()),
        }
    }

    fn target(&self, path: &str) -> Location {
        if path.is_empty() {
            return self.destination();
        }
        match self.direction {
            Direction::Upload => {
                Location::Remote(format!("{}/{path}", self.remote.trim_end_matches('/')))
            }
            Direction::Download => Location::Local(
                self.local
                    .join(path.replace('/', std::path::MAIN_SEPARATOR_STR)),
            ),
        }
    }
}

struct Pump {
    _task: Task<()>,
    events: Receiver<TransferEvent>,
    single: Option<usize>,
}

#[derive(Default)]
pub(crate) struct Transfers {
    document: Option<Document>,
    notice: Option<super::DirectoryMessage>,
    items: Vec<Item>,
    route: Option<Rc<Route>>,
    conflict: Option<(usize, Sender<bool>)>,
    expanded: bool,
    succeeded: usize,
    finished: usize,
    scroll: UniformListScrollHandle,
    cancel: Option<Sender<()>>,
    pump: Option<Pump>,
}

const HEADER: f32 = 34.;
const ROW: f32 = 29.;

impl Transfers {
    pub(super) fn height(&self, height: Pixels) -> Pixels {
        if self.items.is_empty() {
            return px(0.);
        }
        let rows = if self.expanded {
            self.items.len().min(5)
        } else {
            0
        };
        px(HEADER + rows as f32 * ROW).min((height * 0.38).max(px(HEADER)))
    }

    pub(crate) fn is_running(&self) -> bool {
        self.pump.is_some()
    }

    #[cfg(all(test, windows))]
    pub(super) fn all_succeeded(&self) -> bool {
        !self.items.is_empty() && self.succeeded == self.items.len()
    }

    #[cfg(all(test, windows))]
    pub(super) fn has_partial_progress(&self) -> bool {
        self.items.iter().any(|item| {
            item.state == State::Copying
                && item.bytes > 0
                && item.total.is_some_and(|n| item.bytes < n)
        })
    }

    #[cfg(all(test, windows))]
    pub(super) fn index_of(&self, path: &str) -> Option<usize> {
        self.items.iter().position(|item| item.path == path)
    }

    #[cfg(all(test, windows))]
    pub(super) fn result(&self, index: usize) -> Option<Result<(), TransferError>> {
        match self.items.get(index)?.state {
            State::Finished(result) => Some(result),
            _ => None,
        }
    }

    pub(super) fn conflict(&self) -> Option<usize> {
        self.conflict.as_ref().map(|(index, _)| *index)
    }

    fn decide(&mut self, reply: &Sender<bool>, overwrite: bool) {
        // A click on a previous conflict must not approve the next file.
        if self.cancel.is_some()
            && let Some((_, pending)) = &self.conflict
            && pending.same_channel(reply)
        {
            self.conflict = None;
            let _ = reply.try_send(overwrite);
        }
    }

    fn single(&mut self, index: usize, action: Recovery) -> Option<Batch> {
        if self.is_running() {
            return None;
        }
        let route = self.route.as_ref()?;
        let item = self.items.get_mut(index)?;
        if item.recovery() != Some(action) {
            return None;
        }
        // Retrying a nested file must not rescan its folder or flatten the path.
        if action == Recovery::Retry {
            item.target = None;
        }
        let mut parts = item.target.as_ref().unwrap_or(&item.path).split('/');
        let leaf = parts.next_back()?.to_owned();
        match action {
            Recovery::Retry => {
                item.bytes = 0;
                item.total = None;
                item.digest = None;
                item.state = State::Waiting;
            }
            Recovery::Verify => item.state = State::Verifying,
        }
        self.finished -= 1;
        Some(Batch {
            document: self.document.is_some(),
            conflict: if self.document.is_some() {
                Conflict::Ask
            } else {
                Files::current().conflict
            },
            direction: route.direction,
            local: route.local.clone(),
            remote: route.remote.clone(),
            names: vec![leaf],
            parents: parts.map(str::to_owned).collect(),
            folders: Vec::new(),
            verify: item.digest,
        })
    }

    fn apply(&mut self, event: TransferEvent, single: Option<usize>) {
        // A one-file operation always reports index zero on the wire.
        let row = |index| single.unwrap_or(index);
        match event {
            TransferEvent::Renamed { index, path } => {
                self.items[row(index)].target = Some(path);
            }
            TransferEvent::Discovered {
                index,
                path,
                directory,
            } => {
                if single.is_none() && index == self.items.len() {
                    self.items.push(Item::queued(path, directory, None));
                }
            }
            TransferEvent::Conflict { index, reply } => {
                let index = row(index);
                self.conflict = Some((index, reply));
                self.expanded = true;
                self.scroll
                    .scroll_to_item(index, gpui::ScrollStrategy::Nearest);
            }
            TransferEvent::Progress {
                index,
                bytes,
                total,
            } => {
                let index = row(index);
                let item = &mut self.items[index];
                if item.state == State::Waiting {
                    self.scroll
                        .scroll_to_item(index, gpui::ScrollStrategy::Nearest);
                }
                item.bytes = bytes;
                item.total = total.or(item.total);
                item.state = State::Copying;
            }
            TransferEvent::Committing { index, digest } => {
                let item = &mut self.items[row(index)];
                item.digest = Some(digest);
                item.state = State::Committing;
            }
            TransferEvent::Verifying { index } => self.items[row(index)].state = State::Verifying,
            TransferEvent::Finished { index, mut result } => {
                let index = row(index);
                let item = &mut self.items[index];
                // A failed read-only check says nothing about the original commit.
                if item.state == State::Verifying && result.is_err() {
                    result = Err(TransferError::Uncertain);
                }
                if self.conflict.as_ref().is_some_and(|(i, _)| *i == index) {
                    self.conflict = None;
                }
                item.state = State::Finished(result);
                self.finished += 1;
                self.succeeded += usize::from(result.is_ok());
            }
        }
    }

    pub(crate) fn stop(&mut self) {
        let cancelled = self.is_running() && self.cancel.is_none();
        // Reconnection may arrive before the last GPUI update. Stop new sends
        // and account for any queued commit proofs and acknowledgements first.
        if let Some(pump) = self.pump.take() {
            pump.events.close();
            while let Ok(event) = pump.events.try_recv() {
                self.apply(event, pump.single);
            }
        }
        self.cancel = None;
        self.conflict = None;
        for item in &mut self.items {
            let error = match item.state {
                State::Finished(_) => continue,
                State::Committing | State::Verifying => TransferError::Uncertain,
                _ if cancelled => TransferError::Cancelled,
                State::Waiting | State::Copying => TransferError::Disconnected,
            };
            item.state = State::Finished(Err(error));
            self.finished += 1;
        }
    }

    fn dispatch(
        &mut self,
        shell: &RemoteShell,
        batch: Batch,
        single: Option<usize>,
        cx: &mut Context<Tem>,
    ) {
        let parent = batch.parents.join("/");
        let Ok((events, cancel)) = shell.transfer(batch) else {
            self.stop();
            return;
        };
        self.cancel = Some(cancel);
        let pending = events.clone();
        let previous_successes = self.succeeded;
        let task = cx.spawn(async move |view, cx| {
            while let Ok(first) = events.recv().await {
                if view
                    .update(cx, |this, cx| {
                        let Some(remote) = &mut this.remote else {
                            return;
                        };
                        for event in std::iter::once(first)
                            .chain(std::iter::from_fn(|| events.try_recv().ok()).take(63))
                        {
                            remote.transfers.apply(event, single);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = view.update(cx, |this, cx| {
                this.finish_transfer(previous_successes, &parent, cx)
            });
        });
        self.pump = Some(Pump {
            _task: task,
            events: pending,
            single,
        });
    }
}

impl Tem {
    pub(super) fn can_transfer(&self, side: Side) -> bool {
        let Some(remote) = &self.remote else {
            return false;
        };
        let ready = |pane: &Pane| {
            pane.path.is_some() && pane.error.is_none() && pane.pending.is_none() && !pane.folded
        };
        let source = match side {
            Side::Local => &self.local_files,
            Side::Remote => &remote.files,
        };
        self.files_open
            && remote.active()
            && !remote.transfers.is_running()
            && !remote.transfers.edit_pending()
            && ready(&self.local_files)
            && ready(&remote.files)
            && !source.selected.is_empty()
    }

    pub(super) fn start_transfer(
        &mut self,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_transfer(side) {
            return;
        }
        let remote = self.remote.as_mut().unwrap();
        let (Some(Location::Local(local)), Some(Location::Remote(path))) =
            (&self.local_files.path, &remote.files.path)
        else {
            return;
        };
        let (source, direction) = match side {
            Side::Local => (&self.local_files, Direction::Upload),
            Side::Remote => (&remote.files, Direction::Download),
        };
        let items: Vec<_> = source
            .selected
            .iter()
            .map(|&i| {
                let entry = &source.entries[i];
                Item::queued(entry.name.clone(), entry.directory, entry.size)
            })
            .collect();
        let route = Route {
            direction,
            local: local.clone(),
            remote: path.clone(),
        };
        self.send_batch(route, items, None, window, cx);
    }

    fn send_batch(
        &mut self,
        route: Route,
        items: Vec<Item>,
        document: Option<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let overlay = self.layout(window).overlay;
        let Some(remote) = self
            .remote
            .as_mut()
            .filter(|r| r.active() && !r.transfers.is_running())
        else {
            return;
        };
        remote.files.notice = None;
        let mut batch = route.batch(&items);
        if document.is_some() {
            batch.document = true;
            batch.conflict = Conflict::Ask;
        }
        remote.transfers = Transfers {
            document,
            items,
            route: Some(Rc::new(route)),
            expanded: true,
            ..Default::default()
        };
        remote.transfers.dispatch(&remote.shell, batch, None, cx);
        if overlay {
            self.toggle_files(window, cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn recover(
        &mut self,
        route: &Rc<Route>,
        index: usize,
        action: Recovery,
        cx: &mut Context<Self>,
    ) {
        let Some(remote) = self.remote.as_mut().filter(|r| r.active()) else {
            return;
        };
        let queue = &mut remote.transfers;
        if queue
            .route
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, route))
            && let Some(batch) = queue.single(index, action)
        {
            queue.dispatch(&remote.shell, batch, Some(index), cx);
            cx.notify();
        }
    }

    fn finish_transfer(&mut self, previous_successes: usize, parent: &str, cx: &mut Context<Self>) {
        let Some(remote) = &mut self.remote else {
            return;
        };
        let active = remote.active();
        let queue = &mut remote.transfers;
        queue.stop();
        if queue.document.is_some() && queue.succeeded > previous_successes {
            queue.document_finished(cx);
        }
        // A nested retry updates its containing folder if it is still visible.
        // Never navigate back after the user browsed elsewhere mid-copy.
        let destination = queue.route.as_ref().map(|route| route.target(parent));
        let target = match &destination {
            Some(Location::Local(_)) if destination == self.local_files.path => Some(Side::Local),
            Some(Location::Remote(_)) if destination == remote.files.path && active => {
                Some(Side::Remote)
            }
            _ => None,
        };
        if let Some(side) =
            target.filter(|_| self.files_open && queue.succeeded > previous_successes)
        {
            self.refresh_files(side, cx);
        }
        cx.notify();
    }

    pub(crate) fn transfer_panel(&self, layout: &Layout, cx: &Context<Self>) -> Option<Div> {
        let queue = &self.remote.as_ref()?.transfers;
        let route = queue.route.as_ref()?;
        let title = match route.direction {
            Direction::Upload => tr("上传队列", "Uploads"),
            Direction::Download => tr("下载队列", "Downloads"),
        };
        let destination = if let Some((zh, en)) = queue.notice {
            tr(zh, en).to_owned()
        } else {
            route.destination().label()
        };
        let pending_edit = queue.edit_pending();
        let running = queue.is_running();
        let count = queue.items.len();
        let expanded = queue.expanded;
        let summary = if queue.conflict().is_some() && queue.cancel.is_some() {
            tr("等待确认", "Awaiting choice").into()
        } else if running {
            format!("{} / {count}", queue.finished)
        } else {
            tr(
                format!("成功 {} / {count}", queue.succeeded),
                format!("{} / {count} done", queue.succeeded),
            )
        };
        let header = div()
            .flex()
            .items_center()
            .h(px(HEADER - 1.))
            .flex_none()
            .pr_2()
            .gap_2()
            .child(
                div()
                    .id("toggle-transfers")
                    .cursor_pointer()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .h_full()
                    .gap_2()
                    .px_2()
                    .on_click(cx.listener(|tem, _, _, cx| {
                        if let Some(remote) = &mut tem.remote {
                            remote.transfers.expanded = !remote.transfers.expanded;
                            cx.notify();
                        }
                    }))
                    .child(icon(
                        if expanded { Icon::Down } else { Icon::Right },
                        14.,
                        0xcccccc,
                    ))
                    .child(
                        div()
                            .flex_none()
                            .h_full()
                            .flex()
                            .items_center()
                            .border_b_2()
                            .border_color(rgb(ACCENT))
                            .child(title),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(
                                if queue.conflict().is_some() || queue.finished > queue.succeeded {
                                    0xe7b777
                                } else {
                                    0x9cdcfe
                                },
                            ))
                            .child(summary),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_start()
                            .text_color(rgb(0x999999))
                            .child(if queue.notice.is_some() {
                                destination.clone()
                            } else {
                                format!("{}  {destination}", tr("目标", "To"))
                            }),
                    )
                    .tooltip(move |_, cx| cx.new(|_| Hint(destination.clone())).into()),
            )
            .when(running, |d| {
                d.child(
                    div()
                        .id("cancel-transfers")
                        .flex_none()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0x383838)))
                        .on_click(cx.listener(|tem, _, _, cx| {
                            if let Some(remote) = &mut tem.remote
                                && let Some(cancel) = remote.transfers.cancel.take()
                            {
                                let _ = cancel.try_send(());
                                cx.notify();
                            }
                        }))
                        .child(if queue.cancel.is_some() {
                            tr("取消传输", "Cancel")
                        } else {
                            tr("正在取消…", "Cancelling…")
                        }),
                )
            })
            .when(
                !running && pending_edit && self.remote.as_ref().is_some_and(|r| r.active()),
                |d| {
                    let route = route.clone();
                    d.child(
                        div()
                            .id("upload-edits")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .bg(rgb(0x0e639c))
                            .hover(|s| s.bg(rgb(0x1177bb)))
                            .on_click(cx.listener(move |tem, _, window, cx| {
                                tem.upload_edits(&route, window, cx)
                            }))
                            .child(tr("回传", "Send back")),
                    )
                },
            )
            .when(!running, |d| {
                let route = route.clone();
                d.child(
                    div()
                        .id("close-transfers")
                        .p_1()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0x383838)))
                        .on_click(cx.listener(move |tem, _, window, cx| {
                            tem.close_transfers(&route, window, cx)
                        }))
                        .child(icon(Icon::Close, 15., 0xcccccc)),
                )
            });
        let compact = layout.grid.cols < 48;
        let view = cx.weak_entity();
        Some(
            div()
                .flex_none()
                .h(layout.queue_height)
                .bg(rgb(CHROME))
                .border_t_1()
                .border_color(rgb(BORDER))
                .flex()
                .flex_col()
                .overflow_hidden()
                .text_color(rgb(0xdddddd))
                .text_size(px(12.))
                .child(header)
                .when(expanded, |d| {
                    d.child(
                        uniform_list("transfer-items", count, move |range, _, cx| {
                            let Some(view) = view.upgrade() else {
                                return Vec::new();
                            };
                            let Some(remote) = &view.read(cx).remote else {
                                return Vec::new();
                            };
                            range
                                .filter_map(|i| {
                                    remote.transfers.items.get(i).map(|item| {
                                        item.row(
                                            i,
                                            compact,
                                            &remote.transfers,
                                            remote.active(),
                                            view.downgrade(),
                                        )
                                    })
                                })
                                .collect()
                        })
                        .track_scroll(&queue.scroll)
                        .flex_1()
                        .min_h_0()
                        .w_full(),
                    )
                }),
        )
    }
}

fn button(label: &'static str, hint: &'static str, primary: bool) -> Stateful<Div> {
    div()
        .id(label)
        .flex_none()
        .min_w(px(48.))
        .px_2()
        .h(px(22.))
        .rounded_sm()
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgb(if primary { ACCENT } else { 0x383838 }))
        .hover(move |s| s.bg(rgb(if primary { 0x026ec1 } else { 0x484848 })))
        .text_color(rgb(0xffffff))
        .tooltip(move |_, cx| cx.new(|_| Hint(hint.into())).into())
        .child(label)
}

impl Item {
    fn tooltip(&self, route: &Route) -> String {
        let mut text = route
            .target(self.target.as_ref().unwrap_or(&self.path))
            .label();
        let hint = match self.state {
            State::Finished(Err(TransferError::NameCollision)) => Some(tr(
                "本地已有拼写不同但指向同一位置的名称，请检查大小写或更换目标目录。",
                "A different local name resolves to this path. Check its case or choose another destination.",
            )),
            State::Finished(Err(TransferError::NotDirectory)) => Some(tr(
                "路径中的目录缺失，或对应位置是文件或链接。",
                "A folder in the path is missing or has been replaced by a file or link.",
            )),
            State::Finished(Err(TransferError::Skipped)) => Some(tr(
                "已跳过链接或特殊文件，不会跟随链接。",
                "Link or special file skipped. Links are never followed.",
            )),
            State::Finished(Ok(())) if self.directory => Some(tr(
                "目标文件夹已就绪。请查看各文件的传输结果。",
                "Destination folder ready. Check individual files for transfer results.",
            )),
            _ => None,
        };
        if let Some(hint) = hint {
            text.push('\n');
            text.push_str(hint);
        }
        if self.directory && matches!(self.state, State::Finished(Err(_))) {
            text.push_str(tr(
                "\n如需重试，请重新选择该文件夹。",
                "\nTo retry, select the folder again.",
            ));
        }
        text
    }

    fn row(
        &self,
        index: usize,
        compact: bool,
        queue: &Transfers,
        active: bool,
        view: WeakEntity<Tem>,
    ) -> impl IntoElement + use<> {
        let conflict = queue
            .conflict
            .as_ref()
            .filter(|(i, _)| *i == index && active && queue.cancel.is_some());
        let recovery = self.recovery().filter(|_| active && !queue.is_running());
        let has_action = conflict.is_some() || recovery.is_some();
        let progress = self
            .total
            .filter(|&n| n > 0)
            .map(|n| (self.bytes as f32 / n as f32).min(1.));
        let (label, color) = match self.state {
            _ if conflict.is_some() => (tr("目标已存在", "File exists").into(), 0xe7b777),
            State::Committing => (tr("提交中", "Saving").into(), 0x75beff),
            State::Verifying => (tr("核实中", "Verifying").into(), 0x75beff),
            State::Waiting => (tr("等待中", "Queued").into(), 0x9d9d9d),
            State::Copying if self.total == Some(self.bytes) => {
                (tr("确认中", "Finalizing").into(), 0x75beff)
            }
            State::Copying => (
                progress.map_or_else(
                    || tr("传输中", "Transferring").into(),
                    |f| format!("{}%", (f * 100.).min(99.) as u8),
                ),
                0x75beff,
            ),
            State::Finished(Ok(())) if self.directory => {
                (tr("目录就绪", "Folder ready").into(), 0x73c991)
            }
            State::Finished(Ok(())) => (tr("已完成", "Done").into(), 0x73c991),
            State::Finished(Err(error)) => (message(error).into(), 0xe7b777),
        };
        let fraction = if self.state == State::Finished(Ok(())) {
            1.
        } else {
            progress.unwrap_or_default()
        };
        let route = queue.route.as_ref().unwrap().clone();
        let hint = self.tooltip(&route);
        let measure = !self.directory
            && !matches!(
                self.state,
                State::Finished(Err(TransferError::Skipped | TransferError::InvalidName))
            );
        let bytes = match (self.state, self.total) {
            (State::Waiting, Some(total)) => size_label(total),
            (State::Waiting, None) => String::new(),
            (State::Copying, Some(total)) if !compact => {
                format!("{} / {}", size_label(self.bytes), size_label(total))
            }
            _ => size_label(self.bytes),
        };
        div()
            .id(("transfer", index))
            .h(px(ROW))
            .w_full()
            .px_3()
            .gap_2()
            .flex()
            .items_center()
            .when(conflict.is_some(), |d| d.bg(rgb(0x37332b)))
            .when(conflict.is_none(), |d| d.hover(|s| s.bg(rgb(0x292929))))
            .tooltip(move |_, cx| cx.new(|_| Hint(hint.clone())).into())
            .when(!compact || !has_action, |d| {
                let (kind, color) = if self.directory {
                    (Icon::Folder, 0xe8b66a)
                } else {
                    (Icon::File, 0x9cdcfe)
                };
                d.child(icon(kind, 15., color))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(self.target.as_ref().map_or_else(
                        || self.path.clone(),
                        |path| format!("{} → {path}", self.path),
                    )),
            )
            .when(measure && (!has_action || !compact), |d| {
                d.child(div().flex_none().text_color(rgb(0xaaaaaa)).child(bytes))
            })
            .when(measure && !has_action, |d| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(if compact { 38. } else { 88. }))
                        .h(px(4.))
                        .bg(rgb(0x393939))
                        .rounded_sm()
                        .child(
                            div()
                                .h_full()
                                .rounded_sm()
                                .bg(rgb(color))
                                .w(relative(fraction)),
                        ),
                )
            })
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(color))
                    .min_w(px(if compact { 42. } else { 78. }))
                    .text_right()
                    .child(label),
            )
            .when_some(conflict, |mut d, (_, reply)| {
                for overwrite in [true, false] {
                    let action = if overwrite {
                        button(
                            tr("覆盖", "Overwrite"),
                            tr("仅替换此同名文件", "Replace only this file"),
                            false,
                        )
                    } else {
                        button(
                            tr("跳过", "Skip"),
                            tr(
                                "保留目标文件，继续下一项",
                                "Keep the existing file and continue",
                            ),
                            true,
                        )
                    };
                    let reply = reply.clone();
                    let view = view.clone();
                    d = d.child(action.on_click(move |event, _, cx| {
                        if event.click_count() == 1 {
                            let _ = view.update(cx, |tem, cx| {
                                if let Some(remote) = tem.remote.as_mut().filter(|r| r.active()) {
                                    remote.transfers.decide(&reply, overwrite);
                                    cx.notify();
                                }
                            });
                        }
                    }));
                }
                d
            })
            .when_some(recovery, |d, action| {
                let control = match action {
                    Recovery::Retry => button(
                        tr("重试", "Retry"),
                        tr(
                            "仅重试此文件，使用原目录",
                            "Retry only this file using the original folders",
                        ),
                        false,
                    ),
                    Recovery::Verify => button(
                        tr("核实", "Verify"),
                        tr(
                            "只读核对目标文件内容",
                            "Check the destination file without changing it",
                        ),
                        false,
                    ),
                };
                d.child(control.on_click(move |event, _, cx| {
                    if event.click_count() == 1 {
                        let _ = view.update(cx, |tem, cx| tem.recover(&route, index, action, cx));
                    }
                }))
            })
    }
}

fn message(error: TransferError) -> &'static str {
    match error {
        TransferError::Exists => tr("已跳过", "Skipped"),
        TransferError::Changed => tr("目标已变", "Target changed"),
        TransferError::Unsupported => tr("不支持原子覆盖", "Atomic overwrite unavailable"),
        TransferError::InvalidName => tr("名称无效", "Invalid name"),
        TransferError::NameCollision => tr("名称冲突", "Name conflict"),
        TransferError::NotDirectory => tr("路径非目录", "Not a folder"),
        TransferError::TooLarge => tr("超出递归限制", "Folder limit reached"),
        TransferError::Skipped => tr("跳过链接或特殊项", "Link or special item skipped"),
        TransferError::NotFile => tr("非普通文件", "Not a regular file"),
        TransferError::PermissionDenied => tr("权限不足", "Access denied"),
        TransferError::Disconnected => tr("已断开", "Disconnected"),
        TransferError::Timeout => tr("传输超时", "Timed out"),
        TransferError::Cancelled => tr("已取消", "Cancelled"),
        TransferError::Uncertain => tr("待核实", "Needs verification"),
        TransferError::Other => tr("传输失败", "Transfer failed"),
    }
}

#[cfg(test)]
mod tests;
