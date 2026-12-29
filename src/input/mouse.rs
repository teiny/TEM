use super::*;
use crate::appearance::{px, rgb};
use crate::{
    PADDING,
    frame::{BORDER, FOREGROUND, MUTED},
    i18n::tr,
    preferences::interaction::RightClick,
};
use gpui::{
    Div, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollEvent, div,
    point, prelude::*,
};

#[derive(Default)]
pub(crate) struct Pointer {
    pub(super) menu: Option<Point<Pixels>>,
    selecting: bool,
    reported_button: Option<MouseButton>,
    last_motion: Option<(usize, usize, u8)>,
}

fn button_code(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::Navigate(_) => 3,
    }
}

fn modified(code: u8, mods: Modifiers) -> u8 {
    code | (u8::from(mods.alt) << 3) | (u8::from(mods.control) << 4)
}

fn app_mouse(mode: TermMode, shift: bool, offset: usize) -> bool {
    !shift && offset == 0 && mode.intersects(TermMode::MOUSE_MODE)
}

// SGR (1006), extended UTF-8 (1005) and original X10 coordinate encodings.
// Incoming cell locations are zero-based, terminal reports are one-based.
fn report(mode: TermMode, x: usize, y: usize, code: u8, release: bool) -> Vec<u8> {
    if mode.contains(TermMode::SGR_MOUSE) {
        let suffix = if release { 'm' } else { 'M' };
        return format!("\x1b[<{code};{};{}{suffix}", x + 1, y + 1).into_bytes();
    }
    let code = if release { code | 3 } else { code };
    let mut bytes = vec![27, b'[', b'M', code + 32];
    for coord in [x, y] {
        if mode.contains(TermMode::UTF8_MOUSE) {
            let pos = char::from_u32((coord.min(2014) + 33) as u32).unwrap();
            bytes.extend_from_slice(pos.encode_utf8(&mut [0; 2]).as_bytes());
        } else {
            bytes.push((coord.min(222) + 33) as u8);
        }
    }
    bytes
}

impl Tem {
    fn mouse_requested(&self, mods: Modifiers) -> bool {
        let term = &self.active_screen().term;
        self.interactive() && app_mouse(*term.mode(), mods.shift, term.grid().display_offset())
    }

    fn mouse_report(&mut self, pos: Point<Pixels>, code: u8, release: bool) {
        let screen = self.active_screen();
        let mode = *screen.term.mode();
        if !mode.intersects(TermMode::MOUSE_MODE) {
            return;
        }
        let (cell, _) = screen.hit(pos - self.bounds.origin);
        let (x, y) = (cell.column.0, cell.line.0.max(0) as usize);
        // Vim can request all mouse motion. Avoid sending repeated copies
        // of the same cell while the pointer travels within one glyph.
        if code & 32 != 0 {
            if self.pointer.last_motion.replace((x, y, code)) == Some((x, y, code)) {
                return;
            }
        } else {
            self.pointer.last_motion = None;
        }
        self.send(&report(mode, x, y, code, release));
    }

    pub(crate) fn begin_selection(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.pointer = Pointer::default();
        if self.mouse_requested(event.modifiers) {
            self.pointer.reported_button = Some(event.button);
            self.mouse_report(
                event.position,
                modified(button_code(event.button), event.modifiers),
                false,
            );
            return false;
        }
        match event.button {
            MouseButton::Left => self.pointer.selecting = true,
            MouseButton::Right => match preferences::interaction().right_click {
                RightClick::Menu => {
                    self.pointer.menu = Some(event.position - self.bounds.origin);
                    cx.notify();
                }
                RightClick::Paste => self.paste_clipboard(window, cx),
                RightClick::Terminal => {}
            },
            _ => {}
        }
        self.pointer.selecting
    }

