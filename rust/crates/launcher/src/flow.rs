//! What the launcher does, in order, against an [`Env`] so the whole flow can be tested.
//!
//! This is the update-on-start design of Dumspy/wraex#110 in one place:
//!
//! 1. Read the arguments and delete a leftover `wraex.exe.old`.
//! 2. The running version is the newest `app-<version>` folder that has not failed.
//! 3. Ask GitHub for the latest release. Offline, slow (4 s) or "nothing newer" leaves the
//!    install alone.
//! 4. Download the release zip, unpack it into `app-<version>.partial`, run its `--self-test`
//!    and only then promote it to `app-<version>`. A version that fails is marked and skipped
//!    from then on.
//! 5. Replace the running launcher with the copy the release ships, when it differs.
//! 6. Start the newest startable version and delete what is no longer needed.
//!
//! Everything OS-specific is a trait method: the tests run this file against a fake install in
//! a temporary directory with real zips, which is where the ordering rules ("never start a
//! version that has not passed its self-test", "a bad update keeps the previous version") are
//! actually checked.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::path::Path;

use wraex_core::updates::compare_versions;
use wraex_core::updates::download::{WINDOWS_TARGET, sha256_file, zip_asset, zip_name};
use wraex_core::updates::layout::{self, AppVersion};
use wraex_core::updates::source::Release;

/// The app's executable name, both inside an `app-<version>` folder and at the install root,
/// where the same name is this launcher.
pub const APP_EXE: &str = "wraex.exe";

/// The launcher's file name inside a release: the self-update copies it over `<root>/wraex.exe`
/// when the release ships a different one.
pub const LAUNCHER_EXE: &str = "wraex-launcher.exe";

/// Held while one launcher checks and updates: a second one started meanwhile (a double
/// click, or the shortcut and an autostart together) would otherwise unpack into the same
/// `.partial` folder. The second launcher skips the update and only starts the app.
pub const LOCK_FILE: &str = "launcher.lock";

/// Where the previous launcher is moved while its replacement is written. Windows allows
/// renaming a running executable, which is what makes the replacement possible at all.
pub const OLD_LAUNCHER: &str = "wraex.exe.old";

/// Where downloads are staged under the install root.
pub const PACKAGES: &str = "packages";

/// The launcher's own log, beside the executable so a broken install still says why.
pub const LOG_FILE: &str = "launcher.log";

/// The most the log may grow to; the next line starts it over. A launcher that runs for months
/// must not grow its log without bound.
pub const LOG_LIMIT: u64 = 1_048_576;

/// How long the app gets to exit when it asked the launcher to restart it. The launcher starts
/// the new version after that regardless: a hung process must not keep Wraex closed.
pub const WAIT_PID_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// How long the unpacked app's `--self-test` may take before the update counts as failed.
pub const SELF_TEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// The version a fresh install compares against, so a first download can repair a broken
/// install that has no startable folder left.
const NO_VERSION: &str = "0.0.0";

/// What one launcher run did, which is also the process's exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// An app was started.
    Started,
    /// Nothing was complete enough to start; the user was told.
    NothingToStart,
}

impl Exit {
    /// The process exit code: 0 for a started app, 1 for an install that cannot start.
    pub const fn code(self) -> u8 {
        match self {
            Self::Started => 0,
            Self::NothingToStart => 1,
        }
    }
}

/// The launcher's own arguments, and the ones it passes on to the app.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Request {
    /// `--no-updates`: no check, no update, no launcher self-update.
    pub no_updates: bool,
    /// `--wait-pid <pid>`: the app that asked to restart, which must exit before the new one
    /// starts (otherwise its single-instance lock would refuse the new process).
    pub wait_pid: Option<u32>,
    /// Everything the app should see, `--no-updates` included.
    pub forwarded: Vec<String>,
}

