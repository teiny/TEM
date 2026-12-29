//! User settings live in their own tab. Read the current profile on every
//! render so the status-bar language switch and backup restores stay in sync.
mod search;

use crate::{
    explorer::{Hint, Icon, icon},
    frame::{ACCENT, BORDER, FOREGROUND, MUTED},
    i18n::tr,
    preferences::{self, ExitPolicy, Language, LastTab, Settings, Shell, Startup},
};
use gpui::{
    Context, Div, FocusHandle, FontWeight, PathPromptOptions, ScrollHandle, Stateful, Window, div,
    prelude::*, px, rgb,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    All,
    General,
    Terminal,
    Modified,
}

impl Section {
    fn label(self) -> &'static str {
        match self {
            Self::All => tr("全部设置", "All Settings"),
            Self::General => tr("通用", "General"),
            Self::Terminal => tr("本地终端", "Local Terminal"),
            Self::Modified => tr("已修改", "Modified"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Language,
    Startup,
    Exit,
    LastTab,
    Shell,
    Directory,
}

impl Item {
    const ALL: [Self; 6] = [
        Self::Language,
        Self::Startup,
        Self::Exit,
        Self::LastTab,
        Self::Shell,
        Self::Directory,
    ];

    fn section(self) -> Section {
        match self {
            Self::Shell | Self::Directory => Section::Terminal,
            _ => Section::General,
        }
    }

    fn title(self) -> (&'static str, &'static str) {
        match self {
            Self::Language => ("界面语言", "Display Language"),
            Self::Startup => ("启动时打开", "On Startup"),
            Self::Exit => ("退出前确认", "Confirm Before Exit"),
            Self::LastTab => ("关闭最后一个标签页", "When the Last Tab Closes"),
            Self::Shell => ("默认本地 Shell", "Default Local Shell"),
            Self::Directory => ("终端启动目录", "Starting Directory"),
        }
    }

    fn description(self) -> (&'static str, &'static str) {
        match self {
            Self::Language => (
                "立即切换 TEM 的界面语言。",
                "Change the interface language immediately.",
            ),
            Self::Startup => (
                "选择下次启动 TEM 时显示的内容。",
                "Choose what to show the next time TEM starts.",
            ),
            Self::Exit => (
                "退出 TEM 会断开 SSH 连接并停止文件传输。",
                "Exiting TEM disconnects SSH sessions and stops file transfers.",
            ),
            Self::LastTab => (
                "选择关闭最后一个标签页后的操作。",
                "Choose what happens after closing the last tab.",
            ),
            Self::Shell => (
                "用于新建的本地终端和分屏。自定义程序不附带参数。",
                "Applies to new local terminals and splits. Custom programs run without arguments.",
            ),
            Self::Directory => (
                "新建本地终端时使用的工作目录。",
                "Set the working directory for new local terminals.",
            ),
        }
    }

    fn matches(self, query: &str) -> bool {
        let keywords = match self {
            Self::Language => "中文 简体 英文 跟随系统 english system locale",
            Self::Startup => "书签 面板 欢迎页 本地终端 bookmarks welcome terminal",
            Self::Exit => {
                "关闭 窗口 活动 连接 总是 从不 window close quit transfer active always never"
            }
            Self::LastTab => "新建 退出 欢迎页 tab close terminal quit welcome",
            Self::Shell => "自定义 程序 powershell cmd executable custom program",
            Self::Directory => "主目录 文件夹 路径 home folder cwd path",
        };
        let (zh, en) = self.title();
        let (detail, description) = self.description();
        let text = format!("{zh} {en} {detail} {description} {keywords}").to_lowercase();
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| text.contains(word))
    }

    fn modified(self, settings: &Settings) -> bool {
        let default = Settings::default();
        match self {
            Self::Language => settings.language != default.language,
            Self::Startup => settings.startup != default.startup,
            Self::Exit => settings.exit != default.exit,
            Self::LastTab => settings.last_tab != default.last_tab,
            Self::Shell => settings.shell != default.shell || !settings.custom_shell.is_empty(),
            Self::Directory => settings.directory != default.directory,
        }
    }

    fn reset(self, settings: &mut Settings) {
        let default = Settings::default();
        match self {
            Self::Language => settings.language = default.language,
            Self::Startup => settings.startup = default.startup,
            Self::Exit => settings.exit = default.exit,
            Self::LastTab => settings.last_tab = default.last_tab,
            Self::Shell => {
                settings.shell = default.shell;
                settings.custom_shell.clear();
            }
            Self::Directory => settings.directory.clear(),
        }
    }
}

pub(crate) struct SettingsPage {
    focus: FocusHandle,
    search: search::Search,
    section: Section,
    scroll: ScrollHandle,
    confirm_reset: Option<Section>,
    error: Option<String>,
}

impl SettingsPage {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = Self {
            focus: cx.focus_handle(),
            search: Default::default(),
            section: Section::All,
            scroll: ScrollHandle::new(),
            confirm_reset: None,
            error: None,
        };
        page.focus(window, cx);
        page
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        window.notify_text_input_changed(&self.focus);
        window.invalidate_character_coordinates();
    }

