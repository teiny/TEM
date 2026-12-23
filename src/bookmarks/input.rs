use super::*;
use gpui::{
    Bounds, ElementInputHandler, EntityInputHandler, Pixels, Point, UTF16Selection, canvas,
};
use std::ops::Range;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Field {
    #[default]
    Query,
    Name,
    Address,
    User,
    Group,
    Directory,
    JumpHost,
    JumpUser,
    Master,
    Confirm,
}

impl Field {
    fn hidden(self) -> bool {
        matches!(self, Self::Master | Self::Confirm)
    }
}

// Byte offsets internally, UTF-16 only at the platform input boundary.
#[derive(Default)]
pub(super) struct Cursor {
    field: Field,
    selection: Range<usize>,
    pub(super) marked: Option<Range<usize>>,
}

impl Cursor {
    pub(super) fn field(&self) -> Field {
        self.field
    }
}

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
    Some(offset(range.start)?..offset(range.end)?)
}

impl BookmarkDialog {
    fn value(&self, field: Field) -> &str {
        match field {
            Field::Query => &self.query,
            Field::Name => &self.draft.name,
            Field::Address => &self.draft.address,
            Field::User => &self.draft.username,
            Field::Group => &self.draft.group,
            Field::Directory => &self.draft.directory,
            Field::JumpHost => self.draft.jump.as_ref().map_or("", |j| &j.address),
            Field::JumpUser => self.draft.jump.as_ref().map_or("", |j| &j.username),
            Field::Master => &self.protected.password,
            Field::Confirm => &self.protected.confirm,
        }
    }

    pub(super) fn focus_field(&mut self, field: Field) {
        let end = self.value(field).len();
        self.cursor = Cursor {
            field,
            selection: end..end,
            marked: None,
        };
    }

    pub(super) fn cycle(&mut self, reverse: bool) {
        let fields = [
            Field::Name,
            Field::Address,
            Field::User,
            Field::Group,
            Field::Directory,
            Field::JumpHost,
            Field::JumpUser,
        ];
        let n = if self.draft.jump.is_some() {
            fields.len()
        } else {
            fields.len() - 2
        };
        let i = fields
            .iter()
            .position(|f| *f == self.cursor.field)
            .unwrap_or(0);
        self.focus_field(fields[(i + if reverse { n - 1 } else { 1 }) % n]);
    }

    fn replace(&mut self, utf16: Option<Range<usize>>, text: &str) -> Option<Range<usize>> {
        if matches!(self.mode, Mode::Remove(_) | Mode::Import)
            || (self.book.is_none() && !matches!(self.mode, Mode::Vault(_)))
            || !self.accepts_password()
            || self.protected.busy
        {
            return None;
        }
        let value = match self.cursor.field {
            Field::Query => &mut self.query,
            Field::Name => &mut self.draft.name,
            Field::Address => &mut self.draft.address,
            Field::User => &mut self.draft.username,
            Field::Group => &mut self.draft.group,
            Field::Directory => &mut self.draft.directory,
            Field::JumpHost => &mut self.draft.jump.as_mut()?.address,
            Field::JumpUser => &mut self.draft.jump.as_mut()?.username,
            Field::Master => &mut *self.protected.password,
            Field::Confirm => &mut *self.protected.confirm,
        };
        let range = match utf16 {
            Some(range) => bytes(value, range)?,
            None => self
                .cursor
                .marked
                .clone()
                .unwrap_or_else(|| self.cursor.selection.clone()),
        };
        value.get(range.clone())?;
        if text.chars().any(char::is_control) || value.len() - range.len() + text.len() > 1024 {
            self.error = Some(tr(
                "请使用较短的单行文本。",
                "Enter a shorter, single line of text.",
            ));
            return None;
        }
        let inserted = range.start..range.start + text.len();
        if self.cursor.field.hidden() {
            use zeroize::Zeroize;
            let mut fresh = String::with_capacity(value.len() - range.len() + text.len());
            fresh.push_str(&value[..range.start]);
            fresh.push_str(text);
            fresh.push_str(&value[range.end..]);
            value.zeroize();
            *value = fresh;
        } else {
            value.replace_range(range, text);
        }
        self.cursor.selection = inserted.end..inserted.end;
        self.cursor.marked = None;
        self.error = None;
        if self.cursor.field == Field::Query {
            self.filter();
        }
        Some(inserted)
    }