    pub(crate) fn drag_selection(&mut self, event: &MouseMoveEvent) -> bool {
        if self.dialog_open() || self.pointer.menu.is_some() {
            return false;
        }
        if self.pointer.selecting && event.dragging() {
            return true;
        }
        let mode = *self.active_screen().term.mode();
        let button = match event.pressed_button {
            Some(button)
                if self.pointer.reported_button == Some(button)
                    && mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) =>
            {
                button_code(button)
            }
            None if self.mouse_requested(event.modifiers)
                && mode.contains(TermMode::MOUSE_MOTION) =>
            {
                3
            }
            _ => return false,
        };
        self.mouse_report(
            event.position,
            modified(32 + button, event.modifiers),
            false,
        );
        false
    }

    pub(crate) fn release_pointer(
        &mut self,
        event: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pointer.reported_button == Some(event.button) {
            self.pointer.reported_button = None;
            self.mouse_report(
                event.position,
                modified(button_code(event.button), event.modifiers),
                true,
            );
        } else if event.button == MouseButton::Left
            && std::mem::take(&mut self.pointer.selecting)
            && preferences::interaction().copy_on_select
            && !self.dialog_open()
        {
            self.copy_selection(false, cx);
        }
    }

    pub(crate) fn forward_wheel(&mut self, event: &ScrollEvent, rows: i32) -> bool {
        if !self.mouse_requested(event.modifiers) {
            return false;
        }
        let code = modified(if rows > 0 { 64 } else { 65 }, event.modifiers);
        for _ in 0..rows.unsigned_abs().min(100) {
            self.mouse_report(event.position, code, false);
        }
        true
    }

    pub(crate) fn terminal_menu(&self, cx: &Context<Self>) -> Option<Div> {
        let pos = self.pointer.menu? + point(px(PADDING), px(PADDING));
        let width = self.bounds.size.width + px(2. * PADDING);
        let height = self.bounds.size.height + px(2. * PADDING);
        let menu_width = width.min(px(196.));
        let selected = self
            .active_screen()
            .term
            .selection
            .as_ref()
            .is_some_and(|s| !s.is_empty());
        let item = |label: &'static str, keys: &'static str, enabled: bool| {
            div()
                .id(label)
                .h(px(26.))
                .px_2()
                .flex()
                .items_center()
                .justify_between()
                .rounded_sm()
                .when(enabled, |d| {
                    d.cursor_pointer().hover(|s| s.bg(rgb(0x04395e)))
                })
                .when(!enabled, |d| d.text_color(rgb(MUTED)).opacity(0.55))
                .child(label)
                .when(menu_width >= px(155.), |d| {
                    d.child(div().text_size(px(11.)).child(keys))
                })
        };
        Some(
            div()
                .absolute()
                .occlude()
                .cursor_default()
                .w(menu_width)
                .left(pos.x.clamp(px(0.), width - menu_width))
                .top(pos.y.clamp(px(0.), (height - px(62.)).max(px(0.))))
                .p_1()
                .text_size(px(13.))
                .rounded_md()
                .shadow_lg()
                .bg(rgb(0x252526))
                .border_1()
                .border_color(rgb(BORDER))
                .text_color(rgb(FOREGROUND))
                .on_mouse_down_out(cx.listener(|tem, _, _, cx| {
                    tem.pointer.menu = None;
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(
                    item(tr("复制", "Copy"), "Ctrl+Shift+C", selected).when(selected, |d| {
                        d.on_click(cx.listener(|tem, _, _, cx| {
                            tem.pointer.menu = None;
                            tem.copy_selection(true, cx);
                            cx.notify();
                        }))
                    }),
                )
                .child(
                    item(tr("粘贴", "Paste"), "Ctrl+Shift+V", self.interactive()).when(
                        self.interactive(),
                        |d| {
                            d.on_click(cx.listener(|tem, _, w, cx| {
                                tem.pointer.menu = None;
                                tem.paste_clipboard(w, cx);
                                cx.notify();
                            }))
                        },
                    ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_requested_mouse_modes_capture_clicks_and_shift_bypasses_them() {
        use crate::screen::{GridSize, Screen};
        let mut screen = Screen::new(GridSize { cols: 80, rows: 24 });
        screen.feed(b"\x1b[?1006h");
        assert!(!app_mouse(*screen.term.mode(), false, 0));
        for mode in [1000, 1002, 1003] {
            screen.feed(format!("\x1b[?{mode}h").as_bytes());
            let flags = *screen.term.mode();
            assert!(app_mouse(flags, false, 0));
            assert!(!app_mouse(flags, true, 0));
            assert!(!app_mouse(flags, false, 1));
            screen.feed(format!("\x1b[?{mode}l").as_bytes());
            assert!(!app_mouse(*screen.term.mode(), false, 0));
        }
    }

    #[test]
    fn sgr_mouse_reports_click_release_drag_and_scroll() {
        let mode = TermMode::SGR_MOUSE;
        assert_eq!(report(mode, 0, 0, 0, false), b"\x1b[<0;1;1M");
        assert_eq!(report(mode, 251, 23, 2, true), b"\x1b[<2;252;24m");
        assert_eq!(report(mode, 1, 1, 32, false), b"\x1b[<32;2;2M");
        assert_eq!(report(mode, 9, 7, 65, false), b"\x1b[<65;10;8M");
    }

    #[test]
    fn legacy_mouse_reports_keep_modifiers_and_never_wrap() {
        let mods = Modifiers {
            control: true,
            ..Default::default()
        };
        assert_eq!(
            report(TermMode::empty(), 0, 999, modified(2, mods), true),
            &[27, 91, 77, 51, 33, 255]
        );
        assert_eq!(
            report(TermMode::UTF8_MOUSE, 127, 0, 0, false),
            "\x1b[M \u{a0}!".as_bytes()
        );
    }
}
