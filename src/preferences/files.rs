//! Portable SFTP defaults. A backup can carry paths from another platform.
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

macro_rules! selection {
    ($name:ident: $first:ident $(, $option:ident)*) => {
        #[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub(crate) enum $name {
            #[default]
            $first, $($option,)*
        }
    }
}

selection!(Local: Home, Downloads, Custom);
selection!(SizeUnit: Auto, Bytes, Kb, Mb, Gb);
selection!(Sort: Name, Size, Modified);
selection!(Conflict: Ask, Overwrite, Skip, Rename);
selection!(DoubleClick: Download, Open, Edit);

#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Files {
    pub local: Local,
    pub custom_local: String,
    pub remote: String,
    pub hide_hidden: bool,
    pub manual_refresh: bool,
    pub unit: SizeUnit,
    pub hide_size: bool,
    pub modified: bool,
    pub permissions: bool,
    pub sort: Sort,
    pub descending: bool,
    pub conflict: Conflict,
    pub double_click: DoubleClick,
    pub upload_direct: bool,
}

impl Files {
    pub(crate) fn current() -> Self {
        super::CURRENT.with_borrow(|s| s.files.clone())
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let local = &self.custom_local;
        ensure!(
            (local.is_empty() && self.local != Local::Custom)
                || (local.len() <= 32768
                    && !local.chars().any(char::is_control)
                    && (local.starts_with('/')
                        || matches!(local.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic()))),
            "Invalid local SFTP directory"
        );
        ensure!(
            self.remote.is_empty()
                || (self.remote.starts_with('/')
                    && self.remote.len() <= 32768
                    && !self.remote.chars().any(char::is_control)),
            "Invalid remote SFTP directory"
        );
        Ok(())
    }

    pub(crate) fn local_path(&self) -> PathBuf {
        let preferred = match self.local {
            Local::Home => None,
            Local::Downloads => dirs::download_dir(),
            Local::Custom => Some(PathBuf::from(&self.custom_local)),
        };
        preferred
            .filter(|path| path.is_absolute() && path.is_dir())
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| Path::new(".").to_owned())
    }

    pub(crate) fn remote_path<'a>(&'a self, bookmark: &'a str) -> &'a str {
        if !bookmark.is_empty() {
            bookmark
        } else if !self.remote.is_empty() {
            &self.remote
        } else {
            "."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_bookmark_precedence() {
        let mut files: Files = serde_json::from_str("{}").unwrap();
        assert_eq!(files, Files::default());
        assert_eq!(files.remote_path(""), ".");
        files.remote = "/".into();
        assert_eq!(files.remote_path(""), "/");
        files.remote = "/etc".into();
        assert_eq!(files.remote_path("/srv"), "/srv");
        assert_eq!(files.remote_path(""), "/etc");
    }

    #[test]
    fn paths_allow_foreign_platforms_but_reject_relative_or_control_characters() {
        let mut files = Files {
            local: Local::Custom,
            ..Default::default()
        };
        assert!(files.validate().is_err());
        for path in [r"D:\example", "/home/example"] {
            files.custom_local = path.into();
            assert!(files.validate().is_ok());
        }
        for path in ["relative", "/home\nother"] {
            files.remote = path.into();
            assert!(files.validate().is_err());
        }
    }
}
