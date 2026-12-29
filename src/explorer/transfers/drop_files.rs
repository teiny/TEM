//! Upload dropped entries directly from their original directory, independently
//! of the local pane's current path and selection.
use std::fs;

use super::*;
use gpui::{PromptButton, PromptLevel};

fn dropped(paths: &[PathBuf]) -> Option<(PathBuf, Vec<Item>)> {
    let parent = paths.first()?.parent()?.to_owned();
    if !parent.is_absolute() {
        return None;
    }
    let items = paths
        .iter()
        .map(|path| {
            let name = path.file_name()?.to_str()?;
            if path.parent()? != parent || !crate::ssh::valid_name(name) {
                return None;
            }
            let metadata = fs::symlink_metadata(path).ok()?;
            if !metadata.is_dir() && !metadata.is_file() {
                return None;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if metadata.file_attributes() & 0x400 != 0 {
                    return None;
                }
            }
            Some(Item::queued(
                name.to_owned(),
                metadata.is_dir(),
                Some(metadata.len()),
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    Some((parent, items))
}

impl Tem {
    pub(in crate::explorer) fn drop_files(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(remote) = self.remote.as_mut().filter(|r| r.active()) else {
            return;
        };
        let pane = &mut remote.files;
        cx.notify();
        if remote.transfers.is_running() || remote.transfers.edit_pending() {
            pane.notice = Some((
                "请先完成当前传输或编辑。",
                "Finish the active transfer or edit first.",
            ));
            return;
        }
        let Some(Location::Remote(folder)) = pane.path.as_ref().filter(|_| pane.loaded.is_some())
        else {
            pane.notice = Some(("请先打开目标目录。", "Open the destination folder first."));
            return;
        };
        let Some((local, items)) = dropped(paths) else {
            pane.notice = Some((
                "仅支持同一目录内的普通文件或文件夹。",
                "Choose files or folders in one directory. Links are unsupported.",
            ));
            return;
        };
        let route = Route {
            direction: Direction::Upload,
            local,
            remote: folder.clone(),
        };
        if Files::current().upload_direct {
            self.send_batch(route, items, None, window, cx);
            return;
        }
        let listing = pane.entries.clone();
        let count = items.len();
        let title = tr(
            format!("上传 {count} 项？"),
            format!("Upload {count} item(s)?"),
        );
        let answer = window.prompt(
            PromptLevel::Warning,
            &title,
            Some(folder),
            &[
                PromptButton::Cancel(tr("取消", "Cancel").into()),
                PromptButton::Ok(tr("上传", "Upload").into()),
            ],
            cx,
        );
        cx.spawn_in(window, async move |owner, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = cx.update(|window, cx| {
                    let _ = owner.update(cx, |tem, cx| {
                        // Never let a delayed confirmation upload to another session or folder.
                        if tem.remote.as_ref().is_some_and(|r| {
                            Rc::ptr_eq(&listing, &r.files.entries) && !r.transfers.edit_pending()
                        }) {
                            tem.send_batch(route, items, None, window, cx);
                        }
                    });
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
    fn dropped_files_keep_their_own_parent() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("测试.txt");
        let dir = temp.path().join("dir");
        let child = dir.join("child");
        fs::create_dir(&dir).unwrap();
        fs::write(&file, "abc").unwrap();
        fs::write(&child, "xyz").unwrap();
        let (base, items) = dropped(&[file.clone(), dir]).unwrap();
        assert_eq!(base, temp.path());
        assert_eq!(items[0].path, "测试.txt");
        assert_eq!(items[0].total, Some(3));
        assert!(items[1].directory);
        assert!(dropped(&[file, child]).is_none());
        assert!(dropped(&[]).is_none());
    }
}
