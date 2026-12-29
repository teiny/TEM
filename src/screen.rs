use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use alacritty_terminal::{
    Term,
    event::{Event, EventListener},
    grid::Dimensions,
    index::{Column, Line, Point as CellPoint, Side},
    term::cell::Flags,
    vte::ansi::{Color, CursorShape, NamedColor, Processor},
};
use gpui::{
    App, Bounds, Pixels, Point, TextAlign, TextRun, Window, fill, font, point, px, rgb, size,
};

use crate::{
    appearance::{self, Palette},
    input::Composition,
    preferences::{self, appearance::Cursor, interaction::Bell},
};

pub(crate) fn cell_w() -> f32 {
    appearance::metrics().0
}
pub(crate) fn cell_h() -> f32 {
    appearance::metrics().1
}
pub(crate) const BACKGROUND: u32 = 0x1f1f1f;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct GridSize {
    pub cols: u16,
    pub rows: u16,
}

impl GridSize {
    pub fn fit(width: Pixels, height: Pixels) -> Self {
        Self {
            cols: (width / px(cell_w())).clamp(2., 1024.) as u16,
            rows: (height / px(cell_h())).clamp(1., 512.) as u16,
        }
    }
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
    fn screen_lines(&self) -> usize {
        self.rows.into()
    }
    fn columns(&self) -> usize {
        self.cols.into()
    }
}

#[derive(Clone, Default)]
pub(crate) struct Replies(Rc<RefCell<Vec<u8>>>, Rc<Cell<bool>>);

impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(text) => self.0.borrow_mut().extend_from_slice(text.as_bytes()),
            Event::Bell => self.1.set(true),
            _ => {}
        }
    }
}

pub(crate) struct Screen {
    pub term: Term<Replies>,
    parser: Processor,
    history: usize,
    pub(crate) bell_override: Option<Bell>,
    flash: Cell<Option<Instant>>,
    blinking: Rc<Cell<bool>>,
    cursor_hidden: Rc<Cell<bool>>,
    replies: Replies,
    pending: Option<(GridSize, Instant)>,
}

impl Screen {
    pub fn new(grid: GridSize) -> Self {
        let replies = Replies::default();
        let history = preferences::interaction().history;
        Self {
            history,
            bell_override: None,
            flash: Cell::default(),
            blinking: Rc::default(),
            cursor_hidden: Rc::default(),
            term: Term::new(Self::config(history), &grid, replies.clone()),
            parser: Processor::new(),
            replies,
            pending: None,
        }
    }

    fn config(scrolling_history: usize) -> alacritty_terminal::term::Config {
        alacritty_terminal::term::Config {
            scrolling_history,
            ..Default::default()
        }
    }

    pub(crate) fn update_history(&mut self) {
        let history = preferences::interaction().history;
        if self.history != history {
            self.history = history;
            self.term.set_options(Self::config(history));
        }
    }

    // ConPTY repaints entire rows asynchronously, padded to the old width.
    // Keep the parser and PTY at the same width until the drag settles.
    pub fn resize(&mut self, grid: GridSize) -> bool {
        if self.term.columns() == grid.columns() && self.term.screen_lines() == grid.screen_lines()
        {
            self.pending = None;
            return false;
        }
        if cfg!(windows) {
            let (target, since) = self.pending.get_or_insert_with(|| (grid, Instant::now()));
            if *target != grid {
                *target = grid;
                *since = Instant::now();
            }
            if since.elapsed() < Duration::from_millis(85) {
                return false;
            }
            self.pending = None;
        }
        self.apply_size(grid);
        true
    }

