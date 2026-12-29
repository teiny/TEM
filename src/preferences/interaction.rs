use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum RightClick {
    #[default]
    Menu,
    Paste,
    Terminal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum CtrlV {
    #[default]
    Local,
    Always,
    Terminal,
}

impl CtrlV {
    pub(crate) fn pastes(self, remote: bool) -> bool {
        self == Self::Always || (self == Self::Local && !remote)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Multiline {
    #[default]
    Preview,
    Direct,
    Flatten,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Bell {
    #[default]
    Off,
    Sound,
    Visual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Interaction {
    pub(crate) copy_on_select: bool,
    pub(crate) right_click: RightClick,
    pub(crate) ctrl_v: CtrlV,
    pub(crate) multiline: Multiline,
    // Zero disables only the length warning, not the multiline preview.
    pub(crate) paste_limit: u32,
    pub(crate) history: usize,
    pub(crate) wheel_lines: u32,
    pub(crate) bell: Bell,
}

impl Default for Interaction {
    fn default() -> Self {
        Self {
            copy_on_select: false,
            right_click: RightClick::Menu,
            ctrl_v: CtrlV::Local,
            multiline: Multiline::Preview,
            paste_limit: 5000,
            history: 10000,
            wheel_lines: 3,
            bell: Bell::Off,
        }
    }
}

impl Interaction {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            (1000..=100000).contains(&self.history),
            "Invalid scrollback limit"
        );
        ensure!((1..=10).contains(&self.wheel_lines), "Invalid wheel speed");
        ensure!(
            self.paste_limit == 0 || (500..=100000).contains(&self.paste_limit),
            "Invalid paste limit"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interaction_defaults_and_bounds() {
        let defaults = Interaction::default();
        assert_eq!(serde_json::from_str::<Interaction>("{}").unwrap(), defaults);
        for json in [
            r#"{"history":999}"#,
            r#"{"history":100001}"#,
            r#"{"wheel_lines":0}"#,
            r#"{"wheel_lines":11}"#,
            r#"{"paste_limit":499}"#,
            r#"{"paste_limit":100001}"#,
        ] {
            assert!(
                serde_json::from_str::<Interaction>(json)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        let preferences = Interaction {
            copy_on_select: true,
            right_click: RightClick::Terminal,
            ctrl_v: CtrlV::Always,
            multiline: Multiline::Flatten,
            paste_limit: 0,
            history: 100000,
            wheel_lines: 10,
            bell: Bell::Visual,
        };
        preferences.validate().unwrap();
        let json = serde_json::to_string(&preferences).unwrap();
        assert_eq!(
            serde_json::from_str::<Interaction>(&json).unwrap(),
            preferences
        );
    }
}
