use super::*;
use gpui::{
    Bounds, ElementInputHandler, EntityInputHandler, KeyDownEvent, MouseButton, Pixels, Point,
    UTF16Selection, canvas,
};
use std::ops::Range;
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
pub(super) struct Search {
    pub(super) text: String,
    pub(super) marked: Option<Range<usize>>,
    selection: Range<usize>,
}

// GPUI reports UTF-16 offsets. Never split a surrogate pair or a UTF-8 scalar.
fn bytes(text: &str, range: Range<usize>) -> Option<Range<usize>> {
    let offset = |mut units: usize| {
        for (i, ch) in text.char_indices() {
            if units == 0 {
                return Some(i);
            }
            units = units.checked_sub(ch.len_utf16())?;
        }
        (units == 0).then_some(text.len())
    };
    (range.start <= range.end).then_some(offset(range.start)?..offset(range.end)?)
}

impl Search {
    fn utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.text[..range.start].encode_utf16().count()
            ..self.text[..range.end].encode_utf16().count()
    }

    fn replace(&mut self, range: Option<Range<usize>>, text: &str) -> Option<Range<usize>> {
        let range = match range {
            Some(range) => bytes(&self.text, range)?,
            None => self
                .marked
                .clone()
                .unwrap_or_else(|| self.selection.clone()),
        };
        if text.chars().any(char::is_control) || self.text.len() - range.len() + text.len() > 1024 {
            return None;
        }
        let inserted = range.start..range.start + text.len();
        self.text.replace_range(range, text);
        self.selection = inserted.end..inserted.end;
        self.marked = None;
        Some(inserted)
    }
}

impl SettingsPage {
    fn updated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = &mut self.fonts {
            picker.filter(&self.search.text);
        } else {
            self.scroll.set_offset(Default::default());
        }
        self.confirm_reset = None;
        window.notify_text_input_changed(&self.focus);
        window.invalidate_character_coordinates();
        cx.notify();
    }

    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search.marked.is_some() || event.prefer_character_input {
            return;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let command = mods.control || mods.platform;
        if self.fonts.is_some() && self.font_key(key, window, cx) {
            cx.stop_propagation();
            return;
        }
        let text = &self.search.text;
        let range = self.search.selection.clone();
        let left = text.floor_char_boundary(range.start.saturating_sub(1));
        let right = text.ceil_char_boundary(range.end + 1);
        match key {
            "escape" if self.confirm_reset.is_some() => self.confirm_reset = None,
            "a" | "f" if command => self.search.selection = 0..text.len(),
            "v" if command => {
                if let Some(value) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace_text_in_range(
                        None,
                        value.trim_end_matches(['\r', '\n']),
                        window,
                        cx,
                    );
                }
            }
            "backspace" | "delete" => {
                if range.is_empty() {
                    self.search.selection = if key == "delete" {
                        range.end..right
                    } else {
                        left..range.start
                    };
                }
                self.replace_text_in_range(None, "", window, cx);
            }
            "home" | "end" | "left" | "right" => {
                let cursor = match key {
                    "home" => 0,
                    "end" => text.len(),
                    "left" if range.is_empty() => left,
                    "left" => range.start,
                    _ if range.is_empty() => right,
                    _ => range.end,
                };
                self.search.selection = cursor..cursor;
            }
            _ => return,
        }
        window.notify_text_selection_changed(&self.focus);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn search_bar(
        &self,
        count: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let focus = self.focus.clone();
        let active = focus.is_focused(window);
        let owner = cx.entity();
        let input = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, owner), cx);
            },
        );
        let text = &self.search.text;
        let range = self.search.selection.clone();
        div()
            .id("settings-search")
            .relative()
            .flex()
            .items_center()
            .flex_none()
            .h(px(32.))
            .px_2()
            .gap_2()
            .cursor_text()
            .rounded_sm()
            .bg(rgb(0x313131))
            .border_1()
            .border_color(rgb(if active { ACCENT } else { 0x454545 }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|page, _, window, cx| page.focus(window, cx)),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(input.absolute().inset_0())
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_start()
                            .child(text[..range.start].to_owned()),
                    )
                    .when(range.is_empty() && active, |d| {
                        d.child(div().flex_none().h(px(16.)).w(px(1.)).bg(rgb(FOREGROUND)))
                    })
                    .when(!range.is_empty(), |d| {
                        d.child(
                            div()
                                .bg(rgb(0x264f78))
                                .child(text[range.clone()].to_owned()),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(text[range.end..].to_owned()),
                    )
                    .when(text.is_empty(), |d| {
                        d.child(div().text_color(rgb(MUTED)).child(if self.fonts.is_some() {
                            tr(
                                "搜索字体名称或输入完整字体族名",
                                "Search fonts or type a full family name",
                            )
                        } else {
                            tr("搜索设置", "Search settings")
                        }))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .child(tr(format!("{count} 项"), format!("{count} results"))),
            )
            .when(!text.is_empty(), |d| {
                d.child(
                    div()
                        .id("settings-clear")
                        .cursor_pointer()
                        .p_1()
                        .rounded_sm()
                        .hover(|s| s.bg(rgb(0x454545)))
                        .tooltip(|_, cx| {
                            cx.new(|_| Hint(tr("清除搜索", "Clear Search").into()))
                                .into()
                        })
                        .on_click(cx.listener(|page, _, window, cx| {
                            page.search = Search::default();
                            page.updated(window, cx);
                        }))
                        .child(icon(Icon::Close, 14., FOREGROUND)),
                )
            })
    }
}

impl EntityInputHandler for SettingsPage {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let part = self
            .search
            .text
            .get(bytes(&self.search.text, range.clone())?)?;
        *adjusted = Some(range);
        Some(part.to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.search.utf16(&self.search.selection),
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.search.marked.as_ref().map(|r| self.search.utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.marked.take().is_some() {
            self.updated(window, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.focus.is_focused(window) && self.search.replace(range, text).is_some() {
            self.updated(window, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window) {
            return;
        }
        if let Some(inserted) = self.search.replace(range, text) {
            if let Some(r) = selection.and_then(|r| bytes(text, r)) {
                self.search.selection = inserted.start + r.start..inserted.start + r.end;
            }
            if !inserted.is_empty() {
                self.search.marked = Some(inserted);
            }
            self.updated(window, cx);
        }
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        mut bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let before = &self.search.text[..self.search.selection.end];
        bounds.origin.x += px(before.width() as f32 * 7.).min(bounds.size.width);
        bounds.size.width = px(1.);
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_replaces_composition_with_utf16_offsets() {
        let mut search = Search::default();
        search.replace(None, "📁").unwrap();
        search.marked = search.replace(None, "mulu");
        search.replace(None, "目录").unwrap();
        assert_eq!(search.text, "📁目录");
        assert_eq!(search.utf16(&search.selection), 4..4);
        assert!(search.replace(Some(1..2), "x").is_none());
        assert!(search.replace(None, "a\nb").is_none());
        search.replace(Some(0..2), "启动").unwrap();
        assert_eq!(search.text, "启动目录");
    }
}
