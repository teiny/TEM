//! A find bar belongs to one terminal view, including its scrollback.
use std::ops::Range;

use crate::appearance::{px, rgb};
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Direction, Point as Cell, Side},
    selection::{Selection, SelectionType},
    term::search::{RegexIter, RegexSearch},
};
use gpui::{
    Bounds, Context, ElementInputHandler, EntityInputHandler, FocusHandle, KeyDownEvent,
    MouseButton, Pixels, Point, UTF16Selection, WeakEntity, Window, canvas, div, prelude::*,
};
use unicode_width::UnicodeWidthStr;

use crate::{
    Tem,
    frame::{ACCENT, CHROME, FOREGROUND, MUTED},
    i18n::tr,
    screen::Screen,
};

pub(crate) struct Find {
    parent: WeakEntity<Tem>,
    pub(crate) focus: FocusHandle,
    pub(crate) query: String,
    pub(crate) count: usize,
    current: usize,
    selection: Range<usize>,
    marked: Option<Range<usize>>,
}

impl Tem {
    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_open() || !self.composition.text.is_empty() {
            return;
        }
        if self.layout(window).overlay {
            self.toggle_sidebar(window, cx);
        }
        let parent = cx.weak_entity();
        let find = self.find.get_or_insert_with(|| {
            cx.new(|cx| Find {
                parent,
                focus: cx.focus_handle(),
                query: String::new(),
                count: 0,
                current: 0,
                selection: 0..0,
                marked: None,
            })
        });
        find.update(cx, |bar, cx| {
            bar.selection = 0..bar.query.len();
            window.focus(&bar.focus, cx);
            cx.notify();
        });
        cx.notify();
    }

    pub(crate) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.active_screen_mut().term.selection = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }
}

