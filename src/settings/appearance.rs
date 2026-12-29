use super::*;
use crate::{
    appearance::{SYSTEM_FONT, monospace_width},
    preferences::appearance::{Appearance, Cursor, Scheme, Theme},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OptionId {
    Theme,
    Palette,
    Font,
    Size,
    Height,
    Zoom,
    Cursor,
    Blink,
    Opacity,
}

impl OptionId {
    pub(super) const ALL: [Self; 9] = [
        Self::Theme,
        Self::Palette,
        Self::Font,
        Self::Size,
        Self::Height,
        Self::Zoom,
        Self::Cursor,
        Self::Blink,
        Self::Opacity,
    ];

    pub(super) fn title(self) -> (&'static str, &'static str) {
        match self {
            Self::Theme => ("界面主题", "Color Theme"),
            Self::Palette => ("终端配色方案", "Terminal Color Scheme"),
            Self::Font => ("终端字体", "Terminal Font"),
            Self::Size => ("终端字号", "Terminal Font Size"),
            Self::Height => ("终端行高", "Terminal Line Height"),
            Self::Zoom => ("界面缩放", "Interface Zoom"),
            Self::Cursor => ("光标样式", "Cursor Style"),
            Self::Blink => ("光标闪烁", "Cursor Blink"),
            Self::Opacity => ("窗口透明度", "Window Opacity"),
        }
    }

    pub(super) fn description(self) -> (&'static str, &'static str) {
        match self {
            Self::Theme => (
                "应用于菜单、侧栏和标签页，终端配色可独立选择。",
                "Applies to menus, sidebars and tabs. Terminal colors are independent.",
            ),
            Self::Palette => (
                "设置终端背景、文字、选区和 ANSI 颜色。",
                "Set the terminal background, foreground, selection and ANSI colors.",
            ),
            Self::Font => (
                "选择本机等宽字体。字体不可用时使用平台默认字体。",
                "Select an installed monospace family. Missing fonts use the platform default.",
            ),
            Self::Size => (
                "以逻辑像素为单位，同时调整终端行列数。",
                "Size in logical pixels. Rows and columns adapt automatically.",
            ),
            Self::Height => (
                "按字号的百分比设置行高。",
                "Line height as a percentage of the font size.",
            ),
            Self::Zoom => (
                "按百分比缩放工作区和终端。",
                "Scale the workspace and terminal by a percentage.",
            ),
            Self::Cursor => (
                "终端程序隐藏光标时不显示。",
                "A terminal program can hide the cursor.",
            ),
            Self::Blink => (
                "仅在当前聚焦的终端中闪烁。",
                "Blink in the focused terminal only.",
            ),
            Self::Opacity => (
                "100 为完全不透明。实际效果取决于系统合成器。",
                "100 is fully opaque. Requires compositor support.",
            ),
        }
    }

    pub(super) fn keywords(self) -> &'static str {
        match self {
            Self::Theme => "深色 浅色 跟随系统 dark light system",
            Self::Palette => "VS Code Dark One Dark Dracula Solarized GitHub Light",
            Self::Font => "Consolas Menlo monospace 等宽字体",
            Self::Cursor => "block bar underline 方块 竖线 下划线",
            Self::Opacity => "transparency 透明",
            _ => "appearance 显示 外观",
        }
    }

    pub(super) fn reset(self, s: &mut Settings) {
        let a = &mut s.appearance;
        let d = Appearance::default();
        match self {
            Self::Theme => a.theme = d.theme,
            Self::Palette => a.scheme = d.scheme,
            Self::Font => a.font.clear(),
            Self::Size => a.size = d.size,
            Self::Height => a.line_height = d.line_height,
            Self::Zoom => a.zoom = d.zoom,
            Self::Cursor => a.cursor = d.cursor,
            Self::Blink => a.blink = d.blink,
            Self::Opacity => a.opacity = d.opacity,
        }
    }

    pub(super) fn control(
        self,
        s: &Settings,
        fonts: Option<&[String]>,
        cx: &Context<SettingsPage>,
    ) -> Div {
        let a = &s.appearance;
        match self {
            Self::Theme => choices(
                a.theme,
                [
                    (Theme::Dark, tr("深色", "Dark")),
                    (Theme::Light, tr("浅色", "Light")),
                    (Theme::System, tr("跟随系统", "System")),
                ],
                |s, v| s.appearance.theme = v,
                cx,
            ),
            Self::Palette => div().flex().flex_wrap().gap_2().children(
                [
                    (Scheme::CodeDark, "VS Code Dark"),
                    (Scheme::OneDark, "One Dark"),
                    (Scheme::Dracula, "Dracula"),
                    (Scheme::Solarized, "Solarized Dark"),
                    (Scheme::GithubLight, "GitHub Light"),
                ]
                .into_iter()
                .map(|(scheme, label)| {
                    let p = scheme.palette();
                    div()
                        .id(label)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .bg(gpui::rgb(p.bg))
                        .text_color(gpui::rgb(p.fg))
                        .px_2()
                        .py_1()
                        .border_2()
                        .border_color(rgb(if scheme == a.scheme { ACCENT } else { 0x454545 }))
                        .hover(|d| d.border_color(rgb(0x75beff)))
                        .child(label)
                        .child(
                            div().flex().gap_1().children(
                                p.ansi[1..7]
                                    .iter()
                                    .map(|&color| div().w(px(10.)).h(px(5.)).bg(gpui::rgb(color))),
                            ),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let mut s = preferences::current();
                            s.appearance.scheme = scheme;
                            view.save(s, cx);
                        }))
                }),
            ),
            Self::Font => font_picker(a, fonts, cx),
            Self::Size => number(a.size, 10, 36, 1, |s, v| s.appearance.size = v, cx),
            Self::Height => number(
                a.line_height,
                100,
                200,
                5,
                |s, v| s.appearance.line_height = v,
                cx,
            ),
            Self::Zoom => number(a.zoom, 80, 200, 10, |s, v| s.appearance.zoom = v, cx),
            Self::Opacity => number(a.opacity, 50, 100, 5, |s, v| s.appearance.opacity = v, cx),
            Self::Cursor => choices(
                a.cursor,
                [
                    (Cursor::Bar, tr("竖线", "Bar")),
                    (Cursor::Block, tr("方块", "Block")),
                    (Cursor::Underline, tr("下划线", "Underline")),
                ],
                |s, v| s.appearance.cursor = v,
                cx,
            ),
            Self::Blink => choices(
                a.blink,
                [(false, tr("关闭", "Off")), (true, tr("开启", "On"))],
                |s, v| s.appearance.blink = v,
                cx,
            ),
        }
    }
}

