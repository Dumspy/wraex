//! Starting the app again through the launcher at the install root.
//!
//! The launcher, not the app, installs an update (Dumspy/wraex#110): the app only asks for a
//! restart. `--wait-pid <pid>` makes the launcher wait until this process has exited before it
//! starts the newest `app-<version>`, so a restart never runs two copies at once and never
//! replaces a folder the running app still holds open.
//!
//! The argument list is built by a pure function ([`restart_args`]) so the hand-off can be
//! tested without spawning anything; [`restart`] adds the OS calls and the detach flags.

use std::path::Path;
use std::process::{Command, Stdio};

/// The launcher's file name at the install root; the app itself runs from `app-<version>`.
pub const LAUNCHER_EXE: &str = "wraex.exe";

/// The launcher's arguments for a restart: `--wait-pid <pid>` first, then the app's own
/// arguments, which the launcher forwards back to the new app (such as `--game poe2`).
pub fn restart_args(pid: u32, forwarded: &[String]) -> Vec<String> {
    let mut args = vec!["--wait-pid".to_owned(), pid.to_string()];
    args.extend(forwarded.iter().cloned());
    args
}

/// Starts the launcher at `root` for a restart, detached from this process.
///
/// It gets no console and no inherited handles, and `root` is its working directory (where it
/// looks for its `app-*` folders, as the shortcuts that start it do).
///
/// The caller quits only once this returns `Ok`: a launcher that cannot start leaves the
/// running app in place instead of quitting into nothing.
pub fn restart(root: &Path, pid: u32, forwarded: &[String]) -> std::io::Result<()> {
    let mut command = Command::new(root.join(LAUNCHER_EXE));
    command
        .args(restart_args(pid, forwarded))
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // The launcher must outlive the app it waits for, so it gets no console of its own and
    // is not tied to the caller's process group.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    command.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_waits_for_this_process_and_forwards_its_arguments() {
        let forwarded = ["--game".to_owned(), "poe2".to_owned()];
        assert_eq!(restart_args(4242, &forwarded), ["--wait-pid", "4242", "--game", "poe2"]);
    }

    #[test]
    fn a_restart_without_arguments_only_waits() {
        assert_eq!(restart_args(7, &[]), ["--wait-pid", "7"]);
    }
}
