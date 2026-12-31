//! Resolve UI colors and terminal metrics on the GPUI foreground thread.
//! Keep ANSI colors separate so a light workspace can host a dark terminal.
use crate::preferences::{
    self,
    appearance::{Appearance, Scheme, Theme},
};
use gpui::{App, Pixels, Rgba, Window, WindowAppearance, WindowBackgroundAppearance};
use std::cell::{Cell, RefCell};

#[cfg(windows)]
mod windows;

pub(crate) const SYSTEM_FONT: &str = if cfg!(windows) {
    "Consolas"
} else if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "monospace"
};

thread_local! {
    static LIGHT: Cell<bool> = const { Cell::new(false) };
    static SCALE: Cell<f32> = const { Cell::new(1.) };
    static BATCH_ASCII: Cell<bool> = const { Cell::new(true) };
    static METRICS: Cell<(f32,f32)> = const { Cell::new((9.,21.)) };
    static FACE: RefCell<gpui::SharedString> = RefCell::new(SYSTEM_FONT.into());
    static FONT_SIZE: Cell<Pixels> = const {Cell::new(gpui::px(16.))};
    static CACHE: RefCell<Option<(gpui::WindowId,Appearance)>> = const { RefCell::new(None) };
}

pub(crate) fn px(n: f32) -> Pixels {
    gpui::px(n * SCALE.get())
}

pub(crate) fn rgb(color: u32) -> Rgba {
    gpui::rgb(if LIGHT.get() {
        light_color(color)
    } else {
        color
    })
}

fn light_color(color: u32) -> u32 {
    match color {
        0x181818 => 0xf3f3f3,
        0x1f1f1f | 0x252525 | 0x252526 => 0xffffff,
        0x222222 | 0x262626 | 0x292929 | 0x2a2d2e | 0x2b2d2e => 0xf2f5f8,
        0x313131 | 0x303030 | 0x3c3c3c => 0xe8e8e8,
        0x37373d | 0x264f78 | 0x04395e | 0x094771 => 0xcce5ff,
        0x2b2b2b => 0xd7d7d7,
        0x353535 | 0x363636 | 0x373737 | 0x383838 | 0x393939 | 0x404040 | 0x424242 | 0x444444 => {
            0xdbe3ec
        }
        0x414141 | 0x454545 | 0x474747 | 0x484848 | 0x555555 | 0x606060 => 0xb6bcc4,
        0x999999 | 0x9d9d9d | 0x969696 | 0xababab | 0xaaaaaa | 0xb5b5b5 | 0xb8b8b8 => 0x60636b,
        0xcccccc | 0xdddddd | 0xe8e8e8 | 0xf0f0f0 | 0xf1f1f1 | 0xd4d4d4 => 0x303136,
        0x9cdcfe | 0x75beff => 0x005fb8,
        0xe7b777 | 0xdcdcaa | 0xe8b66a | 0xdcb67a => 0x825500,
        0x89d185 | 0x73c991 => 0x167345,
        0xf48771 => 0xb62220,
        0x362727 => 0xffeded,
        0x37332b => 0xfff4cd,
        _ => color,
    }
}

/// Keep localized family aliases together, even when GPUI only reports one.
pub(crate) fn font_names(cx: &App) -> Vec<Vec<String>> {
    let names = cx.text_system().all_font_names();
    #[cfg(windows)]
    let mut families = windows::families();
    #[cfg(not(windows))]
    let mut families: Vec<Vec<String>> = Vec::new();
    let aliases: std::collections::HashSet<_> = families
        .iter()
        .flatten()
        .map(|s| s.to_lowercase())
        .collect();
    families.extend(
        names
            .into_iter()
            .filter(|s| !aliases.contains(&s.to_lowercase()))
            .map(|s| vec![s]),
    );
    families
}

/// Never save a silent GPUI fallback as the user's chosen family. In particular,
/// the platform may resolve a family by an alias absent from all_font_names().
pub(crate) fn font_available(cx: &App, name: &str) -> bool {
    if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
        return false;
    }
    let system = cx.text_system();
    let id = system.resolve_font(&gpui::font(name.to_owned()));
    if system
        .get_font_for_id(id)
        .is_some_and(|font| font.family.eq_ignore_ascii_case(name))
    {
        return true;
    }
    // Font ids may be shared between aliases on other platforms.
    #[cfg(not(windows))]
    if system
        .all_font_names()
        .iter()
        .any(|s| s.eq_ignore_ascii_case(name))
    {
        return true;
    }
    false
}

pub(crate) fn batch_ascii() -> bool {
    BATCH_ASCII.get()
}

pub(crate) fn monospace_width(cx: &App, name: &str, size: Pixels) -> Option<f32> {
    let system = cx.text_system();
    let id = system.resolve_font(&gpui::font(name.to_owned()));
    let advance = |ch| {
        system
            .advance(id, size, ch)
            .ok()
            .map(|s| s.width / gpui::px(1.))
    };
    let width = advance('0')?;
    (width > 0.
        && ['i', 'W', ' ']
            .into_iter()
            .all(|ch| advance(ch).is_some_and(|w| (w - width).abs() < 0.05)))
    .then_some(width)
}

pub(crate) fn metrics() -> (f32, f32) {
    METRICS.get()
}
pub(crate) fn font_size() -> Pixels {
    FONT_SIZE.get()
}
pub(crate) fn face() -> gpui::SharedString {
    FACE.with_borrow(Clone::clone)
}

