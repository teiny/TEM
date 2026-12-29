//! A searchable font picker inside the settings tab. Retain the original
//! search and scroll position until the user applies or cancels.
use super::*;
use crate::{
    appearance::{self as theme, SYSTEM_FONT, font_available, monospace_width},
    preferences::appearance::Appearance,
};
use gpui::{ScrollStrategy, UniformListScrollHandle, uniform_list};

struct Family {
    names: Vec<String>,
    key: String,
}

fn normalize(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .collect()
}

impl Family {
    fn new(mut names: Vec<String>) -> Option<Self> {
        names.retain(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control));
        if names.is_empty() {
            return None;
        }
        let key = normalize(&names.join("\n"));
        Some(Self { names, key })
    }

    fn contains(&self, name: &str) -> bool {
        self.names.iter().any(|s| s.eq_ignore_ascii_case(name))
    }

    fn resolved(&self, cx: &App) -> Option<&str> {
        self.names
            .iter()
            .find(|s| font_available(cx, s))
            .map(String::as_str)
    }
}

pub(super) struct Picker {
    previous: search::Search,
    families: Vec<Family>,
    results: Vec<usize>,
    selected: usize,
    scroll: UniformListScrollHandle,
    fixed_only: bool,
    fixed: Option<Vec<bool>>,
    error: bool,
}

impl Picker {
    fn new(names: Vec<Vec<String>>, current: &str, previous: search::Search) -> Self {
        let mut families: Vec<_> = names.into_iter().filter_map(Family::new).collect();
        families.sort_by_cached_key(|f| (!f.contains(current), f.names[0].to_lowercase()));
        families.dedup_by(|a, b| a.names[0].eq_ignore_ascii_case(&b.names[0]));
        Self {
            previous,
            results: (0..families.len()).collect(),
            families,
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            fixed_only: false,
            fixed: None,
            error: false,
        }
    }

    pub(super) fn filter(&mut self, query: &str) {
        let key = normalize(query);
        self.results = self
            .families
            .iter()
            .enumerate()
            .filter(|(i, f)| {
                (!self.fixed_only || self.fixed.as_ref().is_some_and(|v| v[*i]))
                    && f.key.contains(&key)
            })
            .map(|(i, _)| i)
            .collect();
        if !key.is_empty() {
            self.results.sort_by_key(|&i| {
                let family = &self.families[i];
                if family.contains(query.trim()) {
                    0
                } else if family.key.starts_with(&key) {
                    1
                } else {
                    2
                }
            });
        }
        self.select(0);
    }

    fn select(&mut self, index: usize) {
        self.error = false;
        self.selected = index.min(self.results.len().saturating_sub(1));
        if !self.results.is_empty() {
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Nearest);
        }
    }

    fn current(&self) -> Option<&Family> {
        self.results.get(self.selected).map(|&i| &self.families[i])
    }
}

pub(super) fn button_for(style: &Appearance, cx: &Context<SettingsPage>) -> Div {
    let face = theme::face();
    div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(
            button(tr("选择字体…", "Choose Font…"), false)
                .on_click(cx.listener(|page, _, w, cx| page.open_fonts(w, cx))),
        )
        .child(div().truncate().child(face.clone()))
        .when(
            !style.font.is_empty() && !style.font.eq_ignore_ascii_case(&face),
            |d| {
                d.child(div().text_color(rgb(0xe7b777)).child(tr(
                    format!("{} 不可用，已使用默认字体", style.font),
                    format!("{} unavailable. Using the default font.", style.font),
                )))
            },
        )
        .child(
            div()
                .font_family(face)
                .text_color(rgb(MUTED))
                .child("Aa 0O 1Il 中文"),
        )
}

impl SettingsPage {
    pub(crate) fn open_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fonts.is_some() || self.search.marked.is_some() {
            return;
        }
        self.confirm_reset = None;
        self.fonts = Some(Picker::new(
            theme::font_names(cx),
            &theme::face(),
            std::mem::take(&mut self.search),
        ));
        self.focus(window, cx);
        cx.notify();
    }

    fn dismiss_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.fonts.take() {
            self.search = picker.previous;
        }
        self.focus(window, cx);
        cx.notify();
    }

    fn apply_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.marked.is_some() {
            return;
        }
        let Some(picker) = self.fonts.as_mut() else {
            return;
        };
        let name = match picker.current() {
            Some(family) => family.resolved(cx),
            None if !picker.fixed_only => {
                let name = self.search.text.trim();
                font_available(cx, name).then_some(name)
            }
            None => None,
        };
        let Some(name) = name else {
            picker.error = true;
            cx.notify();
            return;
        };
        let mut settings = preferences::current();
        settings.appearance.font = if name.eq_ignore_ascii_case(SYSTEM_FONT) {
            String::new()
        } else {
            name.to_owned()
        };
        self.dismiss_fonts(window, cx);
        self.save(settings, cx);
    }

    pub(super) fn font_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(picker) = self.fonts.as_mut() else {
            return false;
        };
        match key {
            "escape" => self.dismiss_fonts(window, cx),
            "enter" => self.apply_font(window, cx),
            "up" => picker.select(picker.selected.saturating_sub(1)),
            "down" => picker.select(picker.selected + 1),
            "pageup" => picker.select(picker.selected.saturating_sub(7)),
            "pagedown" => picker.select(picker.selected + 7),
            _ => return false,
        }
        cx.notify();
        true
    }
}

