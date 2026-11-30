//! The Wraex launcher: `<root>\wraex.exe` on an installed copy of Wraex.
//!
//! The launcher is what the shortcuts and autostart point at. It checks GitHub for a newer
//! release, downloads and self-tests it, and then starts the newest complete `app-<version>`
//! folder (Dumspy/wraex#110). It never touches the files of the version it is about to start,
//! so a failed update simply leaves the previous version in place.
//!
//! This file is only the wiring: the flow is [`flow`], the HTTP is [`net`] and the progress
//! window is [`ui`]. Everything here is the real filesystem, the real network and real
//! processes; the tests substitute a fake [`flow::Env`] instead.
//!
//! Arguments: `--no-updates` skips the check and the update, `--wait-pid <pid>` waits for the
//! app that asked to restart, and every other argument (including `--no-updates`) goes on to
//! the app.

// A release build on Windows is a GUI program: the launcher is started from a shortcut, and a
// console window flashing up before Wraex appears would be a bug. The log lives beside the
// executable (`launcher.log`).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod flow;
mod net;
mod ui;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::sync::PoisonError;
use std::thread;
use std::time::{Duration, Instant};

use wraex_core::updates::download::{WINDOWS_TARGET, download_zip};
use wraex_core::updates::source::{GitHubReleases, Release, ReleaseSource};

use crate::flow::Env;
use crate::net::{Net, ProgressSource};

/// The message a user gets when no version can be started: whatever went wrong is in
/// `launcher.log` beside the executable, but the install has to be replaced by hand.
const NOT_INSTALLED: &str = "Wraex is not installed correctly. Reinstall it from the latest release.";

fn main() -> ExitCode {
    #[cfg(windows)]
    ui::prepare();

    let running = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            _ = writeln!(io::stderr(), "wraex-launcher: cannot find its own path: {error}");
            return ExitCode::FAILURE;
        }
    };
    // The install root is where the launcher sits: the app asks for it too
    // (`wraex_core::updates::layout::root_of_app_exe`), so both agree on what an install is.
    let root = running.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let env = RealEnv::new(root, running);
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(flow::run(&env, &args).code())
}

/// The real [`Env`]: the install root the launcher runs from, the network and the progress
/// window.
#[derive(Debug)]
struct RealEnv {
    root: PathBuf,
    running: PathBuf,
    net: Net,
    /// The one progress window, if an update opened it. Behind a `Mutex` because [`Env`] hands
    /// out `&self` and the window is a resource the flow opens, moves and closes.
    progress: Mutex<Option<ui::Progress>>,
}

impl RealEnv {
    /// An environment for the install rooted at `root`, started as `running`.
    fn new(root: PathBuf, running: PathBuf) -> Self {
        Self { root, running, net: Net::new(), progress: Mutex::new(None) }
    }
}

impl Env for RealEnv {
    fn root(&self) -> &Path {
        &self.root
    }

    fn running_exe(&self) -> &Path {
        &self.running
    }

    fn latest(&self) -> Result<Option<Release>, String> {
        GitHubReleases::new(&self.net).latest()
    }

    fn download(&self, release: &Release, dir: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
        let cancelled = || self.cancelled();
        let source = ProgressSource::new(&self.net, progress, &cancelled);
        download_zip(&source, release, WINDOWS_TARGET, dir).map(|_| ()).map_err(|error| error.to_string())
    }

    fn self_test(&self, exe: &Path) -> Result<(), String> {
        run_self_test(exe, |line| self.log(line))
    }

    fn spawn_app(&self, exe: &Path, args: &[String]) -> io::Result<()> {
        let mut command = Command::new(exe);
        command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // The app reads `assets/` beside itself, and a shortcut's working directory is the
        // install root, not the version folder.
        if let Some(dir) = exe.parent() {
            command.current_dir(dir);
        }
        // The app must outlive the launcher, so it gets no console of its own and is not tied
        // to the launcher's process group (the same flags `wraex_platform::updater` uses).
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
        command.spawn().map(|_| ())
    }

    fn wait_for_pid(&self, pid: u32) {
        wait_for_process(pid);
    }

    fn log(&self, line: &str) {
        flow::log(&self.root, line);
    }

    fn open_progress(&self, text: &str) {
        let mut slot = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        *slot = Some(ui::Progress::open(text));
    }

    fn progress(&self, done: u64, total: u64) {
        let slot = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(window) = slot.as_ref() {
            window.set(done, total);
        }
    }

    fn close_progress(&self) {
        let window = self.progress.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(window) = window {
            window.close();
        }
    }

    fn cancelled(&self) -> bool {
        ui::cancelled()
    }

    fn report_not_installed(&self) {
        #[cfg(windows)]
        ui::error(NOT_INSTALLED);
        #[cfg(not(windows))]
        {
            _ = writeln!(io::stderr(), "wraex-launcher: {NOT_INSTALLED}");
        }
    }
}

/// Runs `<exe> --self-test` and captures what it prints into the launcher's log.
///
/// The app's self-test checks that its assets came with the release and prints
/// `wraex <version>: ok`; a non-zero exit, a spawn error or a timeout means the unpacked
/// version must not be promoted. The output is logged before the result is returned, so a
/// failure explains itself.
fn run_self_test(exe: &Path, log: impl Fn(&str)) -> Result<(), String> {
    let mut child = Command::new(exe)
        .arg("--self-test")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run {}: {error}", exe.display()))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {}
            Err(error) => return Err(format!("cannot wait for {}: {error}", exe.display())),
        }
        if start.elapsed() >= flow::SELF_TEST_TIMEOUT {
            _ = child.kill();
            _ = child.wait();
            return Err(format!("did not finish in {} s", flow::SELF_TEST_TIMEOUT.as_secs()));
        }
        thread::sleep(Duration::from_millis(100));
    }
    let output = child.wait_with_output().map_err(|error| format!("cannot read the self-test output: {error}"))?;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        log(&format!("self-test: {line}"));
    }
    for line in String::from_utf8_lossy(&output.stderr).lines() {
        log(&format!("self-test: {line}"));
    }
    if output.status.success() {
        return Ok(());
    }
    Err(output.status.code().map_or_else(|| "was killed".to_owned(), |code| format!("exited with code {code}")))
}

/// Waits for the app that asked to restart to exit, so its single-instance lock is gone before
/// the replacement starts.
#[cfg(windows)]
#[expect(unsafe_code, reason = "`OpenProcess` and `WaitForSingleObject` are Win32 FFI")]
fn wait_for_process(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

    // SAFETY: `SYNCHRONIZE` only; the handle is closed below and no Rust memory is shared.
    let opened = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) };
    let Ok(process) = opened else { return };
    let millis = u32::try_from(flow::WAIT_PID_TIMEOUT.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: `process` is a live handle this function owns.
    _ = unsafe { WaitForSingleObject(process, millis) };
    // SAFETY: the handle is closed exactly once, here.
    _ = unsafe { CloseHandle(process) };
}

/// Polls the process at `pid` until it is gone, for the platforms the launcher is only built on
/// in development. Signal 0 checks for the process and sends nothing.
#[cfg(unix)]
#[expect(unsafe_code, reason = "`kill(pid, 0)` is the only portable existence check")]
fn wait_for_process(pid: u32) {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return };
    let Some(deadline) = Instant::now().checked_add(flow::WAIT_PID_TIMEOUT) else { return };
    while Instant::now() < deadline {
        // SAFETY: signal 0 performs the existence check and delivers nothing.
        if unsafe { libc::kill(pid, 0) } != 0 {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}
