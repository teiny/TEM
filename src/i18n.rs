//! All GPUI views for an app run on the same foreground thread.
use crate::preferences;
use std::cell::Cell;

thread_local! {
    static ENGLISH: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn tr<T>(chinese: T, english: T) -> T {
    if ENGLISH.get() { english } else { chinese }
}

pub(crate) fn init() {
    preferences::init();
}

pub(crate) fn restored(english: bool) {
    ENGLISH.set(english);
}

#[cfg(all(test, windows))]
pub(crate) fn set_for_test(english: bool) {
    use crate::preferences::Language;

    let mut settings = preferences::current();
    settings.language = if english {
        Language::English
    } else {
        Language::Chinese
    };
    preferences::set_for_test(settings);
}
