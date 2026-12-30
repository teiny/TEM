//! Coordinate a restore with operations that span more than one profile file.
//! Book and vault edits also have their own locks, acquired after this one.
use crate::bookmarks::vault_file::open_regular;
use anyhow::Result;
use std::{fs::File, path::Path};

pub(crate) struct ProfileLock(File);

impl Drop for ProfileLock {
    fn drop(&mut self) {
        // A child can retain a copy of the descriptor between fork and exec.
        // Release the lock when the guard ends, even if that copy is still open.
        let _ = self.0.unlock();
    }
}

pub(crate) fn shared(root: &Path) -> Result<ProfileLock> {
    let file = open_regular(&root.join("profile.lock"), true)?;
    file.try_lock_shared()?;
    Ok(ProfileLock(file))
}

pub(crate) fn exclusive(root: &Path) -> Result<ProfileLock> {
    let file = open_regular(&root.join("profile.lock"), true)?;
    file.try_lock()?;
    Ok(ProfileLock(file))
}

#[cfg(all(test, any(unix, windows)))]
#[test]
fn profile_lock_releases_while_a_duplicated_descriptor_is_open() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();

    // Reproduce the close-only behavior with a duplicate standing in for the child.
    let file = open_regular(&root.join("profile.lock"), true)?;
    file.try_lock()?;
    let inherited = file.try_clone()?;
    drop(file);
    assert!(shared(root).is_err());
    drop(inherited);

    let acquire: [fn(&Path) -> Result<ProfileLock>; 2] = [shared, exclusive];
    for lock in acquire {
        let guard = lock(root)?;
        let inherited = guard.0.try_clone()?;
        assert!(exclusive(root).is_err());
        drop(guard);
        let _next = exclusive(root)?;
        drop(inherited);
    }
    Ok(())
}
