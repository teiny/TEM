use super::*;
use gpui::{
    ClipboardItem, ElementInputHandler, EntityInputHandler, KeyDownEvent, MouseDownEvent,
    MouseMoveEvent, Point, ShapedLine, TextAlign, UTF16Selection, canvas, fill, size,
};
use std::ops::Range;
use zeroize::Zeroize;

#[derive(Default)]
pub(super) struct Field {
    pub(super) text: String,
    pub(super) marked: Option<Range<usize>>,
    anchor: usize,
    head: usize,
    layout: Option<(ShapedLine, Pixels)>,
}

// System IMEs use UTF-16 offsets. Never slice in the middle of a surrogate pair.
fn bytes(text: &str, range: Range<usize>) -> Option<Range<usize>> {
    let offset = |mut units: usize| {
        for (i, c) in text.char_indices() {
            if units == 0 {
                return Some(i);
            }
            units = units.checked_sub(c.len_utf16())?;
        }
        (units == 0).then_some(text.len())
    };
    (range.start <= range.end).then_some(offset(range.start)?..offset(range.end)?)
}

impl Field {
    pub(super) fn new(text: String) -> Self {
        Self {
            text,
            ..Default::default()
        }
    }
    pub(super) fn select_all(&mut self) {
        self.anchor = 0;
        self.head = self.text.len();
    }
    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    fn utf16(&self, range: Range<usize>) -> Range<usize> {
        self.text[..range.start].encode_utf16().count()
            ..self.text[..range.end].encode_utf16().count()
    }

    fn move_to(&mut self, at: usize, extend: bool) {
        self.head = at;
        if !extend {
            self.anchor = at;
        }
    }

    fn hit(&self, x: Pixels) -> Option<usize> {
        let (line, left) = self.layout.as_ref()?;
        Some(line.closest_index_for_x(x - *left))
    }

    fn replace(&mut self, range: Option<Range<usize>>, text: &str) -> Option<Range<usize>> {
        let range = match range {
            Some(range) => bytes(&self.text, range)?,
            None => self.marked.clone().unwrap_or_else(|| self.selection()),
        };
        if text.len() + self.text.len() - range.len() > uri::LIMIT
            || text.chars().any(char::is_control)
        {
            return None;
        }
        let inserted = range.start..range.start + text.len();
        self.text.replace_range(range, text);
        self.move_to(inserted.end, false);
        self.marked = None;
        self.layout = None;
        Some(inserted)
    }
}

impl AddressBar {
    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bookmark_selected = false;
        self.selected = None;
        if !self.focus.is_focused(w) || event.click_count > 1 {
            self.focus(w, cx);
        } else if let Some(at) = self.field.hit(event.position.x) {
            self.field.move_to(at, event.modifiers.shift);
            w.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
        cx.stop_propagation();
    }

