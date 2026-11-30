//! The install layout the launcher and the app share: one folder per version.
//!
//! A small launcher at `<root>\wraex.exe` starts the newest usable version from an
//! `app-<version>` folder:
//!
//! ```text
//! <root>\wraex.exe            the launcher (a separate crate)
//! <root>\app-0.2.0\wraex.exe  the app, plus assets\ and licences\ beside it
//! <root>\app-0.3.0\...
//! <root>\app-0.3.0.partial\   an unpack in progress (never started)
//! <root>\app-0.3.0.failed     a marker file: this version failed its `--self-test`
//! ```
//!
//! An update never touches the running version's files: the launcher unpacks the release
//! zip into a `.partial` folder, self-tests it there, then renames it into place with
//! [`promote`]. A version is used only once it is complete and has passed that test, so a
//! half-written folder cannot be started. A version that failed leaves a `.failed` marker,
//! and [`newest_startable`] skips it on every later start.
//!
//! Rolling back is then just "the previous folder is still there": [`cleanup`] keeps the
//! running version and the newest one older than it, so the launcher can start that older
//! folder when the newer one fails. Everything here is pure `std` plus the `zip` crate, so
//! the launcher and the app can share it without the rest of the application.

use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use thiserror::Error;

use super::compare_versions;

/// Prefix of a version's install folder, e.g. `app-0.2.0`.
pub const APP_PREFIX: &str = "app-";

/// Suffix of a folder still being unpacked: it is never started, and a later run deletes it.
pub const PARTIAL_SUFFIX: &str = ".partial";

/// Suffix of the marker file recording that a version failed its self-test.
pub const FAILED_SUFFIX: &str = ".failed";

/// The folder a finished version lives in, e.g. `<root>/app-0.2.0`.
pub fn app_dir(root: &Path, version: &str) -> PathBuf {
    root.join(format!("{APP_PREFIX}{version}"))
}

/// The folder a release zip is unpacked into before it is complete.
pub fn partial_dir(root: &Path, version: &str) -> PathBuf {
    root.join(format!("{APP_PREFIX}{version}{PARTIAL_SUFFIX}"))
}

/// The marker file that keeps a version which failed its self-test from starting again.
pub fn failed_marker(root: &Path, version: &str) -> PathBuf {
    root.join(format!("{APP_PREFIX}{version}{FAILED_SUFFIX}"))
}

/// The version an `app-<version>` entry name holds, if it is one. The suffixes are refused
/// before the version is read: a prerelease such as `0.3.0-rc.1.partial` would otherwise
/// parse as a version of its own.
fn version_of(name: &str) -> Option<&str> {
    let version = name.strip_prefix(APP_PREFIX)?;
    if version.ends_with(PARTIAL_SUFFIX) || version.ends_with(FAILED_SUFFIX) {
        return None;
    }
    compare_versions(version, version).map(|_| version)
}

/// One complete install: the version text and the folder holding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppVersion {
    /// The version as the folder names it, without `app-` and without a leading `v`.
    pub version: String,
    /// The `app-<version>` folder.
    pub dir: PathBuf,
}

/// Every complete install under `root`, newest first: a directory `app-<version>` whose
/// version [`compare_versions`] can read and that holds `exe_name`.
///
/// A missing root has no versions, and an entry that cannot be read or whose name is not a
/// version is skipped, because a stray file in the install root must not stop the launcher.
pub fn complete_versions(root: &Path, exe_name: &str) -> io::Result<Vec<AppVersion>> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut versions = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else { continue };
        let Some(version) = version_of(name) else { continue };
        if !path.join(exe_name).is_file() {
            continue;
        }
        let version = version.to_owned();
        versions.push(AppVersion { version, dir: path });
    }
    versions.sort_by(|a, b| compare_versions(&b.version, &a.version).unwrap_or(std::cmp::Ordering::Equal));
    Ok(versions)
}

/// Whether `version` failed its self-test on this machine, so the launcher must skip it.
pub fn is_failed(root: &Path, version: &str) -> bool {
    failed_marker(root, version).is_file()
}

/// Records that `version` failed its self-test, with `reason` for the log. A marked version
/// is skipped on every later start, until a complete copy is promoted over it.
pub fn mark_failed(root: &Path, version: &str, reason: &str) -> io::Result<()> {
    std::fs::write(failed_marker(root, version), reason)
}

/// The newest complete install that has not failed its self-test; `None` when there is none
/// to start. Falling back to an older folder is what makes a bad update survivable.
pub fn newest_startable(root: &Path, exe_name: &str) -> io::Result<Option<AppVersion>> {
    Ok(complete_versions(root, exe_name)?.into_iter().find(|app| !is_failed(root, &app.version)))
}