impl Request {
    /// Splits the launcher's own flags from the app's, leaving every other argument for the
    /// app untouched.
    ///
    /// `--wait-pid` is only consumed when the next argument reads as a process id; a malformed
    /// pair is passed on so a caller's bug shows up in the app's arguments instead of
    /// silently disappearing here.
    pub fn parse(args: &[String]) -> Self {
        let mut request = Self::default();
        let mut index = 0_usize;
        while let Some(arg) = args.get(index) {
            index = index.saturating_add(1);
            if arg == "--no-updates" {
                request.no_updates = true;
                request.forwarded.push(arg.clone());
                continue;
            }
            if arg == "--wait-pid" {
                match args.get(index).and_then(|value| value.parse::<u32>().ok()) {
                    Some(pid) => {
                        request.wait_pid = Some(pid);
                        index = index.saturating_add(1);
                    }
                    None => request.forwarded.push(arg.clone()),
                }
                continue;
            }
            request.forwarded.push(arg.clone());
        }
        request
    }
}

/// What one launcher run needs from its surroundings.
///
/// Every method the flow cannot take from `std` alone is here, so the tests can run the whole
/// flow against a fake install: the network is [`Env::latest`] and [`Env::download`], the
/// spawned processes are [`Env::self_test`] and [`Env::spawn_app`], and the progress window is
/// [`Env::open_progress`] and [`Env::progress`].
pub trait Env {
    /// The install root: the directory holding the launcher, `app-*` folders, `packages/` and
    /// `launcher.log`.
    fn root(&self) -> &Path;

    /// The executable this process runs as. The self-update refuses anything that is not
    /// called `wraex.exe`, which keeps a dev build and the tests from replacing themselves.
    fn running_exe(&self) -> &Path;

    /// The newest published release; `Ok(None)` when there is none to see.
    fn latest(&self) -> Result<Option<Release>, String>;

    /// Downloads `release`'s Windows zip into `dir` and verifies it, reporting the bytes
    /// received out of the release's announced size. Fails when the user cancels, which the
    /// flow treats like any other download error.
    fn download(&self, release: &Release, dir: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String>;

    /// Runs `<exe> --self-test` and waits for it; `Ok(())` only for exit code 0.
    fn self_test(&self, exe: &Path) -> Result<(), String>;

    /// Starts `exe` with `args`, detached, its working directory beside the executable.
    fn spawn_app(&self, exe: &Path, args: &[String]) -> io::Result<()>;

    /// Waits for a process to exit, but never longer than [`WAIT_PID_TIMEOUT`].
    fn wait_for_pid(&self, pid: u32);

    /// Appends one line to `launcher.log`.
    fn log(&self, line: &str);

    /// Shows the progress window with `text` above the bar.
    fn open_progress(&self, text: &str);

    /// Moves the bar to `done` of `total`.
    fn progress(&self, done: u64, total: u64);

    /// Closes the progress window, if one is open. Safe to call twice.
    fn close_progress(&self);

    /// Whether the user closed the progress window to cancel the update.
    fn cancelled(&self) -> bool;

    /// Tells the user that nothing could be started (a message box on Windows).
    fn report_not_installed(&self);
}

/// Runs the whole flow: check, update, start.
pub fn run(env: &dyn Env, args: &[String]) -> Exit {
    let request = Request::parse(args);
    let root = env.root();
    let forwarded = request.forwarded.join(" ");
    env.log(&format!("launcher {}: start in {}", env!("CARGO_PKG_VERSION"), root.display()));
    env.log(&format!("launcher: forwarding [{forwarded}]"));

    remove_file(env, &root.join(OLD_LAUNCHER));
    if let Some(pid) = request.wait_pid {
        env.log(&format!("launcher: waiting for process {pid} to exit"));
        env.wait_for_pid(pid);
    }

    let current = startable(env);
    if request.no_updates {
        env.log("launcher: --no-updates, not checking for a new release");
    } else {
        match update_lock(env) {
            // Released when `_lock` drops, after the update and before the app starts.
            UpdateLock::Held(_lock) => check_and_update(env, current.as_ref()),
            UpdateLock::Unavailable => check_and_update(env, current.as_ref()),
            UpdateLock::Busy => env.log("launcher: another launcher is updating; starting without a check"),
        }
    }

    start(env, &request)
}

/// Whether this launcher may update: [`LOCK_FILE`] locked, held by another launcher, or not
/// lockable at all.
enum UpdateLock {
    /// Ours until the file drops.
    Held(std::fs::File),
    /// Another launcher is updating right now.
    Busy,
    /// The file cannot be opened or locked. That does not stop the update: a broken lock must
    /// not keep an install from ever updating.
    Unavailable,
}

/// Takes the exclusive [`LOCK_FILE`] lock without waiting for it.
fn update_lock(env: &dyn Env) -> UpdateLock {
    let path = env.root().join(LOCK_FILE);
    let file = match std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path) {
        Ok(file) => file,
        Err(error) => {
            env.log(&format!("launcher: cannot open {}: {error}", path.display()));
            return UpdateLock::Unavailable;
        }
    };
    match file.try_lock() {
        Ok(()) => UpdateLock::Held(file),
        Err(std::fs::TryLockError::WouldBlock) => UpdateLock::Busy,
        Err(std::fs::TryLockError::Error(error)) => {
            env.log(&format!("launcher: cannot lock {}: {error}", path.display()));
            UpdateLock::Unavailable
        }
    }
}