fn font_picker(a: &Appearance, fonts: Option<&[String]>, cx: &Context<SettingsPage>) -> Div {
    let selected = if a.font.is_empty() {
        SYSTEM_FONT
    } else {
        &a.font
    };
    let family = crate::appearance::face();
    let text = if family == selected {
        family.to_string()
    } else {
        format!("{selected} → {family}")
    };
    let mut picker = div().flex().flex_col().gap_1().child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                button(tr("选择字体…", "Choose Font…"), false).on_click(cx.listener(
                    |page, _, _, cx| {
                        page.fonts = if page.fonts.is_some() {
                            None
                        } else {
                            Some(
                                cx.text_system()
                                    .all_font_names()
                                    .into_iter()
                                    .filter(|name| {
                                        !name.starts_with('@')
                                            && monospace_width(cx, name, gpui::px(16.)).is_some()
                                    })
                                    .collect(),
                            )
                        };
                        cx.notify();
                    },
                )),
            )
            .child(text),
    );
    if let Some(fonts) = fonts {
        picker = picker.child(
            div()
                .id("font-list")
                .max_h(px(190.))
                .overflow_y_scroll()
                .bg(rgb(0x252526))
                .children(fonts.iter().enumerate().map(|(index, name)| {
                    let name = name.clone();
                    div()
                        .id(("family", index))
                        .px_2()
                        .py_1()
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(0x37373d)))
                        .font_family(name.clone())
                        .child(format!("{name}   Aa0  I1l"))
                        .on_click(cx.listener(move |page, _, _, cx| {
                            let mut s = preferences::current();
                            s.appearance.font = name.clone();
                            page.fonts = None;
                            page.save(s, cx);
                        }))
                })),
        );
    }
    picker
}
