//! All GPUI views for an app run on the same foreground thread.
use std::{cell::Cell, fs, io, path::Path};

thread_local! {
    static ENGLISH: Cell<bool> = const { Cell::new(false) };
    static UNSAVED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn tr<T>(chinese: T, english: T) -> T {
    if ENGLISH.get() { english } else { chinese }
}

pub(crate) fn init() {
    if let Some(dir) = dirs::data_local_dir() {
        ENGLISH.set(read(&dir.join("TEM")));
    }
}

fn read(dir: &Path) -> bool {
    fs::read_to_string(dir.join("language")).is_ok_and(|s| s.trim() == "en")
}

pub(crate) fn restored(english: bool) {
    ENGLISH.set(english);
    UNSAVED.set(false);
}

fn save(dir: &Path, english: bool) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let _profile = crate::profile::shared(dir).map_err(io::Error::other)?;
    let file = tempfile::NamedTempFile::new_in(dir)?;
    fs::write(file.path(), if english { "en" } else { "zh-CN" })?;
    file.persist(dir.join("language"))?;
    Ok(())
}

pub(crate) fn toggle() {
    let english = !ENGLISH.get();
    ENGLISH.set(english);
    let stored = dirs::data_local_dir().is_some_and(|dir| save(&dir.join("TEM"), english).is_ok());
    UNSAVED.set(!stored);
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

#[cfg(test)]
pub(crate) fn set_for_test(english: bool) {
    ENGLISH.set(english);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_round_trip_does_not_touch_bookmarks() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        fs::write(dir.join("bookmarks.json"), "[]").unwrap();
        assert!(!read(dir));
        for english in [true, false] {
            save(dir, english).unwrap();
            set_for_test(read(dir));
            assert_eq!(
                tr("登录", "Log In"),
                if english { "Log In" } else { "登录" }
            );
        }
        assert_eq!(
            fs::read_to_string(dir.join("bookmarks.json")).unwrap(),
            "[]"
        );
    }
}
