use super::*;
use gpui::{
    Bounds, ElementInputHandler, EntityInputHandler, KeyDownEvent, Pixels, Point, UTF16Selection,
    canvas,
};
use std::ops::Range;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Field {
    Local,
    #[default]
    Destination,
}

// Both inputs are ASCII, so cursor positions also match platform UTF-16 offsets.
#[derive(Default)]
pub(super) struct Form {
    local: String,
    destination: String,
    active: Field,
    selection: Range<usize>,
    invalid: [bool; 2],
}

impl Form {
    pub(super) fn is_empty(&self) -> bool {
        self.local.is_empty() && self.destination.is_empty()
    }

    pub(super) fn restore(&mut self, port: u16, destination: String) {
        self.local = if port == 0 {
            String::new()
        } else {
            port.to_string()
        };
        self.destination = destination;
        self.focus(Field::Local);
    }

    fn value(&self, field: Field) -> &str {
        match field {
            Field::Local => &self.local,
            Field::Destination => &self.destination,
        }
    }

    fn focus(&mut self, field: Field) {
        self.active = field;
        self.selection = 0..self.value(field).len();
    }

    fn edit(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = range.unwrap_or_else(|| self.selection.clone());
        let (input, limit) = match self.active {
            Field::Local => (&mut self.local, 5),
            Field::Destination => (&mut self.destination, 260),
        };
        if input.get(range.clone()).is_none()
            || text.len() + input.len() - range.len() > limit
            || !text.bytes().all(|b| {
                b.is_ascii_digit()
                    || self.active == Field::Destination
                        && (b.is_ascii_alphabetic() || b".-:[]".contains(&b))
            })
        {
            // Do not silently forward using a previous valid value after a rejected paste.
            self.invalid[self.active as usize] = true;
            return;
        }
        let end = range.start + text.len();
        input.replace_range(range, text);
        self.selection = end..end;
        self.invalid[self.active as usize] = false;
    }

    fn invalid_field(&self) -> Option<Field> {
        [Field::Local, Field::Destination]
            .into_iter()
            .find(|f| self.invalid[*f as usize])
    }

    pub(super) fn validate(&mut self) -> Option<(u16, Endpoint)> {
        if let Some(field) = self.invalid_field() {
            self.focus(field);
            return None;
        }
        let port = if self.local.is_empty() {
            0
        } else if let Ok(port @ 1..) = self.local.parse::<u16>() {
            port
        } else {
            self.invalid[Field::Local as usize] = true;
            self.focus(Field::Local);
            return None;
        };
        let Ok(destination) = Endpoint::parse_destination(&self.destination) else {
            self.invalid[Field::Destination as usize] = true;
            self.focus(Field::Destination);
            return None;
        };
        Some((port, destination))
    }

    pub(super) fn warning(&self) -> Option<&'static str> {
        Some(match self.invalid_field()? {
            Field::Local => tr(
                "请输入 1–65535 的本地端口，或留空自动分配。",
                "Enter a local port from 1 to 65535, or leave it blank.",
            ),
            Field::Destination => tr(
                "请输入目标主机和端口，例如 localhost:8080 或 [::1]:8080。",
                "Enter the host and port, e.g. localhost:8080 or [::1]:8080.",
            ),
        })
    }
}

