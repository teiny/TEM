//! Coordinate a restore with operations that span more than one profile file.
//! Book and vault edits also have their own locks, acquired after this one.
use crate::bookmarks::vault_file::open_regular;
use anyhow::Result;
use std::{fs::File, path::Path};

pub(crate) fn shared(root: &Path) -> Result<File> {
    let file = open_regular(&root.join("profile.lock"), true)?;
    file.try_lock_shared()?;
    Ok(file)
}

pub(crate) fn exclusive(root: &Path) -> Result<File> {
    let file = open_regular(&root.join("profile.lock"), true)?;
    file.try_lock()?;
    Ok(file)
}
