//! Select the active profile at launch and coordinate access to its files.
//! Book and vault edits also have their own locks, acquired after this one.
use crate::bookmarks::vault_file::open_regular;
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

const PORTABLE_FOLDER: &str = "TEM-profile";
const LOCATOR_FILE: &str = "profile-directory.json";
const LOCATOR_LIMIT: u64 = 256 * 1024;
static OVERRIDE: OnceLock<LaunchOverride> = OnceLock::new();

struct LaunchOverride {
    root: PathBuf,
    from_command_line: bool,
}

pub(crate) fn init() -> Result<()> {
    let explicit = profile_arg(std::env::args_os().skip(1))?;
    let from_command_line = explicit.is_some();
    if let Some(root) = select_root(explicit, locator().as_deref(), std::env::current_exe)? {
        let _ = OVERRIDE.set(LaunchOverride {
            root,
            from_command_line,
        });
    }
    Ok(())
}

pub(crate) fn root() -> Result<PathBuf> {
    if let Some(launch) = OVERRIDE.get() {
        return Ok(launch.root.clone());
    }
    Ok(dirs::data_local_dir()
        .context("No local data directory")?
        .join("TEM"))
}

pub(crate) fn command_line_override() -> bool {
    OVERRIDE
        .get()
        .is_some_and(|launch| launch.from_command_line)
}

// Keep the launcher preference outside the profile so its location does not
// depend on the selected directory and profile backups do not carry it.
fn locator() -> Option<PathBuf> {
    #[cfg(all(test, windows))]
    let base = crate::preferences::root().ok()?.join("test-launch");
    #[cfg(not(all(test, windows)))]
    let base = dirs::config_local_dir()?.join("TEM-launch");
    Some(base.join(LOCATOR_FILE))
}

pub(crate) fn saved_directory() -> Result<Option<PathBuf>> {
    read_saved_directory(locator().as_deref())
}

pub(crate) fn set_saved_directory(directory: Option<&Path>) -> Result<Option<PathBuf>> {
    let file = locator().context("Cannot locate launcher settings")?;
    let directory = directory
        .map(|path| prepare_root(path, false))
        .transpose()?;
    write_locator(&file, directory.as_deref())?;
    Ok(directory)
}

fn read_saved_directory(file: Option<&Path>) -> Result<Option<PathBuf>> {
    let Some(file) = file else {
        return Ok(None);
    };
    read_locator(file)
        .with_context(|| format!("Cannot read saved profile selection {}", file.display()))
}

fn read_locator(file: &Path) -> Result<Option<PathBuf>> {
    let input = match open_regular(file, false) {
        Ok(input) => input,
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == ErrorKind::NotFound) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let mut data = Vec::new();
    input.take(LOCATOR_LIMIT + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= LOCATOR_LIMIT,
        "Profile selection is too large"
    );
    let directory: PathBuf = serde_json::from_slice(&data)?;
    ensure!(
        directory.is_absolute(),
        "Expected an absolute profile directory"
    );
    Ok(Some(directory))
}

fn write_locator(file: &Path, directory: Option<&Path>) -> Result<()> {
    let Some(directory) = directory else {
        return match fs::remove_file(file) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        };
    };
    let parent = file.parent().context("Cannot locate launcher directory")?;
    create_directory(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut temp, directory)?;
    temp.write_all(b"\n")?;
    temp.as_file().sync_all()?;
    temp.persist(file)?;
    Ok(())
}

fn select_root(
    explicit: Option<PathBuf>,
    locator: Option<&Path>,
    executable: impl FnOnce() -> io::Result<PathBuf>,
) -> Result<Option<PathBuf>> {
    let (path, create) = if let Some(path) = explicit {
        (
            std::path::absolute(path).context("Cannot resolve the profile path")?,
            true,
        )
    } else if let Some(path) = read_saved_directory(locator)? {
        (path, false)
    } else if let Some(path) = adjacent_profile(&executable().context("Cannot locate TEM")?)? {
        (path, false)
    } else {
        return Ok(None);
    };
    prepare_root(&path, create)
        .with_context(|| format!("Cannot use profile directory {}", path.display()))
        .map(Some)
}

fn profile_arg(args: impl IntoIterator<Item = OsString>) -> Result<Option<PathBuf>> {
    let mut args = args.into_iter();
    let Some(flag) = args.next() else {
        return Ok(None);
    };
    if flag == "--profile-dir"
        && let Some(path) = args.next()
        && !path.is_empty()
        && path != "--profile-dir"
        && args.next().is_none()
    {
        return Ok(Some(PathBuf::from(path)));
    }
    bail!("Usage: tem [--profile-dir <folder>]");
}

