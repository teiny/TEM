//! Remote text never passes through the system's extension/file association.
use std::{fs, io, path::Path, process::Command};

use gpui::{PromptButton, PromptLevel, TitlebarOptions, WindowOptions};

use super::*;

pub(super) struct Document {
    temp: tempfile::TempDir,
    mode: DoubleClick,
    pending: bool,
}

fn read_text(path: &Path) -> io::Result<String> {
    use io::Read;
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > Batch::TEXT_LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut text = String::new();
    fs::File::open(path)?
        .take(Batch::TEXT_LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > Batch::TEXT_LIMIT || text.contains('\0') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(text)
}

// Resolve only known text editors. Never open the original extension, accept
// a command from the server or use the shell to interpret a filename.
fn edit(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    let mut editor = {
        let root = std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
        Command::new(PathBuf::from(root).join(r"System32\notepad.exe"))
    };
    #[cfg(target_os = "macos")]
    let mut editor = {
        let mut open = Command::new("/usr/bin/open");
        open.args(["-a", "TextEdit"]);
        open
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut editor = {
        let program = [
            "/usr/bin/gnome-text-editor",
            "/usr/bin/gedit",
            "/usr/bin/kate",
            "/usr/bin/mousepad",
        ]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .ok_or(io::ErrorKind::NotFound)?;
        Command::new(program)
    };
    let mut child = editor.arg(path).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

struct Preview(gpui::SharedString);

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("text-preview")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(CHROME))
            .text_color(rgb(0xdddddd))
            .p_4()
            .text_size(px(14.))
            .child(self.0.clone())
    }
}

const INVALID: (&str, &str) = (
    "仅支持 2 MiB 以内的 UTF-8 文本。",
    "Only UTF-8 text up to 2 MiB is supported.",
);

impl Transfers {
    pub(super) fn edit_pending(&self) -> bool {
        self.document.as_ref().is_some_and(|doc| doc.pending)
    }

    pub(super) fn document_finished(&mut self, cx: &mut Context<Tem>) {
        let Some(doc) = &mut self.document else {
            return;
        };
        let Some(route) = &self.route else { return };
        self.notice = None;
        if route.direction == Direction::Upload {
            doc.pending = false;
            return;
        }
        let path = doc.temp.path().join(Batch::DOCUMENT);
        let Ok(text) = read_text(&path) else {
            self.notice = Some(INVALID);
            return;
        };
        if doc.mode == DoubleClick::Edit {
            if edit(&path).is_err() {
                self.notice = Some((
                    "无法打开系统文本编辑器。",
                    "Could not launch the text editor.",
                ));
            } else {
                doc.pending = true;
                self.notice = Some((
                    "保存后点「回传」。关闭队列将删除临时副本。",
                    "Save, then send back. Closing the queue discards this copy.",
                ));
            }
            return;
        }

        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(
                    format!("{} · {} · TEM", self.items[0].path, tr("只读", "Read-only")).into(),
                ),
                ..Default::default()
            }),
            ..Default::default()
        };
        let preview = cx.open_window(options, move |_, cx| cx.new(|_| Preview(text.into())));
        let route = route.clone();
        cx.spawn(async move |owner, cx| {
            if preview.await.is_err() {
                let _ = owner.update(cx, |tem, cx| {
                    if let Some(queue) = tem.current_queue(&route) {
                        queue.notice = Some(("无法打开预览窗口。", "Could not open preview."));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

impl Tem {
    pub(in crate::explorer) fn remote_file(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(remote) = self.remote.as_mut().filter(|r| r.active()) else {
            return;
        };
        let mode = Files::current().double_click;
        let pane = &mut remote.files;
        pane.select(index, false, false);
        cx.notify();
        if remote.transfers.is_running() || remote.transfers.edit_pending() {
            pane.notice = Some((
                "请先完成当前传输或编辑。",
                "Finish the active transfer or edit first.",
            ));
            return;
        }
        if mode == DoubleClick::Download {
            if self.local_files.folded {
                self.local_files.folded = false;
                self.reopen_files(Side::Local, cx);
            }
            if !self.can_transfer(Side::Remote) {
                if let Some(pane) = self.pane_mut(Side::Remote) {
                    pane.notice = Some((
                        "本地目录尚未就绪，请稍后重试。",
                        "Local folder is not ready. Try again shortly.",
                    ));
                }
                return;
            }
            self.start_transfer(Side::Remote, window, cx);
            return;
        }
        let Some(entry) = pane
            .entries
            .get(index)
            .filter(|e| e.transferable && !e.directory)
        else {
            return;
        };
        let Some(Location::Remote(folder)) = &pane.path else {
            return;
        };
        if entry.size.is_some_and(|n| n > Batch::TEXT_LIMIT) {
            pane.notice = Some(INVALID);
            return;
        }
        let Ok(temp) = tempfile::tempdir() else {
            pane.notice = Some(("无法创建临时目录。", "Could not create a temporary folder."));
            return;
        };
        let route = Route {
            direction: Direction::Download,
            local: temp.path().to_owned(),
            remote: folder.clone(),
        };
        let item = Item::queued(entry.name.clone(), false, entry.size);
        self.send_batch(
            route,
            vec![item],
            Some(Document {
                temp,
                mode,
                pending: false,
            }),
            window,
            cx,
        );
    }

    fn current_queue(&mut self, route: &Rc<Route>) -> Option<&mut Transfers> {
        let queue = &mut self.remote.as_mut()?.transfers;
        if queue.is_running() || !Rc::ptr_eq(route, queue.route.as_ref()?) {
            return None;
        }
        Some(queue)
    }

    pub(super) fn upload_edits(
        &mut self,
        route: &Rc<Route>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.remote.as_ref().is_some_and(|r| r.active()) {
            return;
        }
        let Some(queue) = self.current_queue(route).filter(|q| q.edit_pending()) else {
            return;
        };
        let Ok(text) = read_text(&route.local.join(Batch::DOCUMENT)) else {
            queue.notice = Some(INVALID);
            cx.notify();
            return;
        };
        let upload = Route {
            direction: Direction::Upload,
            local: route.local.clone(),
            remote: route.remote.clone(),
        };
        let item = Item::queued(queue.items[0].path.clone(), false, Some(text.len() as u64));
        let doc = queue.document.take();
        self.send_batch(upload, vec![item], doc, window, cx);
    }

    pub(super) fn close_transfers(
        &mut self,
        route: &Rc<Route>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(queue) = self.current_queue(route) else {
            return;
        };
        if !queue.edit_pending() {
            *queue = Transfers::default();
            cx.notify();
            return;
        }
        let route = route.clone();
        let answer = window.prompt(
            PromptLevel::Warning,
            tr("删除临时副本？", "Discard temporary copy?"),
            Some(tr(
                "尚未回传的更改将丢失。",
                "Changes not sent back will be lost.",
            )),
            &[
                PromptButton::Cancel(tr("取消", "Cancel").into()),
                PromptButton::Ok(tr("删除", "Discard").into()),
            ],
            cx,
        );
        cx.spawn(async move |owner, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = owner.update(cx, |tem, cx| {
                    if let Some(queue) = tem.current_queue(&route) {
                        *queue = Transfers::default();
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_preview_rejects_binary_and_oversized_data() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join(Batch::DOCUMENT);
        fs::write(&path, "中文").unwrap();
        assert_eq!(read_text(&path).unwrap(), "中文");
        for data in [
            vec![0xff],
            vec![0],
            vec![b'x'; Batch::TEXT_LIMIT as usize + 1],
        ] {
            fs::write(&path, data).unwrap();
            assert!(read_text(&path).is_err());
        }
    }
}