/// Why a release zip could not be unpacked.
#[derive(Debug, Error)]
pub enum UnpackError {
    /// Creating, removing or writing the destination failed.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// The archive itself is broken or cannot be read.
    #[error("the archive cannot be read: {0}")]
    Zip(String),
    /// The entries do not describe one install tree, or one tries to leave it.
    #[error("{0}")]
    Layout(String),
}

/// Unpacks the release zip `zip` into `dest`, which is replaced if it exists.
///
/// The archive has one top-level folder (`wraex-<version>-<target>/`), and that folder's
/// contents are what `dest` should hold, so the folder is stripped. Every entry must share
/// that one folder and none may be absolute or climb out with `..`; both are checked before
/// `dest` is touched, which is the zip-slip guard. `progress` is called after each entry with
/// the entries done and the archive's total, so a slow unpack can report itself.
pub fn unpack_zip(zip: &Path, dest: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<(), UnpackError> {
    let file = std::fs::File::open(zip)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| UnpackError::Zip(error.to_string()))?;
    let entries = archive.len();
    let top = top_folder(&mut archive, entries)?;

    match std::fs::remove_dir_all(dest) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    std::fs::create_dir_all(dest)?;

    let total = u64::try_from(entries).unwrap_or(u64::MAX);
    let mut done = 0_u64;
    for index in 0..entries {
        let mut entry = archive.by_index(index).map_err(|error| UnpackError::Zip(error.to_string()))?;
        let path = enclosed_entry(&entry)?;
        let relative = path.strip_prefix(&top).map_err(|error| {
            UnpackError::Layout(format!("{} is not inside {}: {error}", path.display(), top.display()))
        })?;
        if !relative.as_os_str().is_empty() {
            let target = dest.join(relative);
            if entry.is_dir() {
                std::fs::create_dir_all(&target)?;
            } else {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut output = std::fs::File::create(&target)?;
                std::io::copy(&mut entry, &mut output)?;
                // Flushed to the device before the folder is promoted, so a crash cannot
                // leave a complete-looking install with an empty tail.
                output.flush()?;
            }
        }
        done = done.saturating_add(1);
        progress(done, total);
    }
    Ok(())
}

/// The single top-level folder every entry of the archive lives in, which is the wrapper
/// the release zip adds around the install tree.
fn top_folder<R: Read + io::Seek>(archive: &mut zip::ZipArchive<R>, entries: usize) -> Result<PathBuf, UnpackError> {
    let mut top: Option<PathBuf> = None;
    for index in 0..entries {
        let entry = archive.by_index(index).map_err(|error| UnpackError::Zip(error.to_string()))?;
        let path = enclosed_entry(&entry)?;
        let Some(Component::Normal(name)) = path.components().next() else {
            return Err(UnpackError::Layout(format!("the entry {} has no top-level folder", path.display())));
        };
        let name = PathBuf::from(name);
        match &top {
            Some(folder) if folder != &name => {
                return Err(UnpackError::Layout("the archive has more than one top-level folder".to_owned()));
            }
            Some(_) => {}
            None => top = Some(name),
        }
    }
    top.ok_or_else(|| UnpackError::Layout("the archive has no entries".to_owned()))
}

/// The entry's path inside the destination.
///
/// `enclosed_name` rejects a `..` that would climb out, but it quietly makes an absolute name
/// relative (a leading `/` or drive letter is dropped), so those are refused first: a release
/// zip never has one, and joining one would write outside `dest`.
fn enclosed_entry<R: Read + ?Sized>(entry: &zip::read::ZipFile<'_, R>) -> Result<PathBuf, UnpackError> {
    let name = entry.name().map_err(|error| UnpackError::Zip(error.to_string()))?;
    if is_absolute_entry(&name) {
        return Err(UnpackError::Layout(format!("the entry {name} is an absolute path")));
    }
    entry.enclosed_name().ok_or_else(|| {
        let name = entry.name().map_or_else(|_| "<unreadable>".to_owned(), std::borrow::Cow::into_owned);
        UnpackError::Layout(format!("the entry {name} leaves the install folder"))
    })
}

/// Whether an entry name is rooted on any platform: a leading separator, a drive letter with a
/// colon, or a UNC share. A release zip's entries are all relative to its one folder.
fn is_absolute_entry(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some('/' | '\\') => true,
        Some(first) if first.is_ascii_alphabetic() => chars.next() == Some(':'),
        _ => false,
    }
}