    pub(crate) fn should_handle_escape(&self) -> bool {
        self.search.marked.is_some() || self.confirm_reset.is_some()
    }

    #[cfg(all(test, windows))]
    pub(crate) fn query(&self) -> &str {
        &self.search.text
    }

    fn save(&mut self, settings: Settings, cx: &mut Context<Self>) {
        self.confirm_reset = None;
        self.error = if preferences::set(settings).is_ok() {
            cx.refresh_windows();
            None
        } else {
            Some(
                tr(
                    "保存失败。请检查数据目录权限，稍后重试。",
                    "Could not save settings. Check the data folder permissions and try again.",
                )
                .into(),
            )
        };
        cx.notify();
    }

    fn choose_path(&mut self, program: bool, cx: &mut Context<Self>) {
        let title = if program {
            tr("选择可执行程序", "Choose Executable")
        } else {
            tr("选择启动目录", "Choose Starting Directory")
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: program,
            directories: !program,
            multiple: false,
            prompt: Some(title.into()),
        });
        cx.spawn(async move |view, cx| {
            let result = paths.await;
            let _ = view.update(cx, |page, cx| {
                let path = match result {
                    Ok(Ok(Some(mut paths))) => paths
                        .pop()
                        .and_then(|p| p.into_os_string().into_string().ok()),
                    Ok(Ok(None)) => return,
                    _ => None,
                };
                let Some(path) = path else {
                    page.error =
                        Some(tr("无法读取所选路径。", "Cannot read the selected path.").into());
                    cx.notify();
                    return;
                };
                if program {
                    page.select_shell(Shell::Custom, path, cx);
                } else {
                    let candidate = Settings {
                        directory: path,
                        ..Default::default()
                    };
                    if let Err(error) = crate::pty::validate(&candidate) {
                        page.error = Some(error.to_string());
                        cx.notify();
                        return;
                    }
                    page.save(
                        Settings {
                            directory: candidate.directory,
                            ..preferences::current()
                        },
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    fn select_shell(&mut self, shell: Shell, path: String, cx: &mut Context<Self>) {
        // A previously imported starting directory may not exist on this computer.
        // Validate only the component the user is editing.
        let candidate = Settings {
            shell,
            custom_shell: path,
            ..Default::default()
        };
        if let Err(error) = crate::pty::validate(&candidate) {
            self.error = Some(error.to_string());
            cx.notify();
            return;
        }
        self.save(
            Settings {
                shell,
                custom_shell: candidate.custom_shell,
                ..preferences::current()
            },
            cx,
        );
    }

    fn reset_section(&mut self, section: Section, cx: &mut Context<Self>) {
        let mut settings = preferences::current();
        for item in Item::ALL {
            if section == Section::All || item.section() == section {
                item.reset(&mut settings);
            }
        }
        self.save(settings, cx);
    }
}

fn button(text: &'static str, selected: bool) -> Stateful<Div> {
    div()
        .id(text)
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .h(px(26.))
        .px_2()
        .rounded_sm()
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(rgb(if selected { 0xffffff } else { FOREGROUND }))
        .bg(rgb(if selected { 0x0e639c } else { 0x313131 }))
        .hover(move |s| s.bg(rgb(if selected { 0x1177bb } else { 0x414141 })))
        .when(selected, |d| d.child(icon(Icon::Check, 13., 0xffffff)))
        .child(text)
}

fn choices<T: Copy + PartialEq + 'static>(
    current: T,
    options: impl IntoIterator<Item = (T, &'static str)>,
    change: fn(&mut Settings, T),
    cx: &Context<SettingsPage>,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_1()
        .children(options.into_iter().map(|(value, label)| {
            button(label, current == value).on_click(cx.listener(move |page, _, _, cx| {
                let mut next = preferences::current();
                change(&mut next, value);
                page.save(next, cx);
            }))
        }))
}

fn path_label(path: &str) -> Stateful<Div> {
    let full_path = path.to_owned();
    div()
        .id("selected-path")
        .min_w_0()
        .truncate()
        .text_ellipsis_middle()
        .text_color(rgb(0x9cdcfe))
        .tooltip(move |_, cx| cx.new(|_| Hint(full_path.clone())).into())
        .child(path.to_owned())
}

fn control(item: Item, s: &Settings, cx: &Context<SettingsPage>) -> Div {
    match item {
        Item::Language => choices(
            s.language,
            [
                (Language::Chinese, "简体中文"),
                (Language::English, "English"),
                (Language::System, tr("跟随系统", "System")),
            ],
            |s, v| s.language = v,
            cx,
        ),
        Item::Startup => choices(
            s.startup,
            [
                (Startup::Terminal, tr("本地终端", "Local Terminal")),
                (Startup::Bookmarks, tr("书签面板", "Bookmarks")),
                (Startup::Welcome, tr("欢迎页", "Welcome")),
            ],
            |s, v| s.startup = v,
            cx,
        ),
        Item::Exit => choices(
            s.exit,
            [
                (
                    ExitPolicy::Active,
                    tr("有连接或传输时", "Active SSH or Transfers"),
                ),
                (ExitPolicy::Always, tr("始终", "Always")),
                (ExitPolicy::Never, tr("从不", "Never")),
            ],
            |s, v| s.exit = v,
            cx,
        ),
        Item::LastTab => choices(
            s.last_tab,
            [
                (LastTab::Terminal, tr("新建终端", "New Terminal")),
                (LastTab::Welcome, tr("欢迎页", "Welcome")),
                (LastTab::Quit, tr("退出 TEM", "Exit TEM")),
            ],
            |s, v| s.last_tab = v,
            cx,
        ),
        Item::Shell => {
            #[cfg(windows)]
            let programs = [
                (Shell::Default, "Windows PowerShell"),
                (Shell::PowerShell7, "PowerShell 7"),
                (Shell::Cmd, "CMD"),
            ];
            #[cfg(not(windows))]
            let programs = [(Shell::Default, tr("系统默认", "System Default"))];
            let choices = div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(programs.into_iter().map(|(shell, label)| {
                    button(label, s.shell == shell).on_click(cx.listener(move |page, _, _, cx| {
                        page.select_shell(shell, String::new(), cx);
                    }))
                }))
                .child(
                    button(tr("自定义…", "Custom…"), s.shell == Shell::Custom)
                        .on_click(cx.listener(|page, _, _, cx| page.choose_path(true, cx))),
                );
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(choices)
                .when(!s.custom_shell.is_empty(), |d| {
                    d.child(path_label(&s.custom_shell))
                        .when(s.shell != Shell::Custom, |d| {
                            d.child(div().text_color(rgb(MUTED)).child(tr(
                                "此路径尚未启用，请重新选择程序。",
                                "Inactive path. Choose the executable again to enable it.",
                            )))
                        })
                })
        }
        Item::Directory => div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        button(tr("用户主目录", "Home Folder"), s.directory.is_empty()).on_click(
                            cx.listener(|page, _, _, cx| {
                                page.save(
                                    Settings {
                                        directory: String::new(),
                                        ..preferences::current()
                                    },
                                    cx,
                                );
                            }),
                        ),
                    )
                    .child(
                        button(tr("选择目录…", "Choose Folder…"), !s.directory.is_empty())
                            .on_click(cx.listener(|page, _, _, cx| page.choose_path(false, cx))),
                    ),
            )
            .when(!s.directory.is_empty(), |d| {
                d.child(path_label(&s.directory))
            }),
    }
}

fn link(text: &'static str) -> Stateful<Div> {
    div()
        .id(text)
        .text_size(px(12.))
        .text_color(rgb(0x75beff))
        .cursor_pointer()
        .hover(|s| s.underline())
        .child(text)
}

fn row(item: Item, settings: &Settings, cx: &Context<SettingsPage>) -> Stateful<Div> {
    let changed = item.modified(settings);
    let (zh, en) = item.title();
    let (detail, description) = item.description();
    div()
        .id(("setting", item as usize))
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .border_l_2()
        .border_color(if changed { rgb(ACCENT) } else { gpui::rgba(0) })
        .hover(|s| s.bg(rgb(0x262626)))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xe8e8e8))
                        .child(tr(zh, en)),
                )
                .when(changed, |d| {
                    d.child(link(tr("重置", "Reset")).on_click(cx.listener(
                        move |page, _, _, cx| {
                            let mut settings = preferences::current();
                            item.reset(&mut settings);
                            page.save(settings, cx);
                        },
                    )))
                }),
        )
        .child(
            div()
                .mb_1()
                .text_color(rgb(0xb5b5b5))
                .child(tr(detail, description)),
        )
        .child(control(item, settings, cx))
}