    pub(super) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.focus.is_focused(w)
            && event.dragging()
            && let Some(at) = self.field.hit(event.position.x)
        {
            self.field.move_to(at, true);
            w.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
    }

    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(w) || self.field.marked.is_some() || event.prefer_character_input
        {
            return;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let command = mods.control || mods.platform;
        let range = self.field.selection();
        let text = &self.field.text;
        let left = text.floor_char_boundary(self.field.head.saturating_sub(1));
        let right = text.ceil_char_boundary(self.field.head + 1);
        if key != "enter" && key != "tab" {
            self.bookmark_selected = false;
        }
        if !matches!(key, "up" | "down" | "enter") {
            self.selected = None;
        }
        match key {
            "escape" => self.dismiss(w, cx),
            "up" | "down" if mods == Default::default() => {
                self.move_suggestion(key == "down", cx);
            }
            "enter" => {
                if !event.is_held && (self.bookmark_selected || !self.accept_suggestion(w, cx)) {
                    self.submit(self.bookmark_selected, false, w, cx);
                }
            }
            "j" if mods.control && !mods.shift && !mods.alt && !mods.platform => {
                if !event.is_held {
                    self.submit(false, true, w, cx);
                }
            }
            "tab" if !command && !mods.alt => {
                if !event.is_held {
                    self.bookmark_selected = !self.bookmark_selected;
                    self.selected = None;
                }
            }
            "a" if command => self.field.select_all(),
            "v" if command => {
                if let Some(item) = cx.read_from_clipboard() {
                    self.paste(item, w, cx);
                }
            }
            "x" | "c" if command => {
                if !range.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text[range].to_owned()));
                    if key == "x" {
                        self.replace_text_in_range(None, "", w, cx);
                    }
                }
            }
            "backspace" | "delete" => {
                if range.is_empty() {
                    self.field.anchor = if key == "backspace" { left } else { right };
                }
                self.replace_text_in_range(None, "", w, cx);
            }
            "left" | "right" | "home" | "end" => {
                let at = match key {
                    "home" => 0,
                    "end" => text.len(),
                    "left" if !mods.shift && !range.is_empty() => range.start,
                    "right" if !mods.shift && !range.is_empty() => range.end,
                    "left" => left,
                    _ => right,
                };
                self.field.move_to(at, mods.shift);
            }
            _ => return,
        }
        w.notify_text_selection_changed(&self.focus);
        cx.stop_propagation();
        cx.notify();
    }

    fn edit(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        if !self.focus.is_focused(w) {
            return None;
        }
        self.bookmark_selected = false;
        self.selected = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        let inserted = self.field.replace(range, text);
        self.error = if inserted.is_none() {
            Some(tr("请输入一行 SSH 地址", "Enter one SSH address"))
        } else if uri::has_password(&self.field.text) {
            Some(tr("请勿在地址中输入密码", "Do not include a password"))
        } else {
            None
        };
        if self.error.is_some() {
            // Do not connect to stale text after an invalid paste, or paint a password.
            // Retain a lone '@' after typing 'user:secret@' so that the rest of
            // the keystrokes cannot be mistaken for a valid host-only address.
            let missing_user = inserted.is_some() && self.field.text.ends_with('@');
            self.field.text.zeroize();
            self.field = Field::default();
            if missing_user {
                self.field.text.push('@');
                self.field.move_to(1, false);
            }
        }
        self.searching = self.error.is_none();
        w.notify_text_input_changed(&self.focus);
        w.invalidate_character_coordinates();
        cx.notify();
        if self.error.is_some() { None } else { inserted }
    }

    pub(super) fn input(&self, cx: &Context<Self>) -> Div {
        let view = cx.entity();
        let focus = self.focus.clone();
        let line = canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                w.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
                view.update(cx, |bar, cx| {
                    let field = &mut bar.field;
                    let (text, color) = if field.text.is_empty() {
                        (
                            bar.error.unwrap_or_else(super::placeholder).to_owned(),
                            if bar.error.is_some() { 0xf48771 } else { MUTED },
                        )
                    } else {
                        (field.text.clone(), FOREGROUND)
                    };
                    let mut run = w.text_style().to_run(text.len());
                    // The deferred canvas cannot depend on the title bar's text style.
                    run.color = rgb(color).into();
                    let line = w
                        .text_system()
                        .shape_line(text.into(), px(12.), &[run], None);
                    let shift =
                        (line.x_for_index(field.head) + px(2.) - bounds.size.width).max(px(0.));
                    let origin = bounds.origin - point(shift, px(0.));
                    let selection = field.selection();
                    let left = line.x_for_index(selection.start);
                    let right = line.x_for_index(selection.end);
                    let (width, color) = if selection.is_empty() {
                        (px(1.), FOREGROUND)
                    } else {
                        (right - left, 0x264f78)
                    };
                    if !bar.bookmark_selected {
                        w.paint_quad(fill(
                            Bounds::new(
                                origin + point(left, px(3.)),
                                size(width, bounds.size.height - px(6.)),
                            ),
                            rgb(color),
                        ));
                    }
                    let _ = line.paint(origin, bounds.size.height, TextAlign::Left, None, w, cx);
                    if !field.text.is_empty() {
                        field.layout = Some((line, origin.x));
                    }
                });
            },
        );
        div()
            .flex_1()
            .h_full()
            .min_w_0()
            .overflow_hidden()
            .child(line.size_full())
    }
}

impl EntityInputHandler for AddressBar {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self
            .field
            .text
            .get(bytes(&self.field.text, range.clone())?)?;
        *adjusted = Some(range);
        Some(text.to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.field.utf16(self.field.selection()),
            reversed: self.field.head < self.field.anchor,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.field
            .marked
            .clone()
            .map(|range| self.field.utf16(range))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.field.marked = None;
        cx.notify();
    }
    fn paste(&mut self, item: ClipboardItem, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.edit(None, text.trim_end_matches(['\r', '\n']), w, cx);
        }
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(range, text, w, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(inserted) = self.edit(range, text, w, cx) {
            if let Some(r) = selection.and_then(|s| bytes(text, s)) {
                self.field.anchor = inserted.start + r.start;
                self.field.head = inserted.start + r.end;
            }
            if !inserted.is_empty() {
                self.field.marked = Some(inserted);
            }
        }
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        mut bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let bytes = bytes(&self.field.text, range)?;
        if let Some((line, left)) = &self.field.layout {
            bounds.origin.x =
                (line.x_for_index(bytes.start) + *left).clamp(bounds.left(), bounds.right());
        }
        bounds.size.width = px(1.);
        Some(bounds)
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let index = self.field.hit(p.x)?;
        Some(self.field.utf16(index..index).start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn select_replace_and_compose_unicode_username() {
        let mut field = Field::new("ssh://old@host".into());
        field.select_all();
        field.replace(None, "ssh://🖥@host").unwrap();
        assert!(field.replace(Some(6..7), "x").is_none());
        field.marked = field.replace(Some(6..8), "zhang");
        field.replace(None, "张").unwrap();
        assert_eq!(field.text, "ssh://张@host");
        assert_eq!(field.utf16(field.selection()), 7..7);
        assert!(field.replace(None, "\nsecond command").is_none());
        assert!(field.replace(None, &"x".repeat(4097)).is_none());
    }
}