/// Step 6: starts the newest startable version and cleans up behind it.
fn start(env: &dyn Env, request: &Request) -> Exit {
    env.close_progress();
    let Some(app) = startable(env) else {
        env.log(&format!("launcher: no startable version under {}", env.root().display()));
        env.report_not_installed();
        return Exit::NothingToStart;
    };
    let exe = app.dir.join(APP_EXE);
    if let Err(error) = env.spawn_app(&exe, &request.forwarded) {
        env.log(&format!("launcher: cannot start {}: {error}", exe.display()));
        return Exit::NothingToStart;
    }
    env.log(&format!("launcher: started wraex {} from {}", app.version, app.dir.display()));
    // A locked old folder is normal on Windows (a tray-only copy of an older version may still
    // be running); cleanup reports it instead of failing the start.
    for (path, error) in layout::cleanup(env.root(), &app.version, APP_EXE) {
        env.log(&format!("launcher: cannot remove {}: {error}", path.display()));
    }
    Exit::Started
}

/// The newest complete version that has not failed its self-test, logging why there is none.
fn startable(env: &dyn Env) -> Option<AppVersion> {
    match layout::newest_startable(env.root(), APP_EXE) {
        Ok(app) => app,
        Err(error) => {
            env.log(&format!("launcher: cannot read {}: {error}", env.root().display()));
            None
        }
    }
}

/// Steps 3 and 4: ask for the newest release and install it when it is newer and intact.
fn check_and_update(env: &dyn Env, current: Option<&AppVersion>) {
    let current_version = current.map_or(NO_VERSION, |app| app.version.as_str());
    let release = match env.latest() {
        Ok(Some(release)) => release,
        Ok(None) => {
            env.log("launcher: no release published");
            return;
        }
        Err(error) => {
            env.log(&format!("launcher: update check failed: {error}"));
            return;
        }
    };
    if compare_versions(&release.version, current_version) != Some(Ordering::Greater) {
        env.log(&format!("launcher: wraex {current_version} is current; latest is {}", release.version));
        return;
    }
    if layout::is_failed(env.root(), &release.version) {
        env.log(&format!("launcher: wraex {} failed here before; skipping it", release.version));
        return;
    }
    if zip_asset(&release, WINDOWS_TARGET).is_none() {
        env.log(&format!("launcher: release {} has no {WINDOWS_TARGET} zip; not updating", release.version));
        return;
    }
    env.log(&format!("launcher: updating wraex {current_version} to {}", release.version));
    update(env, &release, current_version);
}

