//! Store only explicit per-bookmark choices. Inherited values must follow
//! changes to the global settings, even when an older bookmark is reopened.
use crate::preferences::{
    interaction::Bell,
    network::{self, Network, Panel},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct TerminalOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bell: Option<Bell>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connect_timeout: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keepalive: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_missed: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<Panel>,
}

impl TerminalOverrides {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    fn resolve(&self, global: Network) -> Network {
        Network {
            connect_timeout: self.connect_timeout.unwrap_or(global.connect_timeout),
            keepalive: self.keepalive.unwrap_or(global.keepalive),
            max_missed: self.max_missed.unwrap_or(global.max_missed),
            panel: self.panel.unwrap_or(global.panel),
            ..global
        }
    }

    pub fn network(&self) -> Network {
        self.resolve(network::current())
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        self.resolve(Network::default()).validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::network::Title;

    #[test]
    fn only_explicit_values_override_changing_global_settings() {
        let mut global = Network {
            title: Title::Combined,
            hide_address: true,
            panel: Panel::Files,
            ..Default::default()
        };
        assert_eq!(TerminalOverrides::default().resolve(global), global);
        let overrides = TerminalOverrides {
            bell: Some(Bell::Off),
            keepalive: Some(0),
            panel: Some(Panel::Keep),
            ..Default::default()
        };
        overrides.validate().unwrap();
        let json = serde_json::json!({"bell":"off", "keepalive":0, "panel":"keep"});
        assert_eq!(serde_json::to_value(overrides).unwrap(), json);
        assert_eq!(
            serde_json::from_value::<TerminalOverrides>(json).unwrap(),
            overrides
        );
        for timeout in [1, 120] {
            global.connect_timeout = timeout;
            global.max_missed = 30;
            assert_eq!(
                overrides.resolve(global),
                Network {
                    keepalive: 0,
                    panel: Panel::Keep,
                    ..global
                }
            );
        }
    }
}