// All dimensions use logical pixels. GPUI still applies the monitor DPI.
pub(crate) fn apply(window: &mut Window, cx: &App) {
    let a = preferences::appearance();
    LIGHT.set(match a.theme {
        Theme::Dark => false,
        Theme::Light => true,
        Theme::System => matches!(
            window.appearance(),
            WindowAppearance::Light | WindowAppearance::VibrantLight
        ),
    });
    let id = window.window_handle().window_id();
    let changed = CACHE.with_borrow(|v| {
        v.as_ref()
            .is_none_or(|(last, style)| *last != id || style != &a)
    });
    if !changed {
        return;
    }
    SCALE.set(a.zoom as f32 / 100.);
    window.set_rem_size(px(16.));
    window.set_background_appearance(if a.opacity < 100 {
        WindowBackgroundAppearance::Transparent
    } else {
        WindowBackgroundAppearance::Opaque
    });
    let size = px(a.size as f32);
    let family = if font_available(cx, &a.font) {
        a.font.clone()
    } else {
        SYSTEM_FONT.to_owned()
    };
    let fixed = monospace_width(cx, &family, size);
    BATCH_ASCII.set(fixed.is_some());
    let width = fixed.unwrap_or_else(|| {
        let system = cx.text_system();
        let id = system.resolve_font(&gpui::font(family.clone()));
        // Reserve a full cell for wide Latin glyphs when widths vary.
        ['0', 'M', 'W', '@']
            .into_iter()
            .filter_map(|ch| system.advance(id, size, ch).ok())
            .map(|s| s.width / gpui::px(1.))
            .fold(size / gpui::px(1.) * 0.5625, f32::max)
            .ceil()
    });
    let height = size / gpui::px(1.) * a.line_height as f32 / 100.;
    METRICS.set((width.round().max(1.), height.round().max(1.)));
    FACE.set(family.into());
    FONT_SIZE.set(size);
    CACHE.set(Some((id, a)));
    window.invalidate_character_coordinates();
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub bg: u32,
    pub fg: u32,
    pub cursor: u32,
    pub selection: u32,
    pub ansi: [u32; 16],
}

impl Scheme {
    pub(crate) fn palette(self) -> Palette {
        match self {
            Self::Auto => self.resolved(LIGHT.get()).palette(),
            Self::CodeDark => Palette {
                bg: 0x1f1f1f,
                fg: 0xd4d4d4,
                cursor: 0x75beff,
                selection: 0x264f78,
                ansi: [
                    0x101010, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5,
                    0x666666, 0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xffffff,
                ],
            },
            Self::OneDark => Palette {
                bg: 0x282c34,
                fg: 0xabb2bf,
                cursor: 0x61afef,
                selection: 0x3e4451,
                ansi: [
                    0x1e2127, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf,
                    0x5c6370, 0xff808b, 0xb2e38e, 0xffd68a, 0x80c4ff, 0xdb93f2, 0x77d7e2, 0xffffff,
                ],
            },
            Self::Dracula => Palette {
                bg: 0x282a36,
                fg: 0xf8f8f2,
                cursor: 0xff79c6,
                selection: 0x44475a,
                ansi: [
                    0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
                    0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
                ],
            },
            Self::Solarized => Palette {
                bg: 0x002b36,
                fg: 0x93a1a1,
                cursor: 0x2aa198,
                selection: 0x164753,
                ansi: [
                    0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
                    0x586e75, 0xcb4b16, 0x93a1a1, 0x839496, 0x6c71c4, 0xd33682, 0x93a1a1, 0xfdf6e3,
                ],
            },
            Self::GithubLight => Palette {
                bg: 0xffffff,
                fg: 0x24292f,
                cursor: 0x0969da,
                selection: 0xb6e3ff,
                ansi: [
                    0x24292f, 0xcf222e, 0x116329, 0x7d4e00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781,
                    0x57606a, 0xa40e26, 0x1a7f37, 0x9a6700, 0x218bff, 0xa475f9, 0x3192aa, 0x8c959f,
                ],
            },
        }
    }
}

#[test]
fn address_text_uses_the_application_foreground_in_both_themes() {
    let previous = LIGHT.replace(false);
    let dark = rgb(crate::frame::FOREGROUND);
    LIGHT.set(true);
    let light = rgb(crate::frame::FOREGROUND);
    LIGHT.set(previous);

    assert_eq!(dark, gpui::rgb(0xcccccc));
    assert_eq!(light, gpui::rgb(0x303136));
}

#[test]
fn automatic_palette_tracks_all_terminal_colors_and_respects_fixed_schemes() {
    let previous = LIGHT.replace(false);
    let dark = Scheme::Auto.palette();
    LIGHT.set(true);
    let light = Scheme::Auto.palette();
    let fixed = Scheme::CodeDark.palette();
    LIGHT.set(previous);
    assert_eq!(dark.bg, fixed.bg);
    assert_eq!(light.bg, Scheme::GithubLight.palette().bg);
    assert_ne!(dark.fg, light.fg);
    assert_ne!(dark.cursor, light.cursor);
    assert_ne!(dark.selection, light.selection);
    assert_ne!(dark.ansi, light.ansi);
}