/// Moves a finished unpack into place.
///
/// `app-<version>.partial` becomes `app-<version>`, replacing an earlier copy of the same
/// version, and that copy's failed marker goes away. Called only after the unpacked app
/// passed its self-test.
pub fn promote(root: &Path, version: &str) -> io::Result<PathBuf> {
    let from = partial_dir(root, version);
    let to = app_dir(root, version);
    match std::fs::remove_dir_all(&to) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    std::fs::rename(&from, &to)?;
    match std::fs::remove_file(failed_marker(root, version)) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(to)
}

/// Deletes what the launcher no longer needs, and reports the deletions that failed (a
/// folder still open on Windows is normal) instead of stopping: one locked old version must
/// not keep the others around.
///
/// Every `app-*.partial` folder goes, since an unpack is either promoted or restarted from
/// scratch. Of the complete versions it keeps `keep` (the running one) and the newest version
/// older than it, which is the rollback. A failed version's folder goes too, unless it is
/// `keep`. Nothing outside `root` and no entry that is not an `app-` folder is ever touched.
pub fn cleanup(root: &Path, keep: &str, exe_name: &str) -> Vec<(PathBuf, io::Error)> {
    let mut failures = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else { return failures };
    let names: Vec<String> =
        entries.flatten().filter_map(|entry| entry.file_name().to_str().map(str::to_owned)).collect();

    for name in &names {
        if name.starts_with(APP_PREFIX) && name.ends_with(PARTIAL_SUFFIX) {
            remove_dir(&root.join(name), &mut failures);
        }
    }

    let complete = complete_versions(root, exe_name).unwrap_or_default();
    // Newest first, so the first one older than `keep` is the rollback.
    let previous = complete
        .iter()
        .find(|app| compare_versions(&app.version, keep) == Some(std::cmp::Ordering::Less))
        .map(|app| app.version.clone());
    let installed: Vec<String> = names.iter().filter_map(|name| version_of(name).map(str::to_owned)).collect();
    for version in &installed {
        if version.as_str() == keep {
            continue;
        }
        let is_previous = previous.as_deref() == Some(version.as_str());
        let failed = is_failed(root, version);
        let completed = complete.iter().any(|app| app.version == version.as_str());
        if failed || (!is_previous && completed) {
            remove_dir(&app_dir(root, version), &mut failures);
        }
    }
    failures
}

/// Removes a directory, recording the failure instead of returning it: a locked folder only
/// matters to the caller's log, and the other deletions still happen.
fn remove_dir(path: &Path, failures: &mut Vec<(PathBuf, io::Error)>) {
    if !path.is_dir() {
        return;
    }
    if let Err(error) = std::fs::remove_dir_all(path) {
        failures.push((path.to_path_buf(), error));
    }
}

/// The install root when `exe` runs from an `app-<version>` folder under a launcher.
///
/// `None` for a portable copy or any other way of starting the app. This is how the app
/// knows whether an update can be installed at all.
pub fn root_of_app_exe(exe: &Path, launcher_name: &str) -> Option<PathBuf> {
    let dir = exe.parent()?;
    // A `.partial` or malformed folder is not an install.
    version_of(dir.file_name()?.to_str()?)?;
    let root = dir.parent()?;
    if !root.join(launcher_name).is_file() {
        return None;
    }
    Some(root.to_path_buf())
}

#[cfg(test)]
mod tests {
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    use super::*;

    /// The app's file name in an install folder.
    const EXE: &str = "wraex.exe";