    pub(super) fn input_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let shortcut = modifiers.control || modifiers.platform;
        let value = self.value(self.cursor.field);
        let range = self.cursor.selection.clone();
        let prev = value[..range.start]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = range.end + value[range.end..].chars().next().map_or(0, char::len_utf8);
        match key {
            "a" if shortcut => self.cursor.selection = 0..value.len(),
            "v" if shortcut => {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.replace(
                        None,
                        if self.cursor.field.hidden() {
                            &text
                        } else {
                            text.trim()
                        },
                    );
                }
            }
            "backspace" | "delete" => {
                if range.is_empty() {
                    self.cursor.selection = if key == "delete" {
                        range.end..next
                    } else {
                        prev..range.start
                    };
                }
                self.replace(None, "");
            }
            "left" | "right" | "home" | "end" => {
                let pos = match key {
                    "home" => 0,
                    "end" => value.len(),
                    "left" if range.is_empty() => prev,
                    "left" => range.start,
                    _ if range.is_empty() => next,
                    _ => range.end,
                };
                self.cursor.selection = pos..pos;
            }
            _ => return false,
        }
        true
    }

    pub(super) fn field(
        &self,
        field: Field,
        hint: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let active = self.cursor.field == field;
        let value = self.value(field);
        let focus = self.focus.clone();
        let view = cx.entity();
        let range = self.cursor.selection.clone();
        let display = |part: &str| {
            if field.hidden() {
                "•".repeat(part.chars().count())
            } else {
                part.to_owned()
            }
        };
        div()
            .id(hint)
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(29.))
            .px_2()
            .overflow_hidden()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .cursor_text()
            .bg(rgb(CHROME))
            .border_1()
            .border_color(rgb(if active { ACCENT } else { 0x454545 }))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.focus_field(field);
                window.notify_text_input_changed(&this.focus);
                cx.notify();
            }))
            .when(active, |d| {
                d.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_start()
                        .child(display(&value[..range.start])),
                )
                .when(range.is_empty(), |d| {
                    d.child(div().flex_none().w(px(1.)).h(px(16.)).bg(rgb(0xffffff)))
                })
                .when(!range.is_empty(), |d| {
                    d.child(
                        div()
                            .bg(rgb(0x264f78))
                            .child(display(&value[range.clone()])),
                    )
                })
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(display(&value[range.end..])),
                )
            })
            .when(!active && !value.is_empty(), |d| {
                d.child(div().truncate().child(display(value)))
            })
            .when(value.is_empty(), |d| {
                d.child(div().truncate().text_color(rgb(MUTED)).child(hint))
            })
    }

    fn utf16(&self, range: &Range<usize>) -> Range<usize> {
        let text = self.value(self.cursor.field);
        text[..range.start].encode_utf16().count()..text[..range.end].encode_utf16().count()
    }
}

impl EntityInputHandler for BookmarkDialog {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.value(self.cursor.field);
        let slice = text.get(bytes(text, range.clone())?)?;
        *actual = Some(range);
        if self.cursor.field.hidden() {
            Some("•".repeat(slice.encode_utf16().count()))
        } else {
            Some(slice.to_string())
        }
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.utf16(&self.cursor.selection),
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.cursor.marked.as_ref().map(|r| self.utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.cursor.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(range, text);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(inserted) = self.replace(range, text)
            && !inserted.is_empty()
        {
            if let Some(selected) = selection
                .and_then(|r| bytes(text, r))
                .filter(|r| r.start <= r.end)
            {
                self.cursor.selection =
                    inserted.start + selected.start..inserted.start + selected.end;
            }
            self.cursor.marked = Some(inserted);
        }
        window.notify_text_input_changed(&self.focus);
        window.invalidate_character_coordinates();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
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
