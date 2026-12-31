//! Preferences are shared by all windows on the GPUI foreground thread.
use crate::bookmarks::vault_file::open_regular;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

pub(crate) mod appearance;
pub(crate) mod files;
pub(crate) mod interaction;
pub(crate) mod network;

pub(crate) const FILE: &str = "settings.json";

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Language {
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en")]
    English,
    #[default]
    #[serde(rename = "system")]
    System,
}

impl Language {
    pub(crate) fn english(self) -> bool {
        match self {
            Self::Chinese => false,
            Self::English => true,
            Self::System => sys_locale::get_locale().is_some_and(|s| {
                !s.split(['-', '_', '.'])
                    .next()
                    .unwrap_or("")
                    .eq_ignore_ascii_case("zh")
            }),
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Startup {
    Terminal,
    Bookmarks,
    #[default]
    Welcome,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Shell {
    #[default]
    Default,
    PowerShell7,
    Cmd,
    Custom,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ExitPolicy {
    #[default]
    Active,
    Always,
    Never,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum LastTab {
    #[default]
    Terminal,
    Quit,
    Welcome,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    pub(crate) language: Language,
    pub(crate) startup: Startup,
    pub(crate) shell: Shell,
    pub(crate) custom_shell: String,
    pub(crate) directory: String,
    pub(crate) exit: ExitPolicy,
    pub(crate) last_tab: LastTab,
    pub(crate) appearance: appearance::Appearance,
    pub(crate) interaction: interaction::Interaction,
    pub(crate) network: network::Network,
    pub(crate) files: files::Files,
    pub(crate) restore_session: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) session: Option<crate::workspace::session::Snapshot>,
}

impl Settings {
    // A migration can contain absolute paths from another operating system.
    pub(crate) fn validate_paths(&self) -> Result<()> {
        ensure!(
            self.session
                .as_ref()
                .is_none_or(|snapshot| self.restore_session && snapshot.valid()),
            "Invalid session layout"
        );
        self.appearance.validate()?;
        self.interaction.validate()?;
        self.network.validate()?;
        self.files.validate()?;
        for path in [&self.directory, &self.custom_shell] {
            if path.is_empty() {
                continue;
            }
            ensure!(
                path.len() <= 32768
                    && !path.chars().any(char::is_control)
                    && (path.starts_with('/')
                        || path.starts_with(r"\\")
                        || matches!(path.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())),
                "Invalid path in settings"
            );
        }
        ensure!(
            self.shell != Shell::Custom || !self.custom_shell.is_empty(),
            "Missing custom shell program"
        );
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        self.validate_paths()?;
        ensure!(
            self.directory.is_empty() || Path::new(&self.directory).is_absolute(),
            "Expected absolute working directory"
        );
        ensure!(
            self.shell != Shell::Custom || Path::new(&self.custom_shell).is_absolute(),
            "Expected absolute shell program"
        );
        Ok(())
    }
}

thread_local! {
    static CURRENT: RefCell<Settings> = RefCell::default();
    static IMPORTED_LAYOUT: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
}

pub(crate) fn current() -> Settings {
    CURRENT.with_borrow(Clone::clone)
}

pub(crate) fn interaction() -> interaction::Interaction {
    CURRENT.with_borrow(|settings| settings.interaction)
}

pub(crate) fn appearance() -> appearance::Appearance {
    CURRENT.with_borrow(|settings| settings.appearance.clone())
}

fn activate(settings: Settings) {
    crate::i18n::restored(settings.language.english());
    CURRENT.set(settings);
}

#[cfg(test)]
pub(crate) fn set_for_test(settings: Settings) {
    activate(settings);
}

#[cfg(not(all(test, windows)))]
pub(crate) fn root() -> Result<PathBuf> {
    crate::profile::root()
}

#[cfg(all(test, windows))]
thread_local! {
    static TEST_ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

#[cfg(all(test, windows))]
pub(crate) fn root() -> Result<PathBuf> {
    TEST_ROOT
        .with_borrow(Clone::clone)
        .ok_or_else(|| anyhow::anyhow!("No test profile"))
}

#[cfg(all(test, windows))]
pub(crate) fn test_root(dir: Option<PathBuf>) {
    TEST_ROOT.set(dir);
    init();
}

// A confirmed restore takes precedence over the workspace that was open
// during import. Leave the imported layout intact until the next launch.
pub(crate) fn imported(settings: Settings) {
    IMPORTED_LAYOUT.set(settings.session.is_some());
    activate(settings);
}

pub(crate) fn pending_layout() -> bool {
    IMPORTED_LAYOUT.get()
}

pub(crate) fn init() {
    IMPORTED_LAYOUT.set(false);
    let settings = root().and_then(|dir| {
        let _lock = crate::profile::shared(&dir)?;
        read(&dir)
    });
    activate(settings.unwrap_or_default());
}

// The original language-only file is a fallback for profiles predating settings.json.
// Read only regular, bounded files, even during encrypted export.
pub(crate) fn read(dir: &Path) -> Result<Settings> {
    let load = |name: &str, limit: u64| -> Result<Option<String>> {
        let path = dir.join(name);
        if matches!(fs::symlink_metadata(&path), Err(e) if e.kind() == ErrorKind::NotFound) {
            return Ok(None);
        }
        let file = open_regular(&path, false)?;
        let mut text = String::new();
        file.take(limit + 1).read_to_string(&mut text)?;
        ensure!(text.len() as u64 <= limit, "Settings file too large");
        Ok(Some(text))
    };
    if let Some(json) = load(FILE, 256 * 1024)? {
        let settings: Settings = serde_json::from_str(&json)?;
        settings.validate()?;
        return Ok(settings);
    }
    let language = match load("language", 32)?.as_deref().map(str::trim) {
        None => Language::default(),
        Some("zh-CN") => Language::Chinese,
        Some("en") => Language::English,
        _ => anyhow::bail!("Invalid language setting"),
    };
    Ok(Settings {
        language,
        ..Settings::default()
    })
}

fn save(dir: &Path, settings: &Settings) -> Result<()> {
    settings.validate()?;
    fs::create_dir_all(dir)?;
    let _lock = crate::profile::shared(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut file, settings)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist(dir.join(FILE))?;
    Ok(())
}

pub(crate) fn set(mut settings: Settings) -> Result<()> {
    if !settings.restore_session {
        settings.session = None;
    }
    save(&root()?, &settings)?;
    if !settings.restore_session {
        IMPORTED_LAYOUT.set(false);
    }
    activate(settings);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_upgrades_language_and_preserves_bookmarks() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        fs::write(dir.join("bookmarks.json"), "[]")?;
        assert_eq!(read(dir)?, Settings::default());
        fs::write(dir.join("language"), "zh-CN")?;
        assert_eq!(read(dir)?.language, Language::Chinese);
        fs::write(dir.join("language"), "en\n")?;
        assert_eq!(read(dir)?.language, Language::English);
        let configured = Settings {
            language: Language::System,
            startup: Startup::Bookmarks,
            shell: Shell::Custom,
            custom_shell: dir.join("终端 shell").display().to_string(),
            directory: dir.display().to_string(),
            exit: ExitPolicy::Always,
            last_tab: LastTab::Welcome,
            ..Settings::default()
        };
        save(dir, &configured)?;
        assert_eq!(read(dir)?, configured);
        let lock = crate::profile::exclusive(dir)?;
        assert!(save(dir, &Settings::default()).is_err());
        assert_eq!(read(dir)?, configured);
        drop(lock);
        save(dir, &Settings::default())?;
        assert_eq!(read(dir)?, Settings::default());
        assert_eq!(fs::read_to_string(dir.join("bookmarks.json"))?, "[]");
        Ok(())
    }

    #[test]
    fn fresh_profile_follows_system_and_starts_on_welcome() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let defaults = read(dir.path())?;
        assert_eq!(defaults.language, Language::System);
        assert_eq!(defaults.startup, Startup::Welcome);
        assert!(defaults.appearance.blink);
        assert_eq!(defaults.appearance.scheme, appearance::Scheme::Auto);
        fs::write(dir.path().join(FILE), "{}")?;
        assert_eq!(read(dir.path())?, defaults);
        save(dir.path(), &defaults)?;
        assert_eq!(read(dir.path())?, defaults);
        Ok(())
    }

    #[test]
    fn invalid_values_cannot_replace_saved_preferences() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        save(dir, &Settings::default())?;
        for settings in [
            Settings {
                shell: Shell::Custom,
                custom_shell: "relative".into(),
                ..Settings::default()
            },
            Settings {
                directory: "bad\0path".into(),
                ..Settings::default()
            },
        ] {
            assert!(save(dir, &settings).is_err());
            assert_eq!(read(dir)?, Settings::default());
        }
        for bad in [r#"{"shell":"unknown"}"#, r#"{"logs":true}"#, "invalid"] {
            fs::write(dir.join(FILE), bad)?;
            assert!(read(dir).is_err());
        }
        Ok(())
    }

    #[test]
    fn language_change_reaches_existing_translations() {
        let previous = current();
        for (language, expected) in [(Language::English, "Log In"), (Language::Chinese, "登录")] {
            set_for_test(Settings {
                language,
                ..Settings::default()
            });
            assert_eq!(crate::i18n::tr("登录", "Log In"), expected);
            assert_eq!(current().language, language);
        }
        set_for_test(previous);
    }

    #[cfg(windows)]
    #[test]
    fn saved_language_change_keeps_other_settings_on_restart() -> Result<()> {
        let dir = tempfile::tempdir()?;
        test_root(Some(dir.path().to_owned()));
        let mut settings = Settings {
            language: Language::Chinese,
            startup: Startup::Terminal,
            ..Settings::default()
        };
        set(settings.clone())?;
        let mut edited = current();
        edited.language = Language::English;
        set(edited)?;
        settings.language = Language::English;
        test_root(None);
        assert_eq!(current(), Settings::default());
        test_root(Some(dir.path().to_owned()));
        assert_eq!(current(), settings);
        assert_eq!(crate::i18n::tr("zh-CN", "en"), "en");
        test_root(None);
        Ok(())
    }
}
