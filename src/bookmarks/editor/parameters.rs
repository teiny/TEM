use super::*;
use crate::{
    preferences::{self, interaction::Bell, network::Panel},
    settings::numeric_control,
};
use terminal::TerminalOverrides;

const INHERIT: (&str, &str) = ("跟随全局", "Inherit");

fn choices<T: Copy + PartialEq + 'static>(
    label: &'static str,
    current: Option<T>,
    global: T,
    options: [(T, &'static str); 3],
    set: fn(&mut TerminalOverrides, Option<T>),
    cx: &Context<BookmarkDialog>,
) -> Stateful<Div> {
    let effective = options
        .iter()
        .find(|(v, _)| *v == global)
        .map_or("", |(_, name)| *name);
    let option = |value: Option<T>, text| {
        button(text, current == value).on_click(cx.listener(move |dialog, _, _, cx| {
            set(&mut dialog.draft.terminal, value);
            cx.notify();
        }))
    };
    div()
        .id(label)
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .child(div().w(px(105.)).child(label))
        .child(option(None, tr(INHERIT.0, INHERIT.1)))
        .children(options.map(|(v, name)| option(Some(v), name)))
        .when(current.is_none(), |d| {
            d.child(div().text_color(rgb(MUTED)).child(effective))
        })
}

fn number(
    label: &'static str,
    current: Option<u32>,
    global: u32,
    range: std::ops::RangeInclusive<u32>,
    set: fn(&mut TerminalOverrides, Option<u32>),
    cx: &Context<BookmarkDialog>,
) -> Stateful<Div> {
    let value = current.unwrap_or(global);
    let change = move |dialog: &mut BookmarkDialog, value, cx: &mut Context<BookmarkDialog>| {
        set(&mut dialog.draft.terminal, value);
        cx.notify();
    };
    div()
        .id(label)
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .flex_wrap()
                .child(div().flex_1().child(label))
                .child(
                    button(tr(INHERIT.0, INHERIT.1), current.is_none())
                        .on_click(cx.listener(move |dialog, _, _, cx| change(dialog, None, cx))),
                )
                .child(button(tr("自定义", "Custom"), current.is_some()).on_click(
                    cx.listener(move |dialog, _, _, cx| change(dialog, Some(value), cx)),
                )),
        )
        .child(numeric_control(
            value,
            *range.start(),
            *range.end(),
            1,
            move |dialog, value, cx| change(dialog, Some(value), cx),
            cx,
        ))
}

impl BookmarkDialog {
    pub(super) fn terminal_parameters(&self, cx: &Context<Self>) -> Div {
        let prefs = self.draft.terminal;
        let global = preferences::network::current();
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("terminal-parameters")
                    .flex_1()
                    .flex()
                    .gap_2()
                    .cursor_pointer()
                    .child(if self.parameters_open { "▾" } else { "▸" })
                    .child(tr("终端参数", "Terminal Parameters"))
                    .on_click(cx.listener(|dialog, _, _, cx| {
                        dialog.parameters_open = !dialog.parameters_open;
                        cx.notify();
                    })),
            )
            .when(prefs.is_empty(), |d| {
                d.child(
                    div()
                        .text_color(rgb(MUTED))
                        .child(tr("跟随全局", "Inherit global settings")),
                )
            })
            .when(!prefs.is_empty(), |d| {
                d.child(
                    button(tr("全部跟随全局", "Inherit all"), false).on_click(cx.listener(
                        |dialog, _, _, cx| {
                            dialog.draft.terminal = TerminalOverrides::default();
                            cx.notify();
                        },
                    )),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pt_2()
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(header)
            .when(self.parameters_open, |d| {
                d.child(choices(
                    tr("响铃", "Bell"),
                    prefs.bell,
                    preferences::interaction().bell,
                    [
                        (Bell::Off, tr("关闭", "Off")),
                        (Bell::Sound, tr("声音", "Sound")),
                        (Bell::Visual, tr("视觉", "Visual")),
                    ],
                    |t, v| t.bell = v,
                    cx,
                ))
                .child(number(
                    tr("连接超时（秒）", "Connection timeout (s)"),
                    prefs.connect_timeout,
                    global.connect_timeout,
                    1..=120,
                    |t, v| t.connect_timeout = v,
                    cx,
                ))
                .child(number(
                    tr("心跳间隔（秒，0 关闭）", "Keepalive (s, 0 disables)"),
                    prefs.keepalive,
                    global.keepalive,
                    0..=300,
                    |t, v| t.keepalive = v,
                    cx,
                ))
                .child(number(
                    tr("最大未响应次数", "Max missed replies"),
                    prefs.max_missed,
                    global.max_missed,
                    1..=30,
                    |t, v| t.max_missed = v,
                    cx,
                ))
                .child(choices(
                    tr("连接后面板", "After login"),
                    prefs.panel,
                    global.panel,
                    [
                        (Panel::Keep, tr("保持", "Keep")),
                        (Panel::Files, tr("打开 SFTP", "Open SFTP")),
                        (Panel::Collapse, tr("收起", "Collapse")),
                    ],
                    |t, v| t.panel = v,
                    cx,
                ))
            })
    }
}