impl Ports {
    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let shortcut = mods.control || mods.platform;
        let form = &mut self.form;
        let len = form.value(form.active).len();
        let mut range = form.selection.clone();
        match key {
            "escape" => self.close(window, cx),
            "enter" if !event.is_held => self.start(cx),
            "tab" => form.focus(if form.active == Field::Local {
                Field::Destination
            } else {
                Field::Local
            }),
            "a" if shortcut => form.selection = 0..len,
            "v" if shortcut => {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    form.edit(None, text.trim());
                    self.error = None;
                }
            }
            "backspace" | "delete" => {
                if range.is_empty() {
                    if key == "backspace" {
                        range.start = range.start.saturating_sub(1)
                    } else {
                        range.end = (range.end + 1).min(len)
                    }
                }
                form.edit(Some(range), "");
                self.error = None;
            }
            "left" | "right" | "home" | "end" => {
                let position = match key {
                    "home" => 0,
                    "end" => len,
                    "left" => range.start.saturating_sub(usize::from(range.is_empty())),
                    _ => (range.end + usize::from(range.is_empty())).min(len),
                };
                form.selection = position..position;
            }
            _ => return,
        }
        if key != "escape" {
            window.notify_text_input_changed(&self.focus);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn field(
        &self,
        field: Field,
        label: &'static str,
        hint: &'static str,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let active = self.form.active == field;
        let value = self.form.value(field);
        let selected = if active {
            self.form.selection.clone()
        } else {
            value.len()..value.len()
        };
        let focus = self.focus.clone();
        let view = cx.entity();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .when(!narrow && field == Field::Local, |d| {
                d.w(px(132.)).flex_none()
            })
            .when(!narrow && field == Field::Destination, |d| d.flex_1())
            .child(div().text_color(rgb(MUTED)).child(label))
            .child(
                div()
                    .id(label)
                    .relative()
                    .h(px(30.))
                    .w_full()
                    .px_2()
                    .bg(rgb(CHROME))
                    .cursor_text()
                    .border_1()
                    .border_color(rgb(if self.form.invalid[field as usize] {
                        0xf48771
                    } else if active {
                        ACCENT
                    } else {
                        0x454545
                    }))
                    .flex()
                    .items_center()
                    .font_family("Consolas")
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.form.focus(field);
                        w.notify_text_input_changed(&this.focus);
                        cx.notify();
                    }))
                    .when(active, |d| {
                        d.child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, _, w, cx| {
                                    w.handle_input(
                                        &focus,
                                        ElementInputHandler::new(bounds, view),
                                        cx,
                                    );
                                },
                            )
                            .absolute()
                            .inset_0(),
                        )
                    })
                    .child(
                        div()
                            .text_ellipsis_start()
                            .child(value[..selected.start].to_owned()),
                    )
                    .when(active && selected.is_empty(), |d| {
                        d.child(div().flex_none().w(px(1.)).h(px(16.)).bg(rgb(0xffffff)))
                    })
                    .when(!selected.is_empty(), |d| {
                        d.child(
                            div()
                                .truncate()
                                .bg(rgb(0x264f78))
                                .child(value[selected.clone()].to_owned()),
                        )
                    })
                    .when(value.is_empty(), |d| {
                        d.child(div().text_color(rgb(MUTED)).child(hint))
                    })
                    .child(value[selected.end..].to_owned()),
            )
    }
}

impl EntityInputHandler for Ports {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.form.value(self.form.active).get(r.clone())?;
        *actual = Some(r);
        Some(text.to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.form.selection.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form.edit(range, text);
        self.error = None;
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejected_pastes_cannot_reactivate_a_stale_destination() {
        let mut form = Form::default();
        form.edit(None, "old.test:443");
        form.focus(Field::Destination);
        form.edit(None, "new.test:443\nother.test:80");
        form.focus(Field::Local);
        form.edit(None, "invalid");
        form.edit(None, "8000");
        assert!(form.validate().is_none());
        form.edit(None, "new.test:443");
        let (local, destination) = form.validate().unwrap();
        assert_eq!(local, 8000);
        assert_eq!(destination.to_string(), "new.test:443");
    }

    #[test]
    fn automatic_and_explicit_local_ports_require_an_explicit_destination_port() {
        let mut form = Form::default();
        form.edit(None, "[::1]");
        assert!(form.validate().is_none());
        form.edit(None, "[::1]:8080");
        let (port, destination) = form.validate().unwrap();
        assert_eq!(port, 0);
        assert_eq!(destination.to_string(), "[::1]:8080");
        form.focus(Field::Local);
        for value in ["0", "65536", "-1", "655350"] {
            form.edit(None, value);
            assert!(form.validate().is_none());
        }
        form.edit(None, "65535");
        assert_eq!(form.validate().unwrap().0, 65535);
        form.edit(None, "\n");
        form.focus(Field::Destination);
        assert!(form.validate().is_none());
    }
}