use gpui::App;

impl Picker {
    fn row(
        &self,
        index: usize,
        owner: &gpui::WeakEntity<SettingsPage>,
        wide: bool,
    ) -> Stateful<Div> {
        let family = &self.families[self.results[index]];
        let owner = owner.clone();
        let name = family.names[0].clone();
        let active = self.selected == index;
        let applied = family.contains(&theme::face());
        div()
            .id(("font", self.results[index]))
            .w_full()
            .h(px(32.))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .cursor_pointer()
            .when(active, |d| {
                d.bg(rgb(0x04395e)).border_1().border_color(rgb(ACCENT))
            })
            .when(!active, |d| d.hover(|s| s.bg(rgb(0x37373d))))
            .child(
                div()
                    .w(px(15.))
                    .flex_none()
                    .when(applied, |d| d.child(icon(Icon::Check, 14., 0x75beff))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(name.clone())
                    .when_some(family.names.get(1), |d, alias| {
                        d.child(
                            div()
                                .ml_2()
                                .truncate()
                                .text_color(rgb(MUTED))
                                .child(alias.clone()),
                        )
                    })
                    .flex()
                    .items_center(),
            )
            .when(wide, |d| {
                d.child(
                    div()
                        .flex_none()
                        .font_family(name)
                        .text_size(px(15.))
                        .child("Aa 0O 1Il  中文"),
                )
            })
            .on_click(move |event, window, cx| {
                let _ = owner.update(cx, |page, cx| {
                    if let Some(picker) = &mut page.fonts {
                        picker.select(index);
                        if event.click_count() >= 2 {
                            page.apply_font(window, cx);
                        }
                        cx.notify();
                    }
                });
            })
    }

    pub(super) fn render(
        &self,
        page: &SettingsPage,
        settings: &Settings,
        window: &Window,
        cx: &Context<SettingsPage>,
    ) -> Div {
        let wide = window.viewport_size().width >= px(625.);
        let compact = window.viewport_size().height < px(460.);
        let current = self.current().and_then(|f| f.resolved(cx));
        let view = cx.weak_entity();
        let palette = settings.appearance.scheme.palette();
        let can_try =
            !self.fixed_only && self.current().is_none() && !page.search.text.trim().is_empty();
        let can_apply = current.is_some() || can_try;
        let list = uniform_list("font-results", self.results.len(), move |range, _, cx| {
            let Some(entity) = view.upgrade() else {
                return vec![];
            };
            let Some(picker) = &entity.read(cx).fonts else {
                return vec![];
            };
            range.map(|index| picker.row(index, &view, wide)).collect()
        })
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0()
        .w_full();
        let panel = div()
            .flex()
            .flex_col()
            .size_full()
            .max_w(px(660.))
            .max_h(px(550.))
            .bg(rgb(0x252526))
            .rounded_md()
            .border_1()
            .border_color(rgb(0x454545))
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("终端字体", "Terminal Font")),
                    )
                    .child(
                        button(tr("仅等宽", "Monospace only"), self.fixed_only).on_click(
                            cx.listener(|page, _, _, cx| {
                                let Some(picker) = &mut page.fonts else {
                                    return;
                                };
                                if picker.fixed.is_none() {
                                    picker.fixed = Some(
                                        picker
                                            .families
                                            .iter()
                                            .map(|f| {
                                                f.resolved(cx).is_some_and(|name| {
                                                    monospace_width(cx, name, gpui::px(16.))
                                                        .is_some()
                                                })
                                            })
                                            .collect(),
                                    );
                                }
                                picker.fixed_only = !picker.fixed_only;
                                picker.filter(&page.search.text);
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(div().px_3().pb_2().flex_none().child(page.search_bar(
                self.results.len(),
                window,
                cx,
            )))
            .when(self.results.is_empty(), |d| {
                d.child(div().flex_1().min_h_0().p_3().text_color(rgb(MUTED)).child(
                    if self.fixed_only {
                        tr(
                            "没有匹配项。关闭“仅等宽”可查看所有字体。",
                            "No matches. Disable Monospace only to see all fonts.",
                        )
                    } else {
                        tr(
                            "列表中未找到。输入完整字体族名后按 Enter 尝试加载。",
                            "No matches. Enter a full family name and press Enter to try it.",
                        )
                    },
                ))
            })
            .when(!self.results.is_empty(), |d| d.child(list))
            .when_some(current, |d, name| {
                let mono = monospace_width(cx, name, gpui::px(16.)).is_some();
                d.child(
                    div()
                        .flex_none()
                        .mx_3()
                        .mt_1()
                        .px_3()
                        .py_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(BORDER))
                        .bg(gpui::rgb(palette.bg))
                        .text_color(gpui::rgb(palette.fg))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(px(12.))
                                .child(div().flex_1().truncate().child(name.to_owned()))
                                .child(div().flex_none().child(if mono {
                                    tr("等宽", "Monospace")
                                } else {
                                    tr("按网格绘制", "Grid aligned")
                                })),
                        )
                        .when(!compact, |d| {
                            d.child(
                                div()
                                    .mt_1()
                                    .font_family(name.to_owned())
                                    .text_size(theme::font_size().min(px(24.)))
                                    .truncate()
                                    .child("Aa 0O 1Il  {} []  =>  ~/tem  中文测试"),
                            )
                        }),
                )
            })
            .when(
                self.error || (self.current().is_some() && current.is_none()),
                |d| {
                    d.child(div().px_3().text_color(rgb(0xf48771)).child(tr(
                        "无法加载该字体，请核对名称或重新打开选择器。",
                        "Font unavailable. Check the name or reopen the picker.",
                    )))
                },
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .when(wide, |d| {
                                d.child(tr(
                                    "↑ ↓ 预览    Enter 应用    Esc 取消",
                                    "↑ ↓ Preview    Enter Apply    Esc Cancel",
                                ))
                            }),
                    )
                    .child(
                        button(tr("取消", "Cancel"), false)
                            .on_click(cx.listener(|page, _, w, cx| page.dismiss_fonts(w, cx))),
                    )
                    .child(
                        button(
                            if can_try {
                                tr("尝试加载", "Try Font")
                            } else {
                                tr("应用", "Apply")
                            },
                            can_apply,
                        )
                        .when(!can_apply, |d| d.opacity(0.5))
                        .when(can_apply, |d| {
                            d.on_click(cx.listener(|page, _, w, cx| page.apply_font(w, cx)))
                        }),
                    ),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .p_2()
            .text_size(px(13.))
            .text_color(rgb(FOREGROUND))
            .track_focus(&page.focus)
            .on_key_down(cx.listener(SettingsPage::key_down))
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_family_names_find_the_same_result_even_if_the_width_check_fails() {
        let mut picker = Picker::new(
            vec![
                vec!["Sarasa Mono SC".into(), "等距更纱黑体 SC".into()],
                vec!["Consolas".into()],
                vec!["Example Sans".into()],
            ],
            "Consolas",
            Default::default(),
        );
        assert_eq!(picker.results.len(), 3);
        assert!(picker.current().unwrap().contains("Consolas"));
        picker.fixed = Some(vec![true, false, false]);
        for term in [
            "sarasa MONO sc",
            "sarasa-mono_sc",
            "等距更纱黑体 SC",
            "更纱",
        ] {
            picker.filter(term);
            assert_eq!(picker.results.len(), 1);
            assert!(picker.current().unwrap().contains("Sarasa Mono SC"));
        }
        picker.fixed_only = true;
        picker.filter("更纱");
        assert!(picker.current().is_none());
        picker.fixed_only = false;
        picker.filter("更纱");
        assert!(picker.current().is_some());
    }

    #[test]
    fn full_name_outranks_prefix_and_selection_stays_in_bounds() {
        let mut picker = Picker::new(
            vec![vec!["Example Medium".into()], vec!["Example".into()]],
            "Example Medium",
            Default::default(),
        );
        picker.filter("example");
        assert!(picker.current().unwrap().contains("Example"));
        picker.select(10);
        assert_eq!(picker.selected, 1);
        picker.filter("absent");
        assert!(picker.current().is_none());
        picker.select(1);
        assert_eq!(picker.selected, 0);
    }
}