impl SettingsPage {
    fn navigation(&self, wide: bool, settings: &Settings, cx: &Context<Self>) -> Div {
        let sections = [
            Section::All,
            Section::General,
            Section::Terminal,
            Section::Modified,
        ];
        div()
            .flex()
            .flex_none()
            .gap_1()
            .when(wide, |d| {
                d.flex_col()
                    .w(px(154.))
                    .pr_3()
                    .pt_2()
                    .border_r_1()
                    .border_color(rgb(BORDER))
            })
            .when(!wide, |d| d.flex_wrap().pb_2().text_size(px(12.)))
            .children(sections.into_iter().map(|section| {
                let active = section == self.section;
                div()
                    .id(("settings-section", section as usize))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .h(px(27.))
                    .cursor_pointer()
                    .text_color(rgb(if active { 0xffffff } else { FOREGROUND }))
                    .when(active, |d| d.bg(rgb(0x37373d)))
                    .when(!active, |d| d.hover(|s| s.bg(rgb(0x2a2d2e))))
                    .child(section.label())
                    .when(section == Section::Modified, |d| {
                        let n = Item::ALL.iter().filter(|i| i.modified(settings)).count();
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(0x75beff))
                                .child(n.to_string()),
                        )
                    })
                    .on_click(cx.listener(move |page, _, window, cx| {
                        page.section = section;
                        page.confirm_reset = None;
                        page.scroll.set_offset(Default::default());
                        page.focus(window, cx);
                        cx.notify();
                    }))
            }))
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        let bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .py_2()
            .flex_none();
        if let Some(section) = self.confirm_reset {
            let question = if section == Section::All {
                tr(
                    "将全部设置恢复为默认值？",
                    "Reset all settings to defaults?",
                )
            } else {
                tr(
                    "重置该分类下的所有设置？",
                    "Reset all settings in this category?",
                )
            };
            return bar
                .child(question)
                .child(
                    button(tr("确认重置", "Reset"), false).on_click(
                        cx.listener(move |page, _, _, cx| page.reset_section(section, cx)),
                    ),
                )
                .child(button(tr("取消", "Cancel"), false).on_click(cx.listener(
                    |page, _, _, cx| {
                        page.confirm_reset = None;
                        cx.notify();
                    },
                )));
        }
        bar.child(div().text_size(px(18.)).child(tr("设置", "Settings")))
            .child(div().flex_1())
            .when(
                matches!(self.section, Section::General | Section::Terminal),
                |d| {
                    d.child(link(tr("重置分类", "Reset Category")).on_click(cx.listener(
                        |page, _, _, cx| {
                            page.confirm_reset = Some(page.section);
                            cx.notify();
                        },
                    )))
                },
            )
            .child(
                link(tr("全部重置", "Reset All")).on_click(cx.listener(|page, _, _, cx| {
                    page.confirm_reset = Some(Section::All);
                    cx.notify();
                })),
            )
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = preferences::current();
        let wide = window.viewport_size().width >= px(690.);
        let results: Vec<_> = Item::ALL
            .into_iter()
            .filter(|item| {
                let in_section = match self.section {
                    Section::All => true,
                    Section::Modified => item.modified(&settings),
                    section => section == item.section(),
                };
                in_section && item.matches(&self.search.text)
            })
            .collect();
        let list = div()
            .id("settings-list")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .when(results.is_empty(), |d| {
                let msg = if self.section == Section::Modified && self.search.text.is_empty() {
                    tr(
                        "所有设置均为默认值。",
                        "All settings are at their defaults.",
                    )
                } else {
                    tr("没有匹配的设置。", "No matching settings.")
                };
                d.child(div().p_3().text_color(rgb(MUTED)).child(msg))
            })
            .children(results.iter().map(|&item| row(item, &settings, cx)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .text_size(px(13.))
            .text_color(rgb(FOREGROUND))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(
                div()
                    .size_full()
                    .max_w(px(960.))
                    .flex()
                    .flex_col()
                    .when(wide, |d| d.px_6().pt_2())
                    .when(!wide, |d| d.px_2())
                    .child(self.toolbar(cx))
                    .child(self.search_bar(results.len(), window, cx))
                    .when_some(self.error.clone(), |d, error| {
                        d.child(div().pt_1().text_color(rgb(0xf48771)).child(error))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .pt_3()
                            .when(wide, |d| d.gap_3())
                            .when(!wide, |d| d.flex_col())
                            .child(self.navigation(wide, &settings, cx))
                            .child(list),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_in_both_languages_and_option_names() {
        for (item, words) in [
            (Item::Shell, "PowerShell  默认"),
            (Item::Language, "英文 system"),
            (Item::Directory, "启动  working"),
            (Item::Exit, "SSH 确认"),
        ] {
            assert!(item.matches(words));
        }
        assert!(!Item::Language.matches("目录"));
    }

    #[test]
    fn reset_scope_includes_inactive_imported_program() {
        let mut settings = Settings {
            custom_shell: "imported".into(),
            directory: "old home".into(),
            language: Language::System,
            ..Default::default()
        };
        assert!(Item::Shell.modified(&settings));
        for item in Item::ALL {
            if item.section() == Section::Terminal {
                item.reset(&mut settings);
                assert!(!item.modified(&settings));
            }
        }
        assert!(Item::Language.modified(&settings));
        Item::Language.reset(&mut settings);
        assert_eq!(settings, Settings::default());
    }
}