fn adjacent_profile(executable: &Path) -> Result<Option<PathBuf>> {
    let path = executable
        .parent()
        .context("Cannot locate the TEM application folder")?
        .join(PORTABLE_FOLDER);
    match fs::symlink_metadata(&path) {
        Ok(_) => Ok(Some(path)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error)
            .with_context(|| format!("Cannot inspect profile directory {}", path.display())),
    }
}

fn create_directory(path: &Path) -> io::Result<()> {
    let mut directory = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        directory.mode(0o700);
    }
    directory.recursive(true).create(path)
}

fn prepare_root(path: &Path, create: bool) -> Result<PathBuf> {
    if create {
        create_directory(path)?;
    }
    let root = fs::canonicalize(path)?;
    ensure!(root.is_dir(), "Expected a directory");
    // Preferences and backup restore stage changes in this directory before renaming.
    tempfile::NamedTempFile::new_in(&root)?.close()?;
    Ok(root)
}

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

#[cfg(test)]
#[test]
fn profile_argument_keeps_native_paths_and_rejects_invalid_usage() -> Result<()> {
    let parse = |args: &[&str]| profile_arg(args.iter().map(OsString::from));
    assert_eq!(parse(&[])?, None);
    let path = Path::new("USB 配置").join("tem profile");
    assert_eq!(
        profile_arg(["--profile-dir".into(), path.clone().into_os_string()])?,
        Some(path)
    );
    for args in [
        &["--profile-dir"][..],
        &["--profile-dir", ""],
        &["--profile-dir", "--profile-dir"],
        &["--profile-dir", "profile", "extra"],
    ] {
        assert!(parse(args).is_err());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn portable_profile_follows_the_application_folder() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let original = temp.path().join("original");
    let executable = original.join("tem.exe");
    fs::create_dir(&original)?;
    assert_eq!(adjacent_profile(&executable)?, None);
    let profile = original.join(PORTABLE_FOLDER);
    fs::write(&profile, b"not a directory")?;
    assert_eq!(adjacent_profile(&executable)?, Some(profile.clone()));
    assert!(prepare_root(&profile, false).is_err());
    fs::remove_file(&profile)?;
    let prepared = prepare_root(&profile, true)?;
    fs::write(prepared.join("settings.json"), b"{}")?;

    let moved = temp.path().join("USB 便携版");
    fs::rename(original, &moved)?;
    let selected = adjacent_profile(&moved.join("tem.exe"))?.context("Missing portable profile")?;
    assert_eq!(selected, moved.join(PORTABLE_FOLDER));
    assert_eq!(
        fs::read(prepare_root(&selected, false)?.join("settings.json"))?,
        b"{}"
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn saved_directory_takes_effect_on_launch_and_reset_clears_only_selection() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let locator = root.join("launcher").join(LOCATOR_FILE);
    let portable = root.join(PORTABLE_FOLDER);
    let saved = root.join("选定目录 with spaces");
    let explicit = root.join("explicit");
    fs::create_dir(&portable)?;
    fs::create_dir(&saved)?;
    fs::write(saved.join("settings.json"), b"{}")?;
    let launch = |explicit| select_root(explicit, Some(&locator), || Ok(root.join("tem.exe")));

    assert_eq!(launch(None)?, Some(fs::canonicalize(&portable)?));
    write_locator(&locator, Some(&saved))?;
    assert_eq!(read_saved_directory(Some(&locator))?, Some(saved.clone()));
    assert_eq!(launch(None)?, Some(fs::canonicalize(&saved)?));
    assert_eq!(
        launch(Some(explicit.clone()))?,
        Some(fs::canonicalize(&explicit)?)
    );

    let missing = root.join("unavailable");
    write_locator(&locator, Some(&missing))?;
    assert!(launch(None).is_err());
    assert!(!missing.exists());
    fs::write(&locator, b"\"relative\"")?;
    assert!(launch(None).is_err());
    assert_eq!(
        launch(Some(explicit.clone()))?,
        Some(fs::canonicalize(&explicit)?)
    );

    write_locator(&locator, None)?;
    assert_eq!(launch(None)?, Some(fs::canonicalize(&portable)?));
    assert_eq!(fs::read(saved.join("settings.json"))?, b"{}");
    assert!(!portable.join("settings.json").exists());
    Ok(())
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