    fn apply_size(&mut self, grid: GridSize) {
        let old_cols = self.term.columns();
        if !cfg!(windows) || grid.columns() >= old_cols {
            self.term.resize(grid);
            return;
        }

        // ConPTY anchors a short screen at the top and repaints it after resize.
        // Account for height changes first, independently of line wrapping.
        if grid.screen_lines() != self.term.screen_lines() {
            self.term.resize(GridSize {
                cols: old_cols as u16,
                ..grid
            });
        }
        let history = self.term.history_size();
        let lines = grid.screen_lines();
        let viewport = self.term.grid();
        let limit = if history == 0 {
            lines
        } else if !viewport[Line(lines as i32 - 1)].is_clear()
            || viewport[Line(-1)][Column(old_cols - 1)]
                .flags
                .contains(Flags::WRAPLINE)
        {
            0
        } else {
            // A long *historical* line can also grow when rewrapped. Only
            // count new wraps from the visible page, never pull older text.
            let mut page = alacritty_terminal::grid::Grid::new(lines, old_cols, lines);
            page.cursor = viewport.cursor.clone();
            for row in 0..lines as i32 {
                page[Line(row)].clone_from(&viewport[Line(row)]);
            }
            page.resize(true, lines, grid.columns());
            page.history_size()
        };
        self.term.resize(grid);
        let added = self.term.history_size().saturating_sub(history).min(limit);
        if added == 0 {
            return;
        }

        // Pull wrapped lines back out of scrollback only when they fit below
        // the cursor and no visible content would be lost.
        let first_free = self.term.grid().cursor.point.line.0 as usize + 1;
        let spare = (first_free..lines)
            .rev()
            .take(added)
            .take_while(|&row| self.term.grid()[Line(row as i32)].is_clear())
            .count();
        if spare > 0 {
            let viewport = self.term.grid_mut();
            viewport.resize(false, lines - spare, grid.columns());
            viewport.resize(false, lines, grid.columns());
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.update_history();
        self.cursor_hidden.set(false);
        self.parser.advance(&mut self.term, bytes);
        std::mem::take(&mut *self.replies.0.borrow_mut())
    }

    pub fn sync_deadline(&self) -> Option<std::time::Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    pub fn finish_sync(&mut self) -> Vec<u8> {
        self.parser.stop_sync(&mut self.term);
        std::mem::take(&mut *self.replies.0.borrow_mut())
    }

    pub fn hit(&self, pos: Point<Pixels>) -> (CellPoint, Side) {
        let x = (pos.x / px(cell_w())).clamp(0., self.term.columns() as f32 - 0.01);
        let y = (pos.y / px(cell_h())).clamp(0., self.term.screen_lines() as f32 - 1.);
        let line = y as i32 - self.term.grid().display_offset() as i32;
        let side = if x.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        (CellPoint::new(Line(line), Column(x as usize)), side)
    }

    pub fn caret(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let content = self.term.renderable_content();
        let origin = cell_origin(bounds, content.cursor.point, content.display_offset);
        Bounds::new(origin, size(px(2.), px(cell_h())))
    }

    fn cursor_visible(&self, window: &mut Window, cx: &mut App) -> bool {
        if !self.blinking.replace(true) {
            let running = self.blinking.clone();
            let hidden = self.cursor_hidden.clone();
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(530))
                        .await;
                    hidden.set(!hidden.get());
                    running.set(false);
                    let _ = cx.update(|w, _| w.refresh());
                })
                .detach();
        }
        !self.cursor_hidden.get()
    }

    fn bell(&self, bounds: Bounds<Pixels>, palette: &Palette, window: &mut Window) {
        if self.replies.1.replace(false) {
            match self
                .bell_override
                .unwrap_or_else(|| preferences::interaction().bell)
            {
                Bell::Sound => window.play_system_bell(),
                Bell::Visual => self.flash.set(Some(Instant::now())),
                Bell::Off => {}
            }
        }
        if self
            .flash
            .get()
            .is_some_and(|t| t.elapsed() < Duration::from_millis(125))
        {
            window.paint_quad(fill(bounds, gpui::rgba((palette.cursor << 8) | 0x40)));
            window.request_animation_frame();
        }
    }

    pub fn paint(
        &self,
        bounds: Bounds<Pixels>,
        preedit: &Composition,
        active: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let content = self.term.renderable_content();
        let mut run = String::new();
        let mut start = bounds.origin;
        let style = preferences::appearance();
        let palette = style.scheme.palette();
        let batch_ascii = appearance::batch_ascii();
        let mut ink = palette.fg;
        let mut next = None;
        for cell in content.display_iter {
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let p = cell.point;
            let origin = cell_origin(bounds, p, content.display_offset);
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            let mut fg = color(cell.fg, &palette);
            let mut bg = color(cell.bg, &palette);
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if content.selection.is_some_and(|s| s.contains(p)) {
                bg = palette.selection;
            }
            if bg != palette.bg {
                let width = if wide { 2. * cell_w() } else { cell_w() };
                window.paint_quad(fill(
                    Bounds::new(origin, size(px(width), px(cell_h()))),
                    rgb(bg),
                ));
            }
            if cell.c == ' ' || cell.c.is_control() || cell.flags.contains(Flags::HIDDEN) {
                continue;
            }
            // Keep ASCII batches on their grid. A fallback glyph can span two cells.
            let batch = batch_ascii && cell.c.is_ascii() && cell.zerowidth().is_none();
            if next != Some(p) || fg != ink || !batch {
                paint_text(
                    std::mem::take(&mut run),
                    start,
                    ink,
                    Some(px(cell_w())),
                    window,
                    cx,
                );
                start = origin;
                ink = fg;
            }
            if batch {
                run.push(cell.c);
                next = Some(CellPoint::new(p.line, p.column + 1));
            } else {
                let mut glyph = cell.c.to_string();
                if let Some(marks) = cell.zerowidth() {
                    glyph.extend(marks);
                }
                paint_text(glyph, origin, fg, None, window, cx);
                next = None;
            }
        }
        paint_text(run, start, ink, Some(px(cell_w())), window, cx);
        self.bell(bounds, &palette, window);
        if !active || content.display_offset != 0 {
            return;
        }
        let mut cursor = self.caret(bounds);
        if !preedit.text.is_empty() {
            let text = preedit.text.replace(['\r', '\n'], " ");
            let width = px(unicode_width::UnicodeWidthStr::width(text.as_str()) as f32 * cell_w());
            window.paint_quad(fill(
                Bounds::new(cursor.origin, size(width, px(cell_h()))),
                rgb(palette.selection),
            ));
            paint_text(text, cursor.origin, palette.fg, None, window, cx);
            let bottom = cursor.origin + point(px(0.), px(cell_h() - 1.));
            window.paint_quad(fill(
                Bounds::new(bottom, size(width, px(1.))),
                rgb(palette.cursor),
            ));
            cursor.origin.x += px(preedit.cursor_cells() as f32 * cell_w());
        }
        if preedit.text.is_empty() {
            if content.cursor.shape == CursorShape::Hidden
                || (style.blink && !self.cursor_visible(window, cx))
            {
                return;
            }
            match style.cursor {
                Cursor::Block => {
                    cursor.size.width = px(cell_w());
                    window.paint_quad(fill(cursor, gpui::rgba((palette.cursor << 8) | 0x9a)));
                    return;
                }
                Cursor::Underline => {
                    cursor.origin.y += px(cell_h() - 2.);
                    cursor.size = size(px(cell_w()), px(2.));
                }
                Cursor::Bar => {}
            }
        }
        window.paint_quad(fill(cursor, rgb(palette.cursor)));
    }
}