    /// A complete `app-<version>` folder with its exe.
    fn install(root: &Path, version: &str) -> PathBuf {
        let dir = app_dir(root, version);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(EXE), b"the app").unwrap();
        dir
    }

    /// Writes a zip at `path` with the given `(name, bytes)` entries.
    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, bytes) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn the_names_follow_the_launcher_layout() {
        let root = Path::new("root");
        assert_eq!(app_dir(root, "0.2.0").file_name().unwrap(), "app-0.2.0");
        assert_eq!(partial_dir(root, "0.2.0").file_name().unwrap(), "app-0.2.0.partial");
        assert_eq!(failed_marker(root, "0.2.0").file_name().unwrap(), "app-0.2.0.failed");
        assert_eq!(APP_PREFIX, "app-");
        assert_eq!(PARTIAL_SUFFIX, ".partial");
        assert_eq!(FAILED_SUFFIX, ".failed");
    }

    #[test]
    fn complete_versions_are_sorted_newest_first() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        install(root, "0.1.0");
        install(root, "0.2.0");
        install(root, "0.2.0-rc.1");
        install(root, "0.10.0");
        // A prerelease's unpack in progress is not a version either.
        std::fs::create_dir_all(partial_dir(root, "0.11.0-rc.1")).unwrap();
        std::fs::write(partial_dir(root, "0.11.0-rc.1").join(EXE), b"half").unwrap();
        // A folder without its exe is not complete.
        std::fs::create_dir_all(app_dir(root, "0.3.0")).unwrap();
        // Neither an unpack in progress nor a marker nor a plain folder is a version.
        std::fs::create_dir_all(partial_dir(root, "0.4.0")).unwrap();
        std::fs::write(failed_marker(root, "0.5.0"), b"bad").unwrap();
        std::fs::create_dir_all(root.join("notes")).unwrap();

        let found = complete_versions(root, EXE).unwrap();
        let versions: Vec<&str> = found.iter().map(|app| app.version.as_str()).collect();
        assert_eq!(versions, ["0.10.0", "0.2.0", "0.2.0-rc.1", "0.1.0"]);
        assert_eq!(found[0].dir, app_dir(root, "0.10.0"));
        assert_eq!(complete_versions(&root.join("missing"), EXE).unwrap(), Vec::<AppVersion>::new());
    }

    #[test]
    fn a_failed_version_is_skipped_and_keeps_its_reason() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        install(root, "0.1.0");
        install(root, "0.2.0");
        assert_eq!(newest_startable(root, EXE).unwrap().map(|app| app.version), Some("0.2.0".to_owned()));

        mark_failed(root, "0.2.0", "the self-test crashed").unwrap();

        assert!(is_failed(root, "0.2.0"));
        assert!(!is_failed(root, "0.1.0"));
        assert_eq!(std::fs::read_to_string(failed_marker(root, "0.2.0")).unwrap(), "the self-test crashed");
        assert_eq!(newest_startable(root, EXE).unwrap().map(|app| app.version), Some("0.1.0".to_owned()));
        assert!(newest_startable(&root.join("missing"), EXE).unwrap().is_none());
    }

    #[test]
    fn unpack_zip_strips_the_one_top_folder() {
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("wraex-0.2.0.zip");
        write_zip(
            &archive,
            &[
                ("wraex-0.2.0-x86_64-pc-windows-msvc/wraex.exe", b"the app"),
                ("wraex-0.2.0-x86_64-pc-windows-msvc/assets/data.json", b"{}"),
                ("wraex-0.2.0-x86_64-pc-windows-msvc/licences/", b""),
            ],
        );
        let dest = temp.path().join("app-0.2.0.partial");

        let mut seen = Vec::new();
        unpack_zip(&archive, &dest, &mut |done, total| seen.push((done, total))).unwrap();

        assert_eq!(std::fs::read(dest.join("wraex.exe")).unwrap(), b"the app");
        assert_eq!(std::fs::read(dest.join("assets/data.json")).unwrap(), b"{}");
        assert!(dest.join("licences").is_dir());
        assert!(!dest.join("wraex-0.2.0-x86_64-pc-windows-msvc").exists());
        assert_eq!(seen, [(1, 3), (2, 3), (3, 3)]);
    }

    #[test]
    fn unpack_zip_replaces_an_earlier_unpack() {
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("wraex-0.2.0.zip");
        write_zip(&archive, &[("wraex-0.2.0/wraex.exe", b"the app")]);
        let dest = temp.path().join("app-0.2.0.partial");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join("left-over.txt"), b"from a failed attempt").unwrap();

        unpack_zip(&archive, &dest, &mut |_, _| {}).unwrap();

        assert_eq!(std::fs::read(dest.join("wraex.exe")).unwrap(), b"the app");
        assert!(!dest.join("left-over.txt").exists());
    }

    #[test]
    fn a_zip_slip_entry_is_refused_before_anything_is_written() {
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("evil.zip");
        write_zip(&archive, &[("wraex-0.2.0/../../evil.txt", b"x")]);
        let dest = temp.path().join("app-0.2.0.partial");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join("keep.txt"), b"keep").unwrap();

        let error = unpack_zip(&archive, &dest, &mut |_, _| {}).unwrap_err();

        assert!(matches!(error, UnpackError::Layout(_)), "{error:?}");
        assert!(!temp.path().join("evil.txt").exists());
        assert!(dest.join("keep.txt").exists(), "a refused archive leaves the previous unpack alone");
    }

    #[test]
    fn an_absolute_entry_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("absolute.zip");
        write_zip(&archive, &[("/wraex-0.2.0/wraex.exe", b"the app")]);

        let error = unpack_zip(&archive, &temp.path().join("app-0.2.0.partial"), &mut |_, _| {}).unwrap_err();

        assert!(matches!(error, UnpackError::Layout(_)), "{error:?}");
    }

    #[test]
    fn an_archive_with_two_top_folders_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("two-folders.zip");
        write_zip(&archive, &[("a/wraex.exe", b"x"), ("b/wraex.exe", b"y")]);
        let dest = temp.path().join("app-0.2.0.partial");

        let error = unpack_zip(&archive, &dest, &mut |_, _| {}).unwrap_err();

        assert!(matches!(error, UnpackError::Layout(_)), "{error:?}");
        assert!(!dest.exists(), "nothing was written");
    }

    #[test]
    fn promote_replaces_the_target_and_clears_the_failed_marker() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        // An earlier copy of the same version failed, and the new unpack is ready.
        install(root, "0.2.0");
        std::fs::write(app_dir(root, "0.2.0").join("old.txt"), b"old").unwrap();
        std::fs::create_dir_all(partial_dir(root, "0.2.0")).unwrap();
        std::fs::write(partial_dir(root, "0.2.0").join(EXE), b"new").unwrap();
        mark_failed(root, "0.2.0", "the first unpack crashed").unwrap();

        let promoted = promote(root, "0.2.0").unwrap();

        assert_eq!(promoted, app_dir(root, "0.2.0"));
        assert_eq!(std::fs::read(promoted.join(EXE)).unwrap(), b"new");
        assert!(!promoted.join("old.txt").exists(), "the failed copy is replaced");
        assert!(!partial_dir(root, "0.2.0").exists());
        assert!(!is_failed(root, "0.2.0"));
    }

    #[test]
    fn cleanup_keeps_the_current_version_and_one_rollback() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for version in ["0.1.0", "0.2.0", "0.3.0", "0.4.0", "0.5.0"] {
            install(root, version);
        }
        mark_failed(root, "0.2.0", "the self-test crashed").unwrap();
        std::fs::create_dir_all(partial_dir(root, "0.6.0")).unwrap();
        let notes = root.join("notes");
        std::fs::create_dir_all(&notes).unwrap();

        let failures = cleanup(root, "0.5.0", EXE);

        assert!(failures.is_empty(), "{failures:?}");
        assert!(app_dir(root, "0.5.0").is_dir(), "the running version stays");
        assert!(app_dir(root, "0.4.0").is_dir(), "the newest older version is the rollback");
        assert!(!app_dir(root, "0.3.0").exists());
        assert!(!app_dir(root, "0.2.0").exists(), "a failed version goes");
        assert!(!app_dir(root, "0.1.0").exists());
        assert!(!partial_dir(root, "0.6.0").exists(), "an unfinished unpack is restarted");
        assert!(notes.is_dir(), "a folder that is not an install is never touched");
    }

    #[test]
    fn cleanup_deletes_a_failed_rollback_instead_of_keeping_it() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        install(root, "0.3.0");
        install(root, "0.4.0");
        install(root, "0.5.0");
        mark_failed(root, "0.4.0", "the self-test crashed").unwrap();

        let failures = cleanup(root, "0.5.0", EXE);

        assert!(failures.is_empty(), "{failures:?}");
        assert!(app_dir(root, "0.5.0").is_dir());
        assert!(!app_dir(root, "0.4.0").exists(), "a version that cannot start is no rollback");
    }

    #[test]
    fn the_install_root_is_found_from_the_app_exe() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::write(root.join("wraex-launcher.exe"), b"the launcher").unwrap();
        let exe = install(root, "0.2.0").join(EXE);

        assert_eq!(root_of_app_exe(&exe, "wraex-launcher.exe"), Some(root.to_path_buf()));

        // A folder that is only being unpacked, and a launcher that is not there, are both
        // "not an install".
        std::fs::create_dir_all(partial_dir(root, "0.3.0")).unwrap();
        assert_eq!(root_of_app_exe(&partial_dir(root, "0.3.0").join(EXE), "wraex-launcher.exe"), None);
        assert_eq!(root_of_app_exe(&exe, "other-launcher.exe"), None);

        let portable = tempfile::tempdir().unwrap();
        let portable_exe = portable.path().join(EXE);
        std::fs::write(&portable_exe, b"portable").unwrap();
        assert_eq!(root_of_app_exe(&portable_exe, "wraex-launcher.exe"), None);
    }
}
