use std::ops::Range;

use alacritty_terminal::term::TermMode;
use gpui::{
    Bounds, ClipboardItem, Context, EntityInputHandler, KeyDownEvent, Pixels, Point,
    UTF16Selection, Window, px,
};
use unicode_width::UnicodeWidthStr;

use crate::{Tem, screen::CELL_W};

// The IME owns only the pending text. The shell owns the committed line.
#[derive(Default)]
pub(crate) struct Composition {
    pub(crate) text: String,
    pub(crate) selected: Range<usize>,
}

impl Composition {
    fn update(&mut self, text: &str, selection: Option<Range<usize>>) {
        let len = text.encode_utf16().count();
        let range = selection.unwrap_or(len..len);
        self.selected = range.start.min(len)..range.end.min(len);
        self.text = text.to_owned();
    }

    fn substring(&self, range: Range<usize>) -> Option<String> {
        let units: Vec<_> = self.text.encode_utf16().collect();
        String::from_utf16(units.get(range)?).ok()
    }

    pub(crate) fn cursor_cells(&self) -> usize {
        self.substring(0..self.selected.end)
            .as_deref()
            .unwrap_or(&self.text)
            .width()
    }
}

impl EntityInputHandler for Tem {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.composition.substring(range.clone())?;
        *adjusted = Some(range);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.composition.selected.clone(),
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let text = &self.composition.text;
        (!text.is_empty()).then(|| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composition = Composition::default();
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Native text input can still point to the previous pane until the
        // next frame installs the newly focused terminal's handler.
        if !self.focus.is_focused(window) {
            return;
        }
        self.unmark_text(window, cx);
        if !text.is_empty() && !self.layout(window).overlay {
            self.send(text.as_bytes());
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window)
            || self.dialog_open()
            || !self.interactive()
            || self.layout(window).overlay
        {
            return;
        }
        self.composition.update(text, selection);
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
        let mut caret = self.active_screen().caret(bounds);
        caret.origin.x += px(self.composition.cursor_cells() as f32 * CELL_W);
        Some(caret)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            let bracketed = self
                .active_screen()
                .term
                .mode()
                .contains(TermMode::BRACKETED_PASTE);
            let text = paste_text(&text, bracketed);
            self.replace_text_in_range(None, &text, window, cx);
        }
    }
}

fn paste_text(text: &str, bracketed: bool) -> String {
    // Never let pasted control characters close the bracket or submit a command.
    let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    if bracketed && !text.is_empty() {
        format!("\x1b[200~{text}\x1b[201~")
    } else {
        text.replace(['\n', '\t'], " ")
    }
}

#[derive(Debug, PartialEq)]
enum Key {
    Copy,
    Paste,
    Send(Vec<u8>),
}

fn key_action(
    event: &KeyDownEvent,
    composing: bool,
    selection: bool,
    app_cursor: bool,
    remote: bool,
) -> Option<Key> {
    if composing || event.prefer_character_input {
        return None;
    }
    let mods = event.keystroke.modifiers;
    let key = event.keystroke.key.as_str();
    if mods.alt || mods.platform {
        return None;
    }
    if mods.control {
        return match key.as_bytes() {
            [b'c' | b'C'] if selection || mods.shift => Some(Key::Copy),
            [b'v' | b'V'] if !remote || mods.shift => Some(Key::Paste),
            [b'['..=b'_'] if remote => Some(Key::Send(vec![key.as_bytes()[0] & 0x1f])),
            _ if remote && key == "space" => Some(Key::Send(vec![0])),
            [c] if c.is_ascii_alphabetic() => Some(Key::Send(vec![c & 0x1f])),
            _ => None,
        };
    }
    // Printable characters (including space) arrive via replace_text_in_range.
    let bytes: &[u8] = match key {
        "enter" => b"\r",
        "backspace" => b"\x7f",
        "tab" if mods.shift => b"\x1b[Z",
        "tab" => b"\t",
        "escape" => b"\x1b",
        "insert" => b"\x1b[2~",
        "delete" => b"\x1b[3~",
        "pageup" => b"\x1b[5~",
        "pagedown" => b"\x1b[6~",
        "f1" => b"\x1bOP",
        "f2" => b"\x1bOQ",
        "f3" => b"\x1bOR",
        "f4" => b"\x1bOS",
        "f5" => b"\x1b[15~",
        "f6" => b"\x1b[17~",
        "f7" => b"\x1b[18~",
        "f8" => b"\x1b[19~",
        "f9" => b"\x1b[20~",
        "f10" => b"\x1b[21~",
        "f11" => b"\x1b[23~",
        "f12" => b"\x1b[24~",
        _ => {
            let suffix = match key {
                "up" => b'A',
                "down" => b'B',
                "right" => b'C',
                "left" => b'D',
                "home" => b'H',
                "end" => b'F',
                _ => return None,
            };
            return Some(Key::Send(vec![
                0x1b,
                if app_cursor { b'O' } else { b'[' },
                suffix,
            ]));
        }
    };
    Some(Key::Send(bytes.to_vec()))
}

