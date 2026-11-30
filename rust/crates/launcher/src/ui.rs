//! The progress window: a small "Updating Wraex" dialog while a release downloads and unpacks.
//!
//! The launcher is a Windows install helper, so this is a plain Win32 window rather than a
//! toolkit: it appears for the few seconds an update takes and shows a line and a bar. The
//! window has its own thread (the `win32` module below) because the flow thread is busy
//! reading the download, and its close button cancels the update instead of killing the
//! launcher.
//!
//! On macOS and Linux the launcher is only built for development and for the tests, so there
//! is nothing to draw: every method is a no-op and [`cancelled`] is always `false`.

/// The progress window, or a no-op where there is no Win32 window to draw in.
#[derive(Debug)]
pub struct Progress {
    /// `None` when the window could not be created, which must not stop an update.
    #[cfg(windows)]
    window: Option<win32::Window>,
}

#[cfg(windows)]
impl Progress {
    /// Opens the window with `text` above the bar.
    pub fn open(text: &str) -> Self {
        Self { window: win32::Window::open(text) }
    }

    /// Moves the bar to `done` of `total`. A window that is already gone ignores it.
    pub fn set(&self, done: u64, total: u64) {
        if let Some(window) = &self.window {
            window.set(done, total);
        }
    }

    /// Closes the window and waits for its thread to end.
    pub fn close(self) {
        if let Some(window) = self.window {
            window.close();
        }
    }
}

#[cfg(not(windows))]
impl Progress {
    /// There is no window to open here; the update runs without one.
    pub const fn open(_text: &str) -> Self {
        Self {}
    }

    /// Nothing to move: there is no bar.
    #[expect(clippy::unused_self, reason = "the same signature as the Win32 window, which is only a no-op here")]
    pub const fn set(&self, _done: u64, _total: u64) {}

    /// Nothing to close: there is no window.
    #[expect(clippy::unused_self, reason = "the same signature as the Win32 window, which is only a no-op here")]
    pub const fn close(self) {}
}

/// Whether the user closed the progress window, which cancels the update.
#[cfg(windows)]
pub fn cancelled() -> bool {
    win32::cancelled()
}

/// Makes the process per-monitor DPI aware before the first window exists, so the window is
/// crisp on a scaled display.
#[cfg(windows)]
pub fn prepare() {
    win32::prepare();
}

/// Shows a blocking error box, for a start that cannot happen.
#[cfg(windows)]
pub fn error(message: &str) {
    win32::error(message);
}

/// The update cannot be cancelled here: there is no window to close.
#[cfg(not(windows))]
pub const fn cancelled() -> bool {
    false
}

#[cfg(windows)]
mod win32;
