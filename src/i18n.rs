//! All GPUI views for an app run on the same foreground thread.
use crate::preferences::{self, Language};
use std::cell::Cell;

thread_local! {
    static ENGLISH: Cell<bool> = const { Cell::new(false) };
    static UNSAVED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn tr<T>(chinese: T, english: T) -> T {
    if ENGLISH.get() { english } else { chinese }
}

pub(crate) fn init() {
    preferences::init();
}

pub(crate) fn restored(english: bool) {
    ENGLISH.set(english);
    UNSAVED.set(false);
}

pub(crate) fn toggle() {
    let mut settings = preferences::current();
    settings.language = tr(Language::English, Language::Chinese);
    if preferences::set(settings.clone()).is_err() {
        preferences::activate(settings);
        UNSAVED.set(true);
    }
}

pub(crate) fn hint() -> &'static str {
    if UNSAVED.get() {
        tr(
            "偏好未保存，仅本次有效",
            "Preference not saved. This session only.",
        )
    } else {
        tr("Switch to English", "切换为简体中文")
    }
}

#[cfg(all(test, windows))]
pub(crate) fn set_for_test(english: bool) {
    let mut settings = preferences::current();
    settings.language = if english {
        Language::English
    } else {
        Language::Chinese
    };
    preferences::set_for_test(settings);
}
