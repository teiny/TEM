//! User settings live in their own tab and render from the current profile.
mod appearance;
mod files;
mod fonts;
mod interaction;
mod network;
mod profile_directory;
mod search;

use crate::appearance::{px, rgb};
use crate::{
    explorer::{Hint, Icon, icon},
    frame::{ACCENT, BORDER, FOREGROUND, MUTED},
    i18n::tr,
    preferences::{self, ExitPolicy, Language, LastTab, Settings, Shell, Startup},
};
use gpui::{
    Context, Div, FocusHandle, FontWeight, PathPromptOptions, ScrollHandle, Stateful, Window, div,
    prelude::*,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    All,
    General,
    Terminal,
    Appearance,
    Interaction,
    Network,
    Files,
    Modified,
}

impl Section {
    fn label(self) -> &'static str {
        match self {
            Self::All => tr("全部设置", "All Settings"),
            Self::General => tr("通用", "General"),
            Self::Terminal => tr("本地终端", "Local Terminal"),
            Self::Appearance => tr("外观", "Appearance"),
            Self::Interaction => tr("终端交互", "Input & Scrolling"),
            Self::Network => tr("SSH 与书签", "SSH & Bookmarks"),
            Self::Files => tr("文件与 SFTP", "Files & SFTP"),
            Self::Modified => tr("已修改", "Modified"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Language,
    Startup,
    ProfileDirectory,
    Exit,
    LastTab,
    Shell,
    Directory,
    Restore,
    Appearance(appearance::OptionId),
    Interaction(interaction::OptionId),
    Network(network::OptionId),
    Files(files::OptionId),
}

impl Item {
    fn all() -> impl Iterator<Item = Self> {
        [
            Self::Language,
            Self::ProfileDirectory,
            Self::Startup,
            Self::Exit,
            Self::LastTab,
            Self::Restore,
            Self::Shell,
            Self::Directory,
        ]
        .into_iter()
        .chain(appearance::OptionId::ALL.map(Self::Appearance))
        .chain(interaction::OptionId::ALL.map(Self::Interaction))
        .chain(network::OptionId::ALL.map(Self::Network))
        .chain(files::OptionId::ALL.map(Self::Files))
    }

    fn section(self) -> Section {
        match self {
            Self::Shell | Self::Directory => Section::Terminal,
            Self::Appearance(_) => Section::Appearance,
            Self::Interaction(_) => Section::Interaction,
            Self::Network(_) => Section::Network,
            Self::Files(_) => Section::Files,
            _ => Section::General,
        }
    }

    fn title(self) -> (&'static str, &'static str) {
        match self {
            Self::Appearance(item) => item.title(),
            Self::Interaction(item) => item.title(),
            Self::Network(item) => item.title(),
            Self::Files(item) => item.title(),
            Self::Restore => ("启动时恢复上次会话", "Restore Previous Session"),
            Self::Language => ("界面语言", "Display Language"),
            Self::ProfileDirectory => ("配置目录", "Profile Directory"),
            Self::Startup => ("启动时打开", "On Startup"),
            Self::Exit => ("退出前确认", "Confirm Before Exit"),
            Self::LastTab => ("关闭最后一个标签页", "When the Last Tab Closes"),
            Self::Shell => ("默认本地 Shell", "Default Local Shell"),
            Self::Directory => ("终端启动目录", "Starting Directory"),
        }
    }

    fn description(self) -> (&'static str, &'static str) {
        match self {
            Self::Appearance(item) => item.description(),
            Self::Interaction(item) => item.description(),
            Self::Network(item) => item.description(),
            Self::Files(item) => item.description(),
            Self::Restore => (
                "退出时记住终端和书签标签。下次启动时优先恢复这些标签，连接仍需验证主机和凭据。",
                "Reopen terminal and bookmarked sessions on startup. Host and credential checks still apply.",
            ),
            Self::Language => (
                "立即切换 TEM 的界面语言。",
                "Change the interface language immediately.",
            ),
            Self::ProfileDirectory if crate::profile::portable_override() => (
                "便携模式固定使用程序旁的 .tem 文件夹。",
                "Portable mode uses the .tem folder next to the application.",
            ),
            Self::ProfileDirectory => (
                "选择上级目录后，TEM 会在下次启动时使用其中的 .tem 文件夹。",
                "Choose a parent folder. TEM will use its .tem folder on the next launch.",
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
            Self::Appearance(item) => item.keywords(),
            Self::Interaction(item) => item.keywords(),
            Self::Network(item) => item.keywords(),
            Self::Files(item) => item.keywords(),
            Self::Restore => "启动 会话 还原 重开 ssh startup tabs reopen",
            Self::Language => "中文 简体 英文 跟随系统 english system locale",
            Self::ProfileDirectory => {
                "设置 存储 路径 便携 数据 portable data storage config folder path"
            }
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
            Self::Restore => settings.restore_session,
            Self::Appearance(_) | Self::Interaction(_) | Self::Network(_) | Self::Files(_) => {
                let mut reset = settings.clone();
                self.reset(&mut reset);
                reset != *settings
            }
            Self::Language => settings.language != default.language,
            Self::ProfileDirectory => false,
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
            Self::Appearance(item) => item.reset(settings),
            Self::Interaction(item) => item.reset(settings),
            Self::Network(item) => item.reset(settings),
            Self::Files(item) => item.reset(settings),
            Self::Restore => settings.restore_session = false,
            Self::Language => settings.language = default.language,
            Self::ProfileDirectory => {} // Reset with the launcher control on this row.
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
    fonts: Option<fonts::Picker>,
    focus: FocusHandle,
    search: search::Search,
    section: Section,
    scroll: ScrollHandle,
    confirm_reset: Option<Section>,
    error: Option<String>,
    saved_profile: anyhow::Result<Option<std::path::PathBuf>>,
}

impl SettingsPage {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = Self {
            fonts: None,
            focus: cx.focus_handle(),
            search: Default::default(),
            section: Section::All,
            scroll: ScrollHandle::new(),
            confirm_reset: None,
            error: None,
            saved_profile: if crate::profile::portable_override() {
                Ok(None)
            } else {
                crate::profile::saved_directory()
            },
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
        self.fonts.is_some() || self.search.marked.is_some() || self.confirm_reset.is_some()
    }

    #[cfg(all(test, windows))]
    pub(crate) fn query(&self) -> &str {
        &self.search.text
    }

    fn item_modified(&self, item: Item, settings: &Settings) -> bool {
        if item == Item::ProfileDirectory {
            !crate::profile::portable_override()
                && self.saved_profile.as_ref().is_ok_and(Option::is_some)
        } else {
            item.modified(settings)
        }
    }

    fn matching_items<'a>(&'a self, settings: &'a Settings) -> impl Iterator<Item = Item> + 'a {
        Item::all().filter(|&item| {
            let in_section = match self.section {
                Section::All => true,
                Section::Modified => self.item_modified(item, settings),
                section => section == item.section(),
            };
            in_section && item.matches(&self.search.text)
        })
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
        for item in Item::all() {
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

fn number(
    value: u32,
    min: u32,
    max: u32,
    step: u32,
    change: fn(&mut Settings, u32),
    cx: &Context<SettingsPage>,
) -> Div {
    numeric_control(
        value,
        min,
        max,
        step,
        move |page, value, cx| {
            let mut s = preferences::current();
            change(&mut s, value);
            page.save(s, cx);
        },
        cx,
    )
}

pub(crate) fn numeric_control<V: 'static>(
    value: u32,
    min: u32,
    max: u32,
    step: u32,
    change: impl Fn(&mut V, u32, &mut Context<V>) + Copy + 'static,
    cx: &Context<V>,
) -> Div {
    // A track lets users cross large ranges in one click. The buttons
    // still offer a precise step at either side of the displayed value.
    let hit = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
    let track = hit.clone();
    let scale = gpui::canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            track.set(bounds);
            let mut bar = bounds;
            bar.origin.y += px(8.);
            bar.size.height = px(4.);
            w.paint_quad(gpui::fill(bar, rgb(0x454545)));
            let ratio = (value - min) as f32 / (max - min) as f32;
            bar.size.width *= ratio;
            w.paint_quad(gpui::fill(bar, rgb(ACCENT)));
            let thumb = gpui::Bounds::new(
                bar.top_right() - gpui::point(px(3.), px(5.)),
                gpui::size(px(6.), px(14.)),
            );
            w.paint_quad(gpui::fill(thumb, rgb(0x75beff)));
        },
    );
    let adjust = |label: &'static str, target: u32| {
        button(label, false)
            .when(target == value, |d| d.opacity(0.4))
            .when(target != value, |d| {
                d.on_click(cx.listener(move |page, _, _, cx| {
                    change(page, target, cx);
                }))
            })
    };
    div()
        .flex()
        .flex_wrap()
        .gap_1()
        .items_center()
        .child(
            div()
                .id("value-range")
                .w(px(150.))
                .h(px(20.))
                .px_1()
                .cursor_pointer()
                .child(scale.size_full())
                .on_click(cx.listener(move |page, click: &gpui::ClickEvent, _, cx| {
                    let bounds = hit.get();
                    if bounds.size.width <= px(0.) {
                        return;
                    }
                    let ratio =
                        ((click.position().x - bounds.left()) / bounds.size.width).clamp(0., 1.);
                    let value = min + (ratio * ((max - min) / step) as f32).round() as u32 * step;
                    change(page, value, cx);
                })),
        )
        .child(adjust("−", value.saturating_sub(step).max(min)))
        .child(
            div()
                .text_center()
                .min_w(px(60.))
                .bg(rgb(0x313131))
                .px_2()
                .py_1()
                .child(value.to_string()),
        )
        .child(adjust("+", value.saturating_add(step).min(max)))
        .child(
            div()
                .ml_2()
                .text_color(rgb(MUTED))
                .text_size(px(12.))
                .child(format!("{min} – {max}")),
        )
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

fn control(item: Item, s: &Settings, page: &SettingsPage, cx: &Context<SettingsPage>) -> Div {
    match item {
        Item::Appearance(item) => item.control(s, cx),
        Item::Interaction(item) => item.control(s, cx),
        Item::Network(item) => item.control(s, cx),
        Item::Files(item) => item.control(s, cx),
        Item::Restore => choices(
            s.restore_session,
            [(false, tr("关闭", "Off")), (true, tr("开启", "On"))],
            |s, v| s.restore_session = v,
            cx,
        ),
        Item::ProfileDirectory => profile_directory::control(&page.saved_profile, cx),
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

fn row(
    item: Item,
    settings: &Settings,
    page: &SettingsPage,
    cx: &Context<SettingsPage>,
) -> Stateful<Div> {
    let changed = page.item_modified(item, settings);
    let (zh, en) = item.title();
    let (detail, description) = item.description();
    div()
        .id(en)
        .flex_none()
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
                .when(changed && item != Item::ProfileDirectory, |d| {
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
        .child(control(item, settings, page, cx))
}

impl SettingsPage {
    fn navigation(&self, wide: bool, settings: &Settings, cx: &Context<Self>) -> Stateful<Div> {
        let sections = [
            Section::All,
            Section::General,
            Section::Terminal,
            Section::Appearance,
            Section::Interaction,
            Section::Network,
            Section::Files,
            Section::Modified,
        ];
        div()
            .id("settings-categories")
            .flex()
            .flex_none()
            .gap_1()
            .when(wide, |d| {
                d.flex_col()
                    .overflow_y_scroll()
                    .w(px(154.))
                    .pr_3()
                    .pt_2()
                    .border_r_1()
                    .border_color(rgb(BORDER))
            })
            .when(!wide, |d| {
                d.flex_wrap()
                    .max_h(px(78.))
                    .overflow_y_scroll()
                    .pb_2()
                    .text_size(px(12.))
            })
            .children(sections.into_iter().map(|section| {
                let active = section == self.section;
                div()
                    .id(("settings-section", section as usize))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .h(px(27.))
                    .cursor_pointer()
                    .text_color(rgb(FOREGROUND))
                    .when(active, |d| d.bg(rgb(0x37373d)))
                    .when(!active, |d| d.hover(|s| s.bg(rgb(0x2a2d2e))))
                    .child(section.label())
                    .when(section == Section::Modified, |d| {
                        let n = Item::all()
                            .filter(|&item| self.item_modified(item, settings))
                            .count();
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
                    "将当前配置目录内的全部设置恢复为默认值？",
                    "Reset all settings stored in the current profile to defaults?",
                )
            } else if section == Section::General {
                tr(
                    "重置当前配置目录内保存的通用设置？",
                    "Reset the general settings stored in the current profile?",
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
                !matches!(self.section, Section::All | Section::Modified),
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
        if let Some(picker) = &self.fonts {
            return picker.render(self, &settings, window, cx);
        }
        let wide = window.viewport_size().width >= px(690.);
        let results: Vec<_> = self.matching_items(&settings).collect();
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
            .children(results.iter().map(|&item| row(item, &settings, self, cx)));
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
    fn catalog_has_43_independently_searchable_settings() {
        let mut seen = std::collections::HashSet::new();
        for item in Item::all() {
            let (zh, en) = item.title();
            assert!(seen.insert(en), "duplicate control: {en}");
            assert!(item.matches(zh) && item.matches(en));
            assert!(!item.modified(&Settings::default()));
        }
        assert_eq!(seen.len(), 43);
        assert!(Item::ProfileDirectory.section() == Section::General);
    }

    #[test]
    fn search_in_both_languages_and_option_names() {
        for (item, words) in [
            (Item::Shell, "PowerShell  默认"),
            (Item::Language, "英文 system"),
            (Item::Directory, "启动  working"),
            (Item::ProfileDirectory, "配置 portable"),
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
            language: Language::English,
            ..Default::default()
        };
        assert!(Item::Shell.modified(&settings));
        for item in Item::all() {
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
