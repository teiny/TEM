use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Title {
    Bookmark,
    Host,
    UserHost,
    Combined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Panel {
    Keep,
    Files,
    Collapse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Network {
    pub connect_timeout: u32,
    pub keepalive: u32,
    pub max_missed: u32,
    pub double_click: bool,
    pub title: Title,
    pub hide_address: bool,
    pub lock_minutes: u32,
    pub panel: Panel,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            connect_timeout: 10,
            keepalive: 10,
            max_missed: 3,
            double_click: false,
            title: Title::Bookmark,
            hide_address: false,
            lock_minutes: 30,
            panel: Panel::Keep,
        }
    }
}

impl Network {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            (1..=120).contains(&self.connect_timeout),
            "Invalid SSH connection timeout"
        );
        ensure!(self.keepalive <= 300, "Invalid SSH keepalive interval");
        ensure!(
            (1..=30).contains(&self.max_missed),
            "Invalid SSH keepalive count"
        );
        ensure!(
            matches!(self.lock_minutes, 0 | 5 | 15 | 30 | 60),
            "Invalid credential vault timeout"
        );
        Ok(())
    }

    pub(crate) fn address(self, address: &str) -> String {
        if self.hide_address {
            "••••".into()
        } else {
            address.to_owned()
        }
    }

    pub(crate) fn name(self, name: &str, address: &str) -> String {
        if !self.hide_address {
            return name.to_owned();
        }
        // Stored addresses are canonical host:port or [IPv6]:port. A bookmark
        // often uses the same address, with or without its port, as its name.
        let host = address
            .rsplit_once(':')
            .map_or(address, |(host, _)| host)
            .trim_matches(['[', ']']);
        if host.is_empty() {
            return name.to_owned();
        }
        let mut result = String::with_capacity(name.len());
        let mut last = 0;
        for (start, _) in name
            .to_ascii_lowercase()
            .match_indices(&host.to_ascii_lowercase())
        {
            result.push_str(&name[last..start]);
            result.push_str("••••");
            last = start + host.len();
        }
        result.push_str(&name[last..]);
        result
    }

    pub(crate) fn session_title(self, name: &str, user: &str, address: &str) -> String {
        let address_label = self.address(address);
        match self.title {
            Title::Bookmark if !name.is_empty() => self.name(name, address),
            Title::Host => address_label,
            Title::Combined if !name.is_empty() => {
                format!("{} · {user}@{address_label}", self.name(name, address))
            }
            _ => format!("{user}@{address_label}"),
        }
    }
}

pub(crate) fn current() -> Network {
    super::CURRENT.with_borrow(|s| s.network)
}

pub(crate) fn display_address(address: &str) -> String {
    current().address(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_defaults_partial_profiles_and_limits() {
        let mut n: Network = serde_json::from_str("{}").unwrap();
        assert_eq!(n, Network::default());
        assert_eq!(
            (n.connect_timeout, n.keepalive, n.max_missed, n.lock_minutes),
            (10, 10, 3, 30)
        );
        n.validate().unwrap();
        for (key, bad) in [
            ("connect_timeout", 0),
            ("connect_timeout", 121),
            ("keepalive", 301),
            ("max_missed", 0),
            ("max_missed", 31),
            ("lock_minutes", 10),
        ] {
            let bad: Network = serde_json::from_value(serde_json::json!({(key):bad})).unwrap();
            assert!(bad.validate().is_err());
        }
        n.keepalive = 0;
        n.lock_minutes = 0;
        n.validate().unwrap();
    }

    #[test]
    fn ssh_titles_and_address_masking() {
        let mut n = Network::default();
        let title = |n: Network| n.session_title("Build", "alice", "build.example:22");
        assert_eq!(title(n), "Build");
        assert_eq!(n.session_title("", "bob", "example:22"), "bob@example:22");
        n.title = Title::UserHost;
        assert_eq!(title(n), "alice@build.example:22");
        n.title = Title::Host;
        assert_eq!(title(n), "build.example:22");
        n.title = Title::Combined;
        assert_eq!(title(n), "Build · alice@build.example:22");
        n.hide_address = true;
        assert_eq!(title(n), "Build · alice@••••");
        for (name, address) in [
            ("Build.EXAMPLE", "build.example:22"),
            ("[2001:db8::1]", "[2001:db8::1]:22"),
            ("host 10.1.2.3", "10.1.2.3:22"),
        ] {
            assert!(!n.session_title(name, "user", address).contains(name));
            assert_eq!(n.address(address), "••••");
        }
    }
}
