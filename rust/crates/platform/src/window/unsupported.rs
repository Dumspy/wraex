//! The window hook on platforms without one.
//!
//! macOS, X11 and Wayland are follow-ups (see the module's documentation): the shell keeps its
//! ordinary windows there, and every call that would move, style or focus a window is a
//! no-op. A stub rather than `cfg`s in the caller, so the shell's wiring stays one code path.

use super::{Bounds, CapturedKey, GameWindowEvents, KeyEvent, MouseEvent, WakeFn, WatchError, WindowTarget};

/// Nothing to follow: [`Watcher::start`] always fails with [`WatchError::Unsupported`].
#[derive(Debug)]
pub struct Watcher;

impl Watcher {
    pub fn start(
        _target: WindowTarget,
        _overlay: std::sync::Arc<std::sync::Mutex<Option<isize>>>,
        _wake: WakeFn,
    ) -> Result<Self, WatchError> {
        Err(WatchError::Unsupported("only the Win32 backend exists so far"))
    }

    pub const fn drain(&mut self) -> Vec<GameWindowEvents> {
        Vec::new()
    }

    pub const fn drain_mouse(&mut self) -> Vec<MouseEvent> {
        Vec::new()
    }

    pub const fn drain_keys(&mut self) -> Vec<KeyEvent> {
        Vec::new()
    }

    pub const fn set_mouse_moves(&self, _enabled: bool) {}

    /// Nothing to arm: without a keyboard hook the quick-math bar cannot swallow the game's
    /// keys, so it takes the focus directly on these platforms instead (issue #6).
    ///
    /// Deliberately not a `const fn` like the other stubs: the Windows `Watcher` stores into an
    /// `AtomicBool`, which is not `const`, and the shell's `arm_capture` must keep one shape.
    #[expect(
        clippy::missing_const_for_fn,
        reason = "the Windows `Watcher::set_capture_typing` it stands in for stores into an `AtomicBool`"
    )]
    pub fn set_capture_typing(&self, _armed: bool) {}

    pub const fn hwnd(&self) -> Option<isize> {
        None
    }
}

pub const fn place_overlay(_hwnd: isize, _bounds: Bounds) -> bool {
    false
}

pub const fn configure_overlay(_hwnd: isize) {}

pub const fn focus_window(_hwnd: isize) -> bool {
    false
}

/// Nothing to type into: no hook swallowed any key here (see
/// [`Watcher::set_capture_typing`]).
pub const fn retype(_keys: &[CapturedKey]) {}

pub const fn dpi_scale(_hwnd: isize) -> f64 {
    1.0
}
