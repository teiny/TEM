use std::{
    cell::RefCell,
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

use crate::input::Composition;

pub(crate) const CELL_W: f32 = 9.;
pub(crate) const CELL_H: f32 = 21.;
pub(crate) const BACKGROUND: u32 = 0x181818;
const FOREGROUND: u32 = 0xd4d4d4;
const ACCENT: u32 = 0x75beff;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct GridSize {
    pub cols: u16,
    pub rows: u16,
}

impl GridSize {
    pub fn fit(width: Pixels, height: Pixels) -> Self {
        Self {
            cols: (width / px(CELL_W)).clamp(2., 1024.) as u16,
            rows: (height / px(CELL_H)).clamp(1., 512.) as u16,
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
pub(crate) struct Replies(Rc<RefCell<Vec<u8>>>);

impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(text) = event {
            self.0.borrow_mut().extend_from_slice(text.as_bytes());
        }
    }
}

pub(crate) struct Screen {
    pub term: Term<Replies>,
    parser: Processor,
    replies: Replies,
    pending: Option<(GridSize, Instant)>,
}

impl Screen {
    pub fn new(grid: GridSize) -> Self {
        let replies = Replies::default();
        Self {
            term: Term::new(Default::default(), &grid, replies.clone()),
            parser: Processor::new(),
            replies,
            pending: None,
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
        let x = (pos.x / px(CELL_W)).clamp(0., self.term.columns() as f32 - 0.01);
        let y = (pos.y / px(CELL_H)).clamp(0., self.term.screen_lines() as f32 - 1.);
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
        Bounds::new(origin, size(px(2.), px(CELL_H)))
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
        let mut ink = FOREGROUND;
        let mut next = None;
        for cell in content.display_iter {
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let p = cell.point;
            let origin = cell_origin(bounds, p, content.display_offset);
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            let mut fg = color(cell.fg);
            let mut bg = color(cell.bg);
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if content.selection.is_some_and(|s| s.contains(p)) {
                bg = 0x264f78;
            }
            if bg != BACKGROUND {
                let width = if wide { 2. * CELL_W } else { CELL_W };
                window.paint_quad(fill(
                    Bounds::new(origin, size(px(width), px(CELL_H))),
                    rgb(bg),
                ));
            }
            if cell.c == ' ' || cell.c.is_control() || cell.flags.contains(Flags::HIDDEN) {
                continue;
            }
            // Keep ASCII batches on their grid. A fallback glyph can span two cells.
            if next != Some(p) || fg != ink || !cell.c.is_ascii() || cell.zerowidth().is_some() {
                paint_text(
                    std::mem::take(&mut run),
                    start,
                    ink,
                    Some(px(CELL_W)),
                    window,
                    cx,
                );
                start = origin;
                ink = fg;
            }
            if cell.c.is_ascii() && cell.zerowidth().is_none() {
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
        paint_text(run, start, ink, Some(px(CELL_W)), window, cx);
        if !active || content.display_offset != 0 {
            return;
        }
        let mut cursor = self.caret(bounds);
        if !preedit.text.is_empty() {
            let text = preedit.text.replace(['\r', '\n'], " ");
            let width = px(unicode_width::UnicodeWidthStr::width(text.as_str()) as f32 * CELL_W);
            window.paint_quad(fill(
                Bounds::new(cursor.origin, size(width, px(CELL_H))),
                rgb(0x23374b),
            ));
            paint_text(text, cursor.origin, 0xffffff, None, window, cx);
            let bottom = cursor.origin + point(px(0.), px(CELL_H - 1.));
            window.paint_quad(fill(Bounds::new(bottom, size(width, px(1.))), rgb(ACCENT)));
            cursor.origin.x += px(preedit.cursor_cells() as f32 * CELL_W);
        }
        if content.cursor.shape != CursorShape::Hidden || !preedit.text.is_empty() {
            window.paint_quad(fill(cursor, rgb(ACCENT)));
        }
    }
}

fn cell_origin(bounds: Bounds<Pixels>, cell: CellPoint, offset: usize) -> Point<Pixels> {
    bounds.origin
        + point(
            px(cell.column.0 as f32 * CELL_W),
            px((cell.line.0 + offset as i32) as f32 * CELL_H),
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
    let family = if cfg!(windows) {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "monospace"
    };
    let run = TextRun {
        len: text.len(),
        font: font(family),
        color: rgb(color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.into(), px(16.), &[run], width);
    let _ = line.paint(origin, px(CELL_H), TextAlign::Left, None, window, cx);
}

fn color(value: Color) -> u32 {
    const ANSI: [u32; 16] = [
        0x101010, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x666666,
        0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xffffff,
    ];
    match value {
        Color::Spec(c) => (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32,
        Color::Named(NamedColor::Background) => BACKGROUND,
        Color::Named(c) => ANSI.get(c as usize).copied().unwrap_or(FOREGROUND),
        Color::Indexed(i @ 0..=15) => ANSI[i as usize],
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
    fn minimized_window_still_has_valid_dimensions() {
        assert_eq!(
            GridSize::fit(px(-3.), px(0.)),
            GridSize { cols: 2, rows: 1 }
        );
    }
}