fn cell_origin(bounds: Bounds<Pixels>, cell: CellPoint, offset: usize) -> Point<Pixels> {
    bounds.origin
        + point(
            px(cell.column.0 as f32 * cell_w()),
            px((cell.line.0 + offset as i32) as f32 * cell_h()),
        )
}

fn paint_text(
    text: String,
    origin: Point<Pixels>,
    color: u32,
    width: Option<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if text.is_empty() {
        return;
    }
    let run = TextRun {
        len: text.len(),
        font: font(appearance::face()),
        color: rgb(color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.into(), appearance::font_size(), &[run], width);
    let _ = line.paint(origin, px(cell_h()), TextAlign::Left, None, window, cx);
}

fn color(value: Color, palette: &Palette) -> u32 {
    match value {
        Color::Spec(c) => (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32,
        Color::Named(NamedColor::Background) => palette.bg,
        Color::Named(c) => palette.ansi.get(c as usize).copied().unwrap_or(palette.fg),
        Color::Indexed(i @ 0..=15) => palette.ansi[i as usize],
        Color::Indexed(i @ 16..=231) => {
            let n = (i - 16) as u32;
            let level = |v| if v == 0 { 0 } else { 55 + 40 * v };
            level(n / 36) << 16 | level(n / 6 % 6) << 8 | level(n % 6)
        }
        Color::Indexed(i) => (8 + 10 * (i - 232) as u32) * 0x010101,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::selection::{Selection, SelectionType};

    #[test]
    fn split_utf8_select_and_answer_cursor_report() {
        let mut screen = Screen::new(GridSize { cols: 40, rows: 3 });
        for byte in "A中文B".as_bytes() {
            screen.feed(&[*byte]);
        }
        assert_eq!(screen.feed(b"\x1b[6n"), b"\x1b[1;7R");
        let (a, left) = screen.hit(point(px(10.), px(1.)));
        let (b, right) = screen.hit(point(px(44.), px(1.)));
        let mut selection = Selection::new(SelectionType::Simple, a, left);
        selection.update(b, right);
        screen.term.selection = Some(selection);
        assert_eq!(screen.term.selection_to_string().as_deref(), Some("中文"));
    }

    #[test]
    fn alternate_screen_tracks_remote_size_and_restores_the_prompt() {
        use alacritty_terminal::term::TermMode;

        let mut screen = Screen::new(GridSize { cols: 80, rows: 24 });
        screen.feed(b"$ \x1b[?1049h\x1b[?1h\x1b[Heditor");
        assert!(
            screen
                .term
                .mode()
                .contains(TermMode::ALT_SCREEN | TermMode::APP_CURSOR)
        );
        assert_eq!(screen.term.grid()[Line(0)][Column(0)].c, 'e');
        screen.term.resize(GridSize { cols: 37, rows: 12 });
        assert_eq!(screen.feed(b"\x1b[18t"), b"\x1b[8;12;37t");
        screen.feed(b"\x1b[?1l\x1b[?1049l");
        assert!(
            !screen
                .term
                .mode()
                .intersects(TermMode::ALT_SCREEN | TermMode::APP_CURSOR)
        );
        assert_eq!(screen.term.grid()[Line(0)][Column(0)].c, '$');
    }

    #[test]
    fn interrupted_synchronized_output_is_flushed() {
        let mut screen = Screen::new(GridSize { cols: 40, rows: 3 });
        screen.feed(b"\x1b[?2026hhello\x1b[6n");
        assert!(screen.sync_deadline().is_some());
        assert_eq!(screen.finish_sync(), b"\x1b[1;6R");
        assert!(screen.sync_deadline().is_none());
        assert_eq!(screen.feed(b"!\x1b[6n"), b"\x1b[1;7R");
    }

    #[cfg(windows)]
    #[test]
    fn resize_does_not_restore_old_scrollback_into_the_repaint() {
        let mut screen = Screen::new(GridSize { cols: 16, rows: 5 });
        screen.feed(b"1234567890ABC\r\nA\r\nB\r\nC\r\nD\r\nE\x1b[H\x1b[JPS>");
        assert_eq!(screen.term.history_size(), 1);
        screen.apply_size(GridSize { cols: 6, rows: 5 });
        assert_eq!(screen.term.history_size(), 3);
        assert_eq!(screen.term.grid()[Line(0)][Column(0)].c, 'P');
        screen.feed(b"\x1b[H\x1b[JPS>");
        screen.apply_size(GridSize { cols: 16, rows: 5 });
        assert_eq!(screen.term.history_size(), 1);
        assert_eq!(screen.term.grid()[Line(-1)][Column(12)].c, 'C');
    }

    #[test]
    fn ansi_colors_follow_the_scheme_but_truecolor_and_xterm_cube_do_not() {
        use preferences::appearance::Scheme;
        let dark = Scheme::CodeDark.palette();
        let light = Scheme::GithubLight.palette();
        assert_ne!(
            color(Color::Indexed(1), &dark),
            color(Color::Indexed(1), &light)
        );
        assert_eq!(color(Color::Named(NamedColor::Red), &light), light.ansi[1]);
        assert_eq!(color(Color::Indexed(196), &light), 0xff0000);
        assert_eq!(
            color(
                Color::Spec(alacritty_terminal::vte::ansi::Rgb { r: 1, g: 2, b: 3 }),
                &dark
            ),
            0x010203
        );
    }

    #[test]
    fn history_changes_apply_to_running_screens_and_bells_do_not_write_to_pty() {
        let saved = preferences::current();
        let mut screen = Screen::new(GridSize { cols: 10, rows: 2 });
        assert!(screen.feed(&b"x\r\n".repeat(1100)).is_empty());
        let mut next = saved.clone();
        next.interaction.history = 1000;
        preferences::set_for_test(next);
        assert!(screen.feed(b"\x07").is_empty());
        assert!(screen.replies.1.get());
        assert_eq!(screen.term.history_size(), 1000);
        preferences::set_for_test(saved);
    }

    #[test]
    fn minimized_window_still_has_valid_dimensions() {
        assert_eq!(
            GridSize::fit(px(-3.), px(0.)),
            GridSize { cols: 2, rows: 1 }
        );
    }
}
