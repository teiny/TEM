use super::*;
use crate::preferences::interaction::{Bell, CtrlV, Interaction, Multiline, RightClick};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OptionId {
    Copy,
    RightClick,
    CtrlV,
    Multiline,
    Limit,
    History,
    Wheel,
    Bell,
}

impl OptionId {
    pub(super) const ALL: [Self; 8] = [
        Self::Copy,
        Self::RightClick,
        Self::CtrlV,
        Self::Multiline,
        Self::Limit,
        Self::History,
        Self::Wheel,
        Self::Bell,
    ];

    pub(super) fn title(self) -> (&'static str, &'static str) {
        match self {
            Self::Copy => ("选中自动复制", "Copy on Selection"),
            Self::RightClick => ("鼠标右键行为", "Right Click"),
            Self::CtrlV => ("Ctrl+V 粘贴", "Paste with Ctrl+V"),
            Self::Multiline => ("多行粘贴保护", "Multiline Paste"),
            Self::Limit => ("大段文本粘贴确认", "Large Paste Warning"),
            Self::History => ("历史回滚行数", "Scrollback Lines"),
            Self::Wheel => ("鼠标滚轮速度", "Wheel Speed"),
            Self::Bell => ("终端响铃", "Terminal Bell"),
        }
    }

    pub(super) fn description(self) -> (&'static str, &'static str) {
        match self {
            Self::Copy => (
                "拖选文本后松开鼠标，即可复制到剪贴板。",
                "Copy selected text to the clipboard when you release the mouse.",
            ),
            Self::RightClick => (
                "Vim 等程序请求鼠标时优先接收事件。按住 Shift 可在本地选取文本或使用右键操作。",
                "Apps such as Vim get mouse events when requested. Hold Shift to select text or use the local right-click action.",
            ),
            Self::CtrlV => (
                "未用于粘贴时，Ctrl+V 会交给终端程序。Ctrl+Shift+V 始终粘贴。",
                "Forward Ctrl+V to the program when paste is disabled. Ctrl+Shift+V always pastes.",
            ),
            Self::Multiline => (
                "直接粘贴多行可能执行命令。合并为单行会将换行和制表符替换为空格。",
                "Pasting multiple lines can run commands. Single line replaces line breaks and tabs with spaces.",
            ),
            Self::Limit => (
                "超过指定字符数时确认。关闭此提醒不影响多行粘贴保护。",
                "Ask before pasting more than this many characters. Turning this off leaves multiline protection unchanged.",
            ),
            Self::History => (
                "每个终端最多保留的历史行数。调低上限会丢弃较早的输出。",
                "Maximum lines of history per terminal. Lowering the limit discards older output.",
            ),
            Self::Wheel => (
                "每次滚动 1 至 10 行。",
                "Scroll 1 to 10 lines per wheel step.",
            ),
            Self::Bell => (
                "选择程序发出响铃信号时的提示方式。",
                "Choose how the terminal responds to the bell signal.",
            ),
        }
    }

    pub(super) fn keywords(self) -> &'static str {
        match self {
            Self::Copy => "drag select clipboard 自动 复制 选区 鼠标",
            Self::RightClick => "context menu tmux paste mouse 右键 菜单 粘贴",
            Self::CtrlV => "ctrl v paste ssh local remote 快捷键 本地 远程",
            Self::Multiline => "preview confirmation newline bracketed 预览 确认 换行",
            Self::Limit => "long clipboard threshold limit confirm 阈值 剪贴板",
            Self::History => "history buffer scroll lines 滚动 缓冲 输出",
            Self::Wheel => "mouse sensitivity 滚动 灵敏度 行数",
            Self::Bell => "beep sound flash visual 声音 视觉 闪烁",
        }
    }

    pub(super) fn reset(self, settings: &mut Settings) {
        let p = &mut settings.interaction;
        let default = Interaction::default();
        match self {
            Self::Copy => p.copy_on_select = default.copy_on_select,
            Self::RightClick => p.right_click = default.right_click,
            Self::CtrlV => p.ctrl_v = default.ctrl_v,
            Self::Multiline => p.multiline = default.multiline,
            Self::Limit => p.paste_limit = default.paste_limit,
            Self::History => p.history = default.history,
            Self::Wheel => p.wheel_lines = default.wheel_lines,
            Self::Bell => p.bell = default.bell,
        }
    }

    pub(super) fn control(self, s: &Settings, cx: &Context<SettingsPage>) -> Div {
        let p = s.interaction;
        match self {
            Self::Copy => choices(
                p.copy_on_select,
                [(false, tr("关闭", "Off")), (true, tr("开启", "On"))],
                |s, v| s.interaction.copy_on_select = v,
                cx,
            ),
            Self::RightClick => choices(
                p.right_click,
                [
                    (RightClick::Menu, tr("显示菜单", "Show Menu")),
                    (RightClick::Paste, tr("粘贴", "Paste")),
                    (RightClick::Terminal, tr("交给终端程序", "Pass Through")),
                ],
                |s, v| s.interaction.right_click = v,
                cx,
            ),
            Self::CtrlV => choices(
                p.ctrl_v,
                [
                    (CtrlV::Local, tr("仅本地终端", "Local Only")),
                    (CtrlV::Always, tr("始终粘贴", "Always Paste")),
                    (CtrlV::Terminal, tr("交给终端程序", "Pass Through")),
                ],
                |s, v| s.interaction.ctrl_v = v,
                cx,
            ),
            Self::Multiline => choices(
                p.multiline,
                [
                    (Multiline::Preview, tr("预览确认", "Preview")),
                    (Multiline::Direct, tr("直接粘贴", "Paste Directly")),
                    (Multiline::Flatten, tr("合并为单行", "Single Line")),
                ],
                |s, v| s.interaction.multiline = v,
                cx,
            ),
            Self::Limit => choices(
                p.paste_limit != 0,
                [(false, tr("关闭", "Off")), (true, tr("开启", "On"))],
                |s, enabled| {
                    if !enabled {
                        s.interaction.paste_limit = 0;
                    } else if s.interaction.paste_limit == 0 {
                        s.interaction.paste_limit = Interaction::default().paste_limit;
                    }
                },
                cx,
            )
            .when(p.paste_limit > 0, |d| {
                d.child(number(
                    p.paste_limit,
                    500,
                    100000,
                    500,
                    |s, v| s.interaction.paste_limit = v,
                    cx,
                ))
            }),
            Self::History => number(
                p.history as u32,
                1000,
                100000,
                1000,
                |s, v| s.interaction.history = v as usize,
                cx,
            ),
            Self::Wheel => number(
                p.wheel_lines,
                1,
                10,
                1,
                |s, v| s.interaction.wheel_lines = v,
                cx,
            ),
            Self::Bell => choices(
                p.bell,
                [
                    (Bell::Off, tr("关闭", "Off")),
                    (Bell::Sound, tr("声音", "Sound")),
                    (Bell::Visual, tr("视觉提示", "Visual")),
                ],
                |s, v| s.interaction.bell = v,
                cx,
            ),
        }
    }
}