impl Tem {
    pub(crate) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialog_open() || !self.focus.contains_focused(window, cx) {
            return;
        }
        let stroke = &event.keystroke;
        if stroke.modifiers.control
            && stroke.modifiers.shift
            && stroke.key.eq_ignore_ascii_case("p")
            && self.remote.as_ref().is_some_and(|remote| remote.active())
        {
            if !event.is_held {
                self.open_ports(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if stroke.modifiers.control
            && stroke.modifiers.shift
            && stroke.key.eq_ignore_ascii_case("f")
            && (self.remote.is_some() || matches!(self.page, crate::Page::Terminal))
        {
            if !event.is_held {
                self.open_find(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if stroke.modifiers.control
            && stroke.modifiers.shift
            && stroke.key.eq_ignore_ascii_case("b")
        {
            if !event.is_held {
                self.open_bookmarks(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if stroke.modifiers.control
            && stroke.modifiers.shift
            && stroke.key.eq_ignore_ascii_case("h")
        {
            self.open_host_dialog(window, cx);
            cx.stop_propagation();
            return;
        }
        let files_key = stroke.modifiers.control
            && stroke.modifiers.shift
            && !stroke.modifiers.alt
            && !stroke.modifiers.platform
            && stroke.key.eq_ignore_ascii_case("e");
        if files_key {
            if !event.is_held {
                self.toggle_files(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        // A docked sidebar or Find can have its own text input. Never forward
        // their unhandled shortcuts, edits or navigation keys to the shell.
        if !self.focus.is_focused(window) {
            return;
        }
        if self.layout(window).overlay {
            if stroke.key == "escape" && !event.is_held {
                self.toggle_sidebar(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        let term = &self.active_screen().term;
        let action = key_action(
            event,
            !self.composition.text.is_empty(),
            term.selection.as_ref().is_some_and(|s| !s.is_empty()),
            term.mode().contains(TermMode::APP_CURSOR),
            self.remote.is_some(),
        );
        match action {
            Some(Key::Send(bytes)) => self.send(&bytes),
            Some(Key::Copy) => {
                if let Some(text) = term.selection_to_string().filter(|s| !s.is_empty()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.active_screen_mut().term.selection = None;
                    cx.notify();
                }
            }
            Some(Key::Paste) => {
                if let Some(item) = cx.read_from_clipboard() {
                    self.paste(item, window, cx);
                }
            }
            None => return,
        }
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Keystroke;

    fn key(name: &'static str) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke::parse(name).unwrap(),
            is_held: false,
            prefer_character_input: false,
        }
    }

    #[test]
    fn preedit_tracks_utf16_offsets_and_wide_cells() {
        let mut state = Composition::default();
        state.update("中🙂a", Some(3..3));
        assert_eq!(state.cursor_cells(), 4);
        assert_eq!(state.substring(1..3).as_deref(), Some("🙂"));
        assert_eq!(state.substring(1..2), None);
        state.update("", None);
        assert_eq!(state.selected, 0..0);
        assert_eq!(state.cursor_cells(), 0);
    }

    #[test]
    fn text_and_ime_selection_keys_are_left_to_the_platform() {
        for name in ["a", "space"] {
            assert_eq!(key_action(&key(name), false, false, false, false), None);
        }
        for name in ["enter", "escape", "backspace", "down"] {
            assert_eq!(key_action(&key(name), true, false, false, false), None);
        }
    }

    #[test]
    fn copy_does_not_interrupt_the_shell() {
        let action = |name, selection| key_action(&key(name), false, selection, false, false);
        assert_eq!(action("ctrl-c", false), Some(Key::Send(vec![3])));
        assert_eq!(action("ctrl-c", true), Some(Key::Copy));
        assert_eq!(action("ctrl-shift-c", false), Some(Key::Copy));
        assert_eq!(action("ctrl-v", false), Some(Key::Paste));
        assert_eq!(action("ctrl-shift-v", false), Some(Key::Paste));
    }

    #[test]
    fn cursor_keys_follow_terminal_mode() {
        assert_eq!(
            key_action(&key("up"), false, false, false, false),
            Some(Key::Send(b"\x1b[A".to_vec()))
        );
        assert_eq!(
            key_action(&key("up"), false, false, true, false),
            Some(Key::Send(b"\x1bOA".to_vec()))
        );
    }

    #[test]
    fn remote_keys_reach_full_screen_editors() {
        let action = |name| key_action(&key(name), false, false, true, true);
        assert_eq!(action("escape"), Some(Key::Send(vec![27])));
        assert_eq!(action("ctrl-["), Some(Key::Send(vec![27])));
        assert_eq!(action("ctrl-v"), Some(Key::Send(vec![22])));
        assert_eq!(action("ctrl-shift-v"), Some(Key::Paste));
        assert_eq!(action("f1"), Some(Key::Send(b"\x1bOP".to_vec())));
        assert_eq!(action("left"), Some(Key::Send(b"\x1bOD".to_vec())));
    }

    #[test]
    fn paste_keeps_unicode_without_submitting_commands() {
        assert_eq!(paste_text("中文\r\nx\n", false), "中文 x ");
        assert_eq!(
            paste_text("中\r\n\x1b[201~\x03", true),
            "\x1b[200~中\n[201~\x1b[201~"
        );
    }
}
