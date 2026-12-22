//! One explicit batch at a time, owned by the SSH session that started it.
use async_channel::Sender;
use gpui::{
    Context, Div, Pixels, Task, UniformListScrollHandle, Window, div, prelude::*, px, relative,
    rgb, uniform_list,
};

use super::{
    Layout, Location, Pane, Side,
    icons::{Icon, icon},
    view::{Hint, size_label},
};
use crate::{
    Tem,
    frame::{ACCENT, BORDER, CHROME},
    ssh::{Batch, Direction, TransferError, TransferEvent},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Waiting,
    Copying,
    Finished(Result<(), TransferError>),
}

struct Item {
    name: String,
    bytes: u64,
    total: Option<u64>,
    state: State,
}

#[derive(Default)]
pub(crate) struct Transfers {
    items: Vec<Item>,
    destination: Option<Location>,
    expanded: bool,
    succeeded: usize,
    finished: usize,
    scroll: UniformListScrollHandle,
    cancel: Option<Sender<()>>,
    pump: Option<Task<()>>,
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

    pub(super) fn is_running(&self) -> bool {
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

    fn apply(&mut self, event: TransferEvent) {
        match event {
            TransferEvent::Progress {
                index,
                bytes,
                total,
            } => {
                let item = &mut self.items[index];
                if item.state == State::Waiting {
                    self.scroll
                        .scroll_to_item(index, gpui::ScrollStrategy::Nearest);
                }
                item.bytes = bytes;
                item.total = total.or(item.total);
                item.state = State::Copying;
            }
            TransferEvent::Finished { index, result } => {
                self.items[index].state = State::Finished(result);
                self.finished += 1;
                self.succeeded += usize::from(result.is_ok());
            }
        }
    }

    fn stop(&mut self) {
        self.cancel = None;
        self.pump = None;
        // An abrupt transport close can race the final server acknowledgement.
        for item in &mut self.items {
            let error = match item.state {
                State::Finished(_) => continue,
                State::Copying => TransferError::Uncertain,
                State::Waiting => TransferError::Disconnected,
            };
            item.state = State::Finished(Err(error));
            self.finished += 1;
        }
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
        let overlay = self.layout(window).overlay;
        let remote = self.remote.as_mut().unwrap();
        let (Some(Location::Local(local)), Some(Location::Remote(path))) =
            (&self.local_files.path, &remote.files.path)
        else {
            return;
        };
        let (source, direction, target) = match side {
            Side::Local => (&self.local_files, Direction::Upload, &remote.files.path),
            Side::Remote => (&remote.files, Direction::Download, &self.local_files.path),
        };
        let items: Vec<_> = source
            .selected
            .iter()
            .map(|&i| {
                let entry = &source.entries[i];
                Item {
                    name: entry.name.clone(),
                    total: entry.size,
                    bytes: 0,
                    state: State::Waiting,
                }
            })
            .collect();
        let batch = Batch {
            direction,
            local: local.clone(),
            remote: path.clone(),
            names: items.iter().map(|i| i.name.clone()).collect(),
        };
        let mut queue = Transfers {
            items,
            destination: target.clone(),
            expanded: true,
            ..Default::default()
        };
        if let Ok((events, cancel)) = remote.shell.transfer(batch) {
            queue.cancel = Some(cancel);
            queue.pump = Some(cx.spawn(async move |view, cx| {
                while let Ok(first) = events.recv().await {
                    if view
                        .update(cx, |this, cx| {
                            let Some(remote) = &mut this.remote else {
                                return;
                            };
                            remote.transfers.apply(first);
                            for event in std::iter::from_fn(|| events.try_recv().ok()).take(63) {
                                remote.transfers.apply(event);
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = view.update(cx, |this, cx| this.finish_transfer(cx));
            }));
        } else {
            queue.stop();
        }
        remote.transfers = queue;
        if overlay {
            self.toggle_files(window, cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn finish_transfer(&mut self, cx: &mut Context<Self>) {
        let Some(remote) = &mut self.remote else {
            return;
        };
        let active = remote.active();
        let queue = &mut remote.transfers;
        queue.stop();
        // Do not navigate the user back if they browsed elsewhere mid-copy.
        let target = match &queue.destination {
            Some(Location::Local(_)) if queue.destination == self.local_files.path => {
                Some(Side::Local)
            }
            Some(Location::Remote(_)) if queue.destination == remote.files.path && active => {
                Some(Side::Remote)
            }
            _ => None,
        };
        if let Some(side) = target.filter(|_| self.files_open && queue.succeeded != 0) {
            self.refresh_files(side, cx);
        }
        cx.notify();
    }

    pub(crate) fn transfer_panel(&self, layout: &Layout, cx: &Context<Self>) -> Option<Div> {
        let queue = &self.remote.as_ref()?.transfers;
        let (direction, destination) = match queue.destination.as_ref()? {
            Location::Local(path) => ("下载", path.to_string_lossy().into_owned()),
            Location::Remote(path) => ("上传", path.clone()),
        };
        let running = queue.is_running();
        let count = queue.items.len();
        let expanded = queue.expanded;
        let summary = if running {
            format!("{} / {count}", queue.finished)
        } else {
            format!("成功 {} / {count}", queue.succeeded)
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
                            .child(format!("{direction}队列")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(if queue.finished > queue.succeeded {
                                0xe7b777
                            } else {
                                0x9cdcfe
                            }))
                            .child(summary),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_start()
                            .text_color(rgb(0x999999))
                            .child(format!("目标  {destination}")),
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
                            "取消传输"
                        } else {
                            "正在取消…"
                        }),
                )
            })
            .when(!running, |d| {
                d.child(
                    div()
                        .id("close-transfers")
                        .p_1()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0x383838)))
                        .on_click(cx.listener(|tem, _, _, cx| {
                            if let Some(remote) = &mut tem.remote
                                && !remote.transfers.is_running()
                            {
                                remote.transfers = Transfers::default();
                                cx.notify();
                            }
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
                                    remote
                                        .transfers
                                        .items
                                        .get(i)
                                        .map(|item| item.row(i, compact))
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

impl Item {
    fn row(&self, index: usize, compact: bool) -> impl IntoElement + use<> {
        let progress = self
            .total
            .filter(|&n| n > 0)
            .map(|n| (self.bytes as f32 / n as f32).min(1.));
        let (label, color) = match self.state {
            State::Waiting => ("等待中".into(), 0x9d9d9d),
            State::Copying if self.total == Some(self.bytes) => ("确认中".into(), 0x75beff),
            State::Copying => (
                progress.map_or_else(
                    || "传输中".into(),
                    |f| format!("{}%", (f * 100.).min(99.) as u8),
                ),
                0x75beff,
            ),
            State::Finished(Ok(())) => ("已完成".into(), 0x73c991),
            State::Finished(Err(error)) => (message(error).into(), 0xe7b777),
        };
        let fraction = if self.state == State::Finished(Ok(())) {
            1.
        } else {
            progress.unwrap_or_default()
        };
        let name = self.name.clone();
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
            .hover(|s| s.bg(rgb(0x292929)))
            .tooltip(move |_, cx| cx.new(|_| Hint(name.clone())).into())
            .child(icon(Icon::File, 15., 0x9cdcfe))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(self.name.clone()),
            )
            .child(div().flex_none().text_color(rgb(0xaaaaaa)).child(bytes))
            .child(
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
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(color))
                    .min_w(px(if compact { 42. } else { 78. }))
                    .text_right()
                    .child(label),
            )
    }
}

fn message(error: TransferError) -> &'static str {
    match error {
        TransferError::Exists => "已存在，跳过",
        TransferError::InvalidName => "文件名无效",
        TransferError::NotFile => "非普通文件",
        TransferError::PermissionDenied => "权限不足",
        TransferError::Disconnected => "已断开",
        TransferError::Timeout => "传输超时",
        TransferError::Cancelled => "已取消",
        TransferError::Uncertain => "待核实",
        TransferError::Other => "传输失败",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_channel_preserves_completed_rows_and_flags_unconfirmed_files() {
        let mut queue = Transfers {
            items: (0..3)
                .map(|index| Item {
                    name: index.to_string(),
                    bytes: 0,
                    total: Some(10),
                    state: State::Waiting,
                })
                .collect(),
            ..Default::default()
        };
        queue.apply(TransferEvent::Finished {
            index: 0,
            result: Ok(()),
        });
        queue.apply(TransferEvent::Progress {
            index: 1,
            bytes: 10,
            total: Some(10),
        });
        queue.stop();
        assert_eq!(queue.items[0].state, State::Finished(Ok(())));
        assert_eq!(
            queue.items[1].state,
            State::Finished(Err(TransferError::Uncertain))
        );
        assert_eq!(
            queue.items[2].state,
            State::Finished(Err(TransferError::Disconnected))
        );
        assert_eq!((queue.succeeded, queue.finished), (1, 3));
    }
}
