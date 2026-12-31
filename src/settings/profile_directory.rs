use super::*;
use crate::profile;
use std::path::{Path, PathBuf};

impl SettingsPage {
    fn choose_profile_directory(&mut self, cx: &mut Context<Self>) {
        if profile::portable_override() {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("选择上级目录", "Choose Parent Folder").into()),
        });
        cx.spawn(async move |view, cx| {
            let result = paths.await;
            let _ = view.update(cx, |page, cx| match &result {
                Ok(Ok(Some(paths))) if let Some(path) = paths.first() => {
                    page.set_profile_directory(Some(path), cx);
                }
                Ok(Ok(None)) => {}
                _ => {
                    page.error =
                        Some(tr("无法读取所选目录。", "Cannot read the selected folder.").into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn set_profile_directory(&mut self, parent: Option<&Path>, cx: &mut Context<Self>) {
        if profile::portable_override() {
            return;
        }
        self.confirm_reset = None;
        match profile::set_saved_directory(parent) {
            Ok(saved) => {
                self.saved_profile = Ok(saved);
                self.error = None;
            }
            Err(error) => {
                let message = tr(
                    "无法保存配置目录选项。",
                    "Could not save the profile directory choice.",
                );
                self.error = Some(format!("{message} {error:#}"));
            }
        }
        cx.notify();
    }

    #[cfg(all(test, windows))]
    pub(crate) fn exercise_profile_directory(&mut self, parent: &Path, cx: &mut Context<Self>) {
        let settings = preferences::current();
        assert!(self.matching_items(&settings).eq([Item::ProfileDirectory]));
        let active = preferences::root().unwrap();
        let selected = parent.join(profile::PROFILE_FOLDER);
        assert!(!selected.exists());
        self.set_profile_directory(Some(parent), cx);
        let selected = std::fs::canonicalize(selected).unwrap();
        assert_eq!(
            profile::saved_directory().unwrap().as_ref(),
            Some(&selected)
        );
        assert!(self.item_modified(Item::ProfileDirectory, &settings));
        assert_eq!(preferences::root().unwrap(), active);
        assert_eq!(preferences::current(), settings);

        let settings_file = selected.join(preferences::FILE);
        std::fs::write(&settings_file, b"{}").unwrap();
        self.set_profile_directory(Some(&selected), cx);
        assert!(self.error.is_some());
        assert_eq!(profile::saved_directory().unwrap(), Some(selected.clone()));
        self.set_profile_directory(Some(parent), cx);
        assert!(self.error.is_none());
        assert_eq!(profile::saved_directory().unwrap(), Some(selected.clone()));
        assert!(!selected.join(profile::PROFILE_FOLDER).exists());

        self.set_profile_directory(None, cx);
        assert_eq!(profile::saved_directory().unwrap(), None);
        assert!(!self.item_modified(Item::ProfileDirectory, &settings));
        assert_eq!(preferences::root().unwrap(), active);
        assert_eq!(std::fs::read(settings_file).unwrap(), b"{}");
    }
}

fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if let Some(Component::Prefix(prefix)) = path.components().next() {
            match prefix.kind() {
                Prefix::VerbatimDisk(_) if let Some(drive) = text.strip_prefix(r"\\?\") => {
                    return drive.to_owned();
                }
                Prefix::VerbatimUNC(_, _) if let Some(unc) = text.strip_prefix(r"\\?\UNC\") => {
                    return format!(r"\\{unc}");
                }
                _ => {}
            }
        }
    }
    text.into_owned()
}

fn labeled_path(label: &'static str, path: &Path) -> Stateful<Div> {
    div()
        .id(label)
        .flex()
        .flex_col()
        .child(div().text_color(rgb(MUTED)).child(label))
        .child(path_label(&display_path(path)))
}

pub(super) fn control(saved: &anyhow::Result<Option<PathBuf>>, cx: &Context<SettingsPage>) -> Div {
    let active = preferences::root().ok();
    let directory = div()
        .flex()
        .flex_col()
        .gap_1()
        .when_some(active.as_deref(), |d, path| {
            d.child(labeled_path(tr("当前使用", "In Use"), path))
        })
        .when(active.is_none(), |d| {
            d.child(tr(
                "无法定位当前配置目录。",
                "Current profile directory unavailable.",
            ))
        });
    if profile::portable_override() {
        return directory;
    }

    let next = saved.as_ref().ok().and_then(Option::as_deref);
    let automatic = matches!(saved, Ok(None));
    directory
        .when_some(next.filter(|path| Some(*path) != active.as_deref()), |d, path| {
            d.child(labeled_path(tr("下次启动使用", "Next Launch"), path))
        })
        .when(automatic, |d| {
            d.child(div().text_color(rgb(MUTED)).child(tr(
                "启动时自动选择配置目录。",
                "TEM selects the profile directory automatically on launch.",
            )))
        })
        .when(saved.is_err(), |d| {
            d.child(div().text_color(rgb(0xf48771)).child(tr(
                "无法读取已保存的目录。请选择上级目录或恢复自动选择。",
                "Cannot read the saved directory choice. Choose a parent folder or restore automatic selection.",
            )))
        })
        .when(profile::command_line_override(), |d| {
            d.child(div().text_color(rgb(MUTED)).child(tr(
                "本次由 --profile-dir 指定目录。请去掉该参数重新启动，以使用此处的选择。",
                "This launch uses --profile-dir. Restart without that flag to apply the choice here.",
            )))
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .child(
                    button(tr("选择上级目录…", "Choose Parent Folder…"), false).on_click(
                        cx.listener(|page, _, _, cx| page.choose_profile_directory(cx)),
                    ),
                )
                .when(!automatic, |d| {
                    d.child(button(tr("恢复自动", "Use Automatic"), false).on_click(
                        cx.listener(|page, _, _, cx| page.set_profile_directory(None, cx)),
                    ))
                }),
        )
}