/// Step 4: download, unpack, self-test and promote `release`.
///
/// Every failure leaves the install as it was: the current version keeps starting, and the log
/// says why. A version that fails its self-test also gets a marker so it is not downloaded
/// again on every start; a download or unpack error does not, because a flaky network is not a
/// broken release.
fn update(env: &dyn Env, release: &Release, current_version: &str) {
    let root = env.root();
    let version = release.version.as_str();
    let packages = root.join(PACKAGES);
    let partial = layout::partial_dir(root, version);
    let zip = packages.join(zip_name(version, WINDOWS_TARGET));

    env.open_progress(&format!("Updating Wraex to v{version}…"));

    if let Err(error) = env.download(release, &packages, &mut |done, total| env.progress(done, total)) {
        abandon(env, &partial, &zip);
        if env.cancelled() {
            env.log("launcher: the update was cancelled");
        } else {
            env.log(&format!("launcher: cannot download wraex {version}: {error}; starting {current_version}"));
        }
        return;
    }
    if env.cancelled() {
        abandon(env, &partial, &zip);
        env.log("launcher: the update was cancelled");
        return;
    }
    if let Err(error) = layout::unpack_zip(&zip, &partial, &mut |done, total| env.progress(done, total)) {
        abandon(env, &partial, &zip);
        env.log(&format!("launcher: cannot unpack wraex {version}: {error}; starting {current_version}"));
        return;
    }
    if let Err(reason) = env.self_test(&partial.join(APP_EXE)) {
        env.log(&format!("update to {version} failed its self-test: {reason}; starting {current_version}"));
        if let Err(error) = layout::mark_failed(root, version, &reason) {
            env.log(&format!("launcher: cannot write the failed marker for {version}: {error}"));
        }
        abandon(env, &partial, &zip);
        return;
    }
    match layout::promote(root, version) {
        Ok(dir) => {
            env.log(&format!("launcher: promoted wraex {version} into {}", dir.display()));
            env.close_progress();
            remove_file(env, &zip);
            self_update(env, &dir);
        }
        Err(error) => {
            env.log(&format!("launcher: cannot promote wraex {version}: {error}; starting {current_version}"));
            abandon(env, &partial, &zip);
        }
    }
}

/// Step 5: replaces the running launcher with the copy from the promoted release, when the
/// release ships a different one.
///
/// Only a process called `wraex.exe` is replaced: the installed launcher runs under that name,
/// while a `cargo run` build (and the tests) use the binary's own name and must be left alone.
fn self_update(env: &dyn Env, app_dir: &Path) {
    let running = env.running_exe();
    if running.file_name().and_then(OsStr::to_str) != Some(APP_EXE) {
        env.log("launcher: not replacing itself: it does not run as wraex.exe");
        return;
    }
    let new = app_dir.join(LAUNCHER_EXE);
    if !new.is_file() {
        env.log(&format!("launcher: not replacing itself: {} is missing", new.display()));
        return;
    }
    let identical = match (sha256_file(&new), sha256_file(running)) {
        (Ok(new), Ok(running)) => new == running,
        (Err(error), _) => {
            env.log(&format!("launcher: cannot hash {}: {error}", new.display()));
            return;
        }
        (_, Err(error)) => {
            env.log(&format!("launcher: cannot hash {}: {error}", running.display()));
            return;
        }
    };
    if identical {
        env.log("launcher: the launcher is up to date");
        return;
    }

    let old = env.root().join(OLD_LAUNCHER);
    remove_file(env, &old);
    if let Err(error) = std::fs::rename(running, &old) {
        env.log(&format!("launcher: cannot move the old launcher aside: {error}"));
        return;
    }
    if let Err(error) = std::fs::copy(&new, running) {
        env.log(&format!("launcher: cannot write the new launcher: {error}"));
        if let Err(back) = std::fs::rename(&old, running) {
            env.log(&format!("launcher: cannot restore the old launcher: {back}"));
        }
        return;
    }
    env.log(&format!("launcher: replaced itself with the one from {}", app_dir.display()));
}

/// Closes the progress window and removes what a failed or cancelled update left behind.
fn abandon(env: &dyn Env, partial: &Path, zip: &Path) {
    env.close_progress();
    remove_dir(env, partial);
    remove_file(env, zip);
}

/// Removes a file, logging a failure that is not a missing file.
fn remove_file(env: &dyn Env, path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => env.log(&format!("launcher: cannot remove {}: {error}", path.display())),
    }
}