// Alacritty understands wide cells and soft wraps. Escape the query first:
// paths, shell expressions and other punctuation are always literal.
fn search(screen: &mut Screen, query: &str, wanted: usize) -> (usize, usize) {
    let term = &mut screen.term;
    term.selection = None;
    if query.is_empty() {
        return (0, 0);
    }
    let mut pattern = String::from("(?i)");
    for ch in query.chars() {
        if r"\.^$|?*+()[]{}".contains(ch) {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    let Ok(mut regex) = RegexSearch::new(&pattern) else {
        return (0, 0);
    };
    let start = Cell::new(term.topmost_line(), Column(0));
    let end = Cell::new(term.bottommost_line(), term.last_column());
    // Re-scan on navigation instead of retaining stale positions across resize
    // or incoming output. Zero requests the latest match.
    let mut count = 0;
    let mut selected = None;
    for found in RegexIter::new(start, end, Direction::Right, term, &mut regex) {
        count += 1;
        if wanted == 0 || count == 1 || count == wanted {
            selected = Some((count, found));
        }
    }
    let Some((current, found)) = selected else {
        return (0, 0);
    };
    let mut selection = Selection::new(SelectionType::Simple, *found.start(), Side::Left);
    selection.update(*found.end(), Side::Right);
    term.scroll_to_point(*found.start());
    term.scroll_to_point(*found.end());
    term.selection = Some(selection);
    (current, count)
}

impl Find {
    fn select(&mut self, wanted: usize, cx: &mut Context<Self>) {
        let _ = self.parent.update(cx, |tem, cx| {
            (self.current, self.count) = search(tem.active_screen_mut(), &self.query, wanted);
            cx.notify();
        });
        cx.notify();
    }

    fn navigate(&mut self, previous: bool, cx: &mut Context<Self>) {
        self.select(
            if previous {
                self.current.saturating_sub(1)
            } else {
                self.current + 1
            },
            cx,
        );
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.parent.update(cx, |tem, cx| tem.close_find(window, cx));
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() || event.prefer_character_input {
            return;
        }
        let mods = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let range = self.selection.clone();
        let left = self
            .query
            .floor_char_boundary(range.start.saturating_sub(1));
        let right = self.query.ceil_char_boundary(range.end + 1);
        match key {
            "escape" => self.close(window, cx),
            "enter" => self.navigate(mods.shift, cx),
            "a" if mods.control || mods.platform => self.selection = 0..self.query.len(),
            "v" if mods.control || mods.platform => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace_text_in_range(
                        None,
                        text.trim_end_matches(['\r', '\n']),
                        window,
                        cx,
                    );
                }
            }
            "backspace" | "delete" => {
                if range.is_empty() {
                    self.selection = if key == "delete" {
                        range.end..right
                    } else {
                        left..range.start
                    };
                }
                self.replace_text_in_range(None, "", window, cx);
            }
            "home" | "end" | "left" | "right" => {
                let at = match key {
                    "home" => 0,
                    "end" => self.query.len(),
                    "left" if range.is_empty() => left,
                    "left" => range.start,
                    _ if range.is_empty() => right,
                    _ => range.end,
                };
                self.selection = at..at;
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn edit(&mut self, range: Option<Range<usize>>, text: &str) -> Option<Range<usize>> {
        let range = match range {
            Some(range) => bytes(&self.query, range)?,
            None => self
                .marked
                .clone()
                .unwrap_or_else(|| self.selection.clone()),
        };
        self.query.get(range.clone())?;
        if text.chars().any(char::is_control) {
            return None;
        }
        let inserted = range.start..range.start + text.len();
        self.query.replace_range(range, text);
        self.selection = inserted.end..inserted.end;
        self.marked = None;
        Some(inserted)
    }

    fn utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.query[..range.start].encode_utf16().count()
            ..self.query[..range.end].encode_utf16().count()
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
    (range.start <= range.end).then_some(offset(range.start)?..offset(range.end)?)
}

impl EntityInputHandler for Find {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let part = self.query.get(bytes(&self.query, range.clone())?)?;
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
            range: self.utf16(&self.selection),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.utf16(r))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked.take().is_some() {
            self.select(0, cx);
        }
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.edit(range, text).is_some() {
            window.notify_text_input_changed(&self.focus);
            self.select(0, cx);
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
        if let Some(inserted) = self.edit(range, text) {
            if let Some(r) = selection.and_then(|r| bytes(text, r)) {
                self.selection = inserted.start + r.start..inserted.start + r.end;
            }
            if !inserted.is_empty() {
                self.marked = Some(inserted);
            }
            window.notify_text_input_changed(&self.focus);
            window.invalidate_character_coordinates();
            cx.notify();
        }
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        mut bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        bounds.origin.x +=
            px(6. + self.query[..self.selection.end].width() as f32 * 7.).min(bounds.size.width);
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

impl Render for Find {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus.clone();
        let active = focus.is_focused(window);
        let view = cx.entity();
        let range = self.selection.clone();
        let input = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
            },
        );
        let field = div()
            .relative()
            .flex_1()
            .min_w_0()
            .px_1()
            .h(px(25.))
            .flex()
            .items_center()
            .whitespace_nowrap()
            .overflow_hidden()
            .cursor_text()
            .bg(rgb(CHROME))
            .border_1()
            .border_color(rgb(if active { ACCENT } else { 0x454545 }))
            .child(input.absolute().inset_0())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_start()
                    .child(self.query[..range.start].to_owned()),
            )
            .when(range.is_empty() && active, |d| {
                d.child(div().flex_none().w(px(1.)).h(px(15.)).bg(rgb(FOREGROUND)))
            })
            .when(!range.is_empty(), |d| {
                d.child(
                    div()
                        .bg(rgb(0x264f78))
                        .child(self.query[range.clone()].to_owned()),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(self.query[range.end..].to_owned()),
            )
            .when(self.query.is_empty(), |d| {
                d.child(div().text_color(rgb(MUTED)).child(tr("查找", "Find")))
            });
        div()
            .absolute()
            .top_0()
            .right(px(6.))
            .w(px(342.))
            .max_w_full()
            .occlude()
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(Self::key_down))
            .flex()
            .items_center()
            .gap_1()
            .p_1()
            .shadow_md()
            .rounded_sm()
            .bg(rgb(0x252526))
            .border_1()
            .border_color(rgb(0x454545))
            .text_size(px(13.))
            .text_color(rgb(FOREGROUND))
            .child(field)
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(if self.count == 0 && !self.query.is_empty() {
                        0xf48771
                    } else {
                        MUTED
                    }))
                    .child(format!("{} / {}", self.current, self.count)),
            )
            .children(["↑", "↓", "×"].into_iter().map(|label| {
                div()
                    .id(label)
                    .flex_none()
                    .size(px(23.))
                    .cursor_pointer()
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(rgb(0x3c3c3c)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if label == "×" {
                            this.close(window, cx);
                        } else {
                            this.navigate(label == "↑", cx);
                        }
                    }))
                    .child(label)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GridSize;

    #[test]
    fn find_literal_wide_text_in_history_and_wrap_both_directions() {
        let mut screen = Screen::new(GridSize { cols: 18, rows: 2 });
        screen.feed("旧 [中文].*\r\n无结果\r\n新 [中文].*".as_bytes());
        assert_eq!(search(&mut screen, "[中文].*", 0), (2, 2));
        assert_eq!(screen.term.selection_to_string().unwrap(), "[中文].*");
        assert_eq!(search(&mut screen, "[中文].*", 3), (1, 2));
        assert!(screen.term.grid().display_offset() > 0);
        assert_eq!(screen.term.selection_to_string().unwrap(), "[中文].*");
        assert_eq!(search(&mut screen, "[中文].*", 0), (2, 2));
        assert_eq!(screen.term.grid().display_offset(), 0);
    }

    #[test]
    fn query_matches_soft_wraps_and_clears_only_its_own_screen() {
        let mut a = Screen::new(GridSize { cols: 5, rows: 3 });
        let mut b = Screen::new(GridSize { cols: 5, rows: 3 });
        a.feed(b"12abcDEF");
        b.feed(b"abc\r\nDEF");
        assert_eq!(search(&mut a, "abcDEF", 0), (1, 1));
        assert_eq!(search(&mut b, "abcDEF", 0), (0, 0));
        assert!(b.term.selection.is_none());
        assert_eq!(a.term.selection_to_string().unwrap(), "abcDEF");
        assert_eq!(search(&mut a, "", 0), (0, 0));
        assert!(a.term.selection.is_none());
    }
}
