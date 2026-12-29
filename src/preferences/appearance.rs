use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Scheme {
    #[default]
    CodeDark,
    OneDark,
    Dracula,
    Solarized,
    GithubLight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Cursor {
    #[default]
    Bar,
    Block,
    Underline,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Appearance {
    pub theme: Theme,
    pub scheme: Scheme,
    pub font: String,
    pub size: u32,
    pub line_height: u32,
    pub cursor: Cursor,
    pub blink: bool,
    pub zoom: u32,
    pub opacity: u32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            scheme: Scheme::CodeDark,
            font: String::new(),
            size: 16,
            line_height: 130,
            cursor: Cursor::Bar,
            blink: false,
            zoom: 100,
            opacity: 100,
        }
    }
}

impl Appearance {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (10..=36).contains(&self.size)
                && (100..=200).contains(&self.line_height)
                && (80..=200).contains(&self.zoom)
                && (50..=100).contains(&self.opacity)
                && self.font.len() <= 256
                && !self.font.chars().any(char::is_control),
            "Invalid appearance settings"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_profiles_use_defaults_and_invalid_metrics_are_rejected() {
        assert_eq!(
            serde_json::from_str::<Appearance>("{}").unwrap(),
            Appearance::default()
        );
        for input in [
            r#"{"size":9}"#,
            r#"{"size":37}"#,
            r#"{"zoom":79}"#,
            r#"{"zoom":201}"#,
            r#"{"line_height":99}"#,
            r#"{"line_height":201}"#,
            r#"{"opacity":49}"#,
            r#"{"opacity":101}"#,
            r#"{"font":"bad\nfont"}"#,
        ] {
            assert!(
                serde_json::from_str::<Appearance>(input)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
    }
}