/// Removes a directory tree, logging a failure (a locked folder on Windows is normal).
fn remove_dir(env: &dyn Env, path: &Path) {
    match std::fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => env.log(&format!("launcher: cannot remove {}: {error}", path.display())),
    }
}

/// Appends one line to `<root>/launcher.log`, starting the file over once it passes
/// [`LOG_LIMIT`] so it cannot grow without bound.
pub fn log(root: &Path, line: &str) {
    let path = root.join(LOG_FILE);
    if std::fs::metadata(&path).is_ok_and(|metadata| metadata.len() > LOG_LIMIT) {
        _ = std::fs::remove_file(&path);
    }
    let opened = std::fs::OpenOptions::new().create(true).append(true).open(&path);
    let Ok(mut file) = opened else { return };
    _ = writeln!(file, "{line}");
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;

    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    use super::*;
    use wraex_core::updates::layout::{app_dir, failed_marker, partial_dir};
    use wraex_core::updates::source::Asset;

    /// A complete `app-<version>` folder holding the app's executable.
    fn install(root: &Path, version: &str) -> PathBuf {
        let dir = app_dir(root, version);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(APP_EXE), b"the app").unwrap();
        dir
    }

    /// A release whose only asset is the Windows zip, named as the packager names it.
    fn release(version: &str) -> Release {
        Release {
            version: version.to_owned(),
            assets: vec![Asset {
                name: zip_name(version, WINDOWS_TARGET),
                url: "https://github.com/Dumspy/wraex/releases/download/x/wraex.zip".to_owned(),
                size: 1,
                sha256: Some("00".repeat(32)),
            }],
        }
    }

    /// A release zip as the packager writes it: one wrapper folder with the app, its data and
    /// the launcher beside it.
    fn zip_bytes(version: &str, launcher: &[u8]) -> Vec<u8> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut buffer);
            let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            let folder = format!("wraex-{version}-{WINDOWS_TARGET}");
            for (name, bytes) in [
                (format!("{folder}/{APP_EXE}"), b"the new app".to_vec()),
                (format!("{folder}/{LAUNCHER_EXE}"), launcher.to_vec()),
                (format!("{folder}/assets/poe1/icon.png"), b"png".to_vec()),
            ] {
                writer.start_file(name, options).unwrap();
                writer.write_all(&bytes).unwrap();
            }
            writer.finish().unwrap();
        }
        buffer.into_inner()
    }

    /// A fake install: a root with a running `wraex.exe` in it, and nothing else until a test
    /// adds versions or a release.
    struct FakeEnv {
        root: PathBuf,
        running: PathBuf,
        release: Result<Option<Release>, String>,
        checks: Cell<usize>,
        zip: Option<Vec<u8>>,
        downloads: Cell<usize>,
        cancel: bool,
        self_test: Result<(), String>,
        tested: RefCell<Vec<PathBuf>>,
        spawned: RefCell<Vec<(PathBuf, Vec<String>)>>,
        logs: RefCell<Vec<String>>,
        waited: Cell<Option<u32>>,
        reported: Cell<bool>,
        cancelled: Cell<bool>,
        opened: RefCell<Option<String>>,
        last_progress: Cell<Option<(u64, u64)>>,
    }

    impl FakeEnv {
        fn new(root: &Path) -> Self {
            std::fs::write(root.join(APP_EXE), b"the old launcher").unwrap();
            Self {
                root: root.to_path_buf(),
                running: root.join(APP_EXE),
                release: Ok(None),
                checks: Cell::new(0),
                zip: None,
                downloads: Cell::new(0),
                cancel: false,
                self_test: Ok(()),
                tested: RefCell::new(Vec::new()),
                spawned: RefCell::new(Vec::new()),
                logs: RefCell::new(Vec::new()),
                waited: Cell::new(None),
                reported: Cell::new(false),
                cancelled: Cell::new(false),
                opened: RefCell::new(None),
                last_progress: Cell::new(None),
            }
        }

        /// Offers `release` with the zip the download writes.
        fn offering(mut self, release: &Release, launcher: &[u8]) -> Self {
            self.zip = Some(zip_bytes(&release.version, launcher));
            self.release = Ok(Some(release.clone()));
            self
        }

        /// The started app's arguments, for the one process a normal run starts.
        fn only_spawn(&self) -> (PathBuf, Vec<String>) {
            let spawned = self.spawned.borrow();
            assert_eq!(spawned.len(), 1, "exactly one app was started: {spawned:?}");
            spawned[0].clone()
        }

        /// Whether any log line contains `text`.
        fn logged(&self, text: &str) -> bool {
            self.logs.borrow().iter().any(|line| line.contains(text))
        }
    }

    impl Env for FakeEnv {
        fn root(&self) -> &Path {
            &self.root
        }

        fn running_exe(&self) -> &Path {
            &self.running
        }

        fn latest(&self) -> Result<Option<Release>, String> {
            self.checks.set(self.checks.get().saturating_add(1));
            self.release.clone()
        }

        fn download(&self, release: &Release, dir: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
            self.downloads.set(self.downloads.get().saturating_add(1));
            if self.cancel {
                self.cancelled.set(true);
                return Err("the sink reported a cancel".to_owned());
            }
            let Some(bytes) = &self.zip else { return Err("this release has no zip".to_owned()) };
            let path = dir.join(zip_name(&release.version, WINDOWS_TARGET));
            std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
            progress(1, 2);
            progress(2, 2);
            std::fs::write(&path, bytes).map_err(|error| error.to_string())
        }

        fn self_test(&self, exe: &Path) -> Result<(), String> {
            self.tested.borrow_mut().push(exe.to_path_buf());
            self.self_test.clone()
        }

        fn spawn_app(&self, exe: &Path, args: &[String]) -> io::Result<()> {
            self.spawned.borrow_mut().push((exe.to_path_buf(), args.to_vec()));
            Ok(())
        }

        fn wait_for_pid(&self, pid: u32) {
            self.waited.set(Some(pid));
        }

        fn log(&self, line: &str) {
            self.logs.borrow_mut().push(line.to_owned());
        }

        fn open_progress(&self, text: &str) {
            *self.opened.borrow_mut() = Some(text.to_owned());
        }

        fn progress(&self, done: u64, total: u64) {
            self.last_progress.set(Some((done, total)));
        }

        fn close_progress(&self) {}

        fn cancelled(&self) -> bool {
            self.cancelled.get()
        }

        fn report_not_installed(&self) {
            self.reported.set(true);
        }
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn a_matching_release_starts_the_current_version() {
        let temp = tempfile::tempdir().unwrap();
        let mut env = FakeEnv::new(temp.path());
        install(temp.path(), "0.2.0");
        env.release = Ok(Some(release("0.2.0")));

        assert_eq!(run(&env, &[]), Exit::Started);

        assert_eq!(env.checks.get(), 1);
        assert_eq!(env.downloads.get(), 0, "an equal version is not downloaded");
        assert_eq!(env.only_spawn().0, app_dir(temp.path(), "0.2.0").join(APP_EXE));
    }

    #[test]
    fn an_offline_check_starts_the_current_version() {
        let temp = tempfile::tempdir().unwrap();
        let mut env = FakeEnv::new(temp.path());
        install(temp.path(), "0.2.0");
        env.release = Err("offline".to_owned());

        assert_eq!(run(&env, &[]), Exit::Started);

        assert_eq!(env.downloads.get(), 0);
        assert!(env.logged("update check failed: offline"));
        assert_eq!(env.only_spawn().0, app_dir(temp.path(), "0.2.0").join(APP_EXE));
    }

    #[test]
    fn a_newer_release_is_promoted_and_the_older_ones_cleaned_up() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let env = FakeEnv::new(root).offering(&release("0.3.0"), b"the new launcher");
        install(root, "0.1.0");
        install(root, "0.2.0");

        assert_eq!(run(&env, &[]), Exit::Started);

        let promoted = app_dir(root, "0.3.0");
        assert!(promoted.join(APP_EXE).is_file(), "the new version is in place");
        assert!(!partial_dir(root, "0.3.0").exists(), "the unpack was promoted");
        assert_eq!(env.tested.borrow().as_slice(), [partial_dir(root, "0.3.0").join(APP_EXE)]);
        assert_eq!(env.last_progress.get(), Some((3, 3)), "the unpack drove the bar");
        assert!(app_dir(root, "0.2.0").is_dir(), "the previous version is the rollback");
        assert!(!app_dir(root, "0.1.0").exists(), "anything older is deleted");
        assert_eq!(env.only_spawn().0, promoted.join(APP_EXE));
        assert!(!root.join(PACKAGES).join(zip_name("0.3.0", WINDOWS_TARGET)).exists(), "the zip is deleted");
    }

    #[test]
    fn a_failed_self_test_marks_the_version_and_starts_the_previous_one() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut env = FakeEnv::new(root).offering(&release("0.3.0"), b"the new launcher");
        env.self_test = Err("wraex 0.3.0: missing assets/poe1/icon.png".to_owned());
        install(root, "0.2.0");

        assert_eq!(run(&env, &[]), Exit::Started);

        assert!(failed_marker(root, "0.3.0").is_file(), "the failed version is marked");
        let reason = std::fs::read_to_string(failed_marker(root, "0.3.0")).unwrap();
        assert!(reason.contains("missing assets/poe1/icon.png"), "{reason}");
        assert!(!app_dir(root, "0.3.0").exists());
        assert!(!partial_dir(root, "0.3.0").exists(), "the broken unpack is removed");
        assert!(env.logged("failed its self-test"), "the log says why the update was not used");
        assert_eq!(env.only_spawn().0, app_dir(root, "0.2.0").join(APP_EXE));
    }

    #[test]
    fn a_version_that_already_failed_is_not_downloaded_again() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let env = FakeEnv::new(root).offering(&release("0.3.0"), b"the new launcher");
        install(root, "0.2.0");
        layout::mark_failed(root, "0.3.0", "crashed").unwrap();

        assert_eq!(run(&env, &[]), Exit::Started);

        assert_eq!(env.downloads.get(), 0);
        assert!(env.logged("failed here before"));
        assert_eq!(env.only_spawn().0, app_dir(root, "0.2.0").join(APP_EXE));
    }

    #[test]
    fn a_download_error_leaves_no_failed_marker() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut env = FakeEnv::new(root);
        env.release = Ok(Some(release("0.3.0")));
        env.zip = None;
        install(root, "0.2.0");

        assert_eq!(run(&env, &[]), Exit::Started);

        assert!(env.logged("cannot download wraex 0.3.0"));
        assert!(!failed_marker(root, "0.3.0").exists(), "a network error is not a broken release");
        assert!(!partial_dir(root, "0.3.0").exists());
        assert_eq!(env.only_spawn().0, app_dir(root, "0.2.0").join(APP_EXE));
    }

    #[test]
    fn a_cancelled_update_starts_the_current_version() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut env = FakeEnv::new(root);
        env.release = Ok(Some(release("0.3.0")));
        env.cancel = true;
        install(root, "0.2.0");

        assert_eq!(run(&env, &[]), Exit::Started);

        assert!(env.cancelled.get());
        assert!(env.logged("cancelled"));
        assert!(!failed_marker(root, "0.3.0").exists());
        assert_eq!(env.only_spawn().0, app_dir(root, "0.2.0").join(APP_EXE));
    }

    #[test]
    fn nothing_to_start_is_reported() {
        let temp = tempfile::tempdir().unwrap();
        let mut env = FakeEnv::new(temp.path());
        env.release = Err("offline".to_owned());

        assert_eq!(run(&env, &[]), Exit::NothingToStart);

        assert!(env.reported.get());
        assert!(env.spawned.borrow().is_empty());
        assert_eq!(Exit::NothingToStart.code(), 1);
        assert_eq!(Exit::Started.code(), 0);
    }

    #[test]
    fn wait_pid_is_consumed_and_no_updates_skips_the_check() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let env = FakeEnv::new(root).offering(&release("0.3.0"), b"the new launcher");
        install(root, "0.2.0");

        let request = args(&["--wait-pid", "4321", "--game", "poe2", "--no-updates"]);
        assert_eq!(run(&env, &request), Exit::Started);

        assert_eq!(env.waited.get(), Some(4321));
        assert_eq!(env.checks.get(), 0, "--no-updates does not ask GitHub");
        assert_eq!(env.downloads.get(), 0);
        let (exe, forwarded) = env.only_spawn();
        assert_eq!(exe, app_dir(root, "0.2.0").join(APP_EXE));
        assert_eq!(forwarded, ["--game", "poe2", "--no-updates"], "the pid is the launcher's own argument");
    }

    #[test]
    fn the_request_keeps_a_malformed_wait_pid_for_the_app() {
        let request = Request::parse(&args(&["--wait-pid", "not-a-pid", "--game", "poe1"]));
        assert_eq!(request.wait_pid, None);
        assert_eq!(request.forwarded, ["--wait-pid", "not-a-pid", "--game", "poe1"]);
        assert!(!request.no_updates);

        let request = Request::parse(&args(&["--wait-pid"]));
        assert_eq!(request.wait_pid, None);
        assert_eq!(request.forwarded, ["--wait-pid"]);
    }

    #[test]
    fn the_launcher_replaces_itself_with_the_one_from_the_release() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let env = FakeEnv::new(root).offering(&release("0.2.0"), b"the new launcher");
        install(root, "0.1.0");

        assert_eq!(run(&env, &[]), Exit::Started);

        assert_eq!(std::fs::read(root.join(APP_EXE)).unwrap(), b"the new launcher");
        assert_eq!(std::fs::read(root.join(OLD_LAUNCHER)).unwrap(), b"the old launcher");
        assert!(env.logged("replaced itself"));
    }

    #[test]
    fn a_launcher_not_called_wraex_exe_is_left_alone() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut env = FakeEnv::new(root).offering(&release("0.2.0"), b"the new launcher");
        // A `cargo run` build: the binary keeps its own name.
        env.running = root.join(LAUNCHER_EXE);
        std::fs::write(&env.running, b"the dev build").unwrap();
        install(root, "0.1.0");

        assert_eq!(run(&env, &[]), Exit::Started);

        assert_eq!(std::fs::read(&env.running).unwrap(), b"the dev build");
        assert!(!root.join(OLD_LAUNCHER).exists());
        assert!(env.logged("does not run as wraex.exe"));
    }

    #[test]
    fn a_second_launcher_does_not_update_while_the_first_one_does() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        install(root, "0.2.0");
        let held =
            std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(root.join(LOCK_FILE)).unwrap();
        held.lock().unwrap();
        let env = FakeEnv::new(root).offering(&release("0.3.0"), b"launcher");

        run(&env, &[]);

        assert!(!app_dir(root, "0.3.0").exists(), "the locked update was left to the other launcher");
        assert_eq!(env.only_spawn().0, app_dir(root, "0.2.0").join(APP_EXE));
        assert!(env.logged("another launcher is updating"));
    }

    #[test]
    fn a_leftover_old_launcher_is_deleted_on_start() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let env = FakeEnv::new(root);
        install(root, "0.1.0");
        std::fs::write(root.join(OLD_LAUNCHER), b"from a crash").unwrap();

        assert_eq!(run(&env, &[]), Exit::Started);

        assert!(!root.join(OLD_LAUNCHER).exists());
    }

    #[test]
    fn the_log_appends_and_starts_over_when_it_is_full() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();

        log(root, "first");
        log(root, "second");
        let written = std::fs::read_to_string(root.join(LOG_FILE)).unwrap();
        assert_eq!(written, "first\nsecond\n");

        std::fs::write(root.join(LOG_FILE), "x".repeat(usize::try_from(LOG_LIMIT).unwrap() + 1)).unwrap();
        log(root, "after the limit");
        let written = std::fs::read_to_string(root.join(LOG_FILE)).unwrap();
        assert_eq!(written, "after the limit\n", "an oversized log is started over");
    }
}
