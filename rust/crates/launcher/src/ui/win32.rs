//! The Win32 window itself: a title, one line of text and a progress bar.
//!
//! A window's messages must be pumped by the thread that created it, and the flow thread is
//! busy reading the download, so the window lives on a thread of its own. The flow thread
//! keeps a [`Window`], whose handle is [`Send`], and posts a percentage to the window; the
//! window procedure turns that into `PBM_SETPOS`. The close button sets [`cancelled`], which
//! the download sink checks between chunks, so closing the window abandons the update without
//! killing the launcher.

#![expect(unsafe_code, reason = "Win32: a window, a progress bar and a message loop have no safe API")]

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, DEFAULT_GUI_FONT, GetStockObject, GetSysColorBrush};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx, PBM_SETPOS, PROGRESS_CLASSW,
};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRect, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetMessageW, GetSystemMetrics, IDC_ARROW, LoadCursorW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MSG, MessageBoxW,
    PostMessageW, PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW, ShowWindow,
    TranslateMessage, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_SETFONT, WNDCLASSW, WS_CAPTION, WS_CHILD,
    WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, w};

/// The client area: a line of text above the bar, nothing else.
const CLIENT_WIDTH: i32 = 360;
const CLIENT_HEIGHT: i32 = 110;

/// Where the text and the bar sit inside the client area.
const INSET: i32 = 16;
const CONTENT_WIDTH: i32 = 328;
const TEXT_TOP: i32 = 22;
const TEXT_HEIGHT: i32 = 20;
const BAR_TOP: i32 = 54;
const BAR_HEIGHT: i32 = 18;

/// The flow's "move the bar" message: the low half of `WM_APP` is free for a private window.
const WM_APP_PROGRESS: u32 = WM_APP.saturating_add(1);

/// The progress bar's handle. A window procedure cannot carry state between messages, and the
/// launcher has exactly one window, so the bar lives here: null until the window is created.
static BAR: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

/// Set when the user closes the window; [`cancelled`] reports it to the download.
static CANCELLED: AtomicBool = AtomicBool::new(false);

/// The window, as the flow thread holds it: what to post to, and the thread to wait for.
#[derive(Debug)]
pub struct Window {
    viewer: Viewer,
    thread: Option<JoinHandle<()>>,
}

impl Window {
    /// Creates the window and starts its message loop; `None` when it cannot be created, which
    /// must not stop an update.
    pub fn open(text: &str) -> Option<Self> {
        CANCELLED.store(false, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();
        let text = text.to_owned();
        let thread = thread::Builder::new()
            .name("wraex-launcher-progress".to_owned())
            .spawn(move || window_thread(&text, &sender))
            .ok()?;
        let viewer = receiver.recv().ok().flatten();
        if let Some(viewer) = viewer {
            Some(Self { viewer, thread: Some(thread) })
        } else {
            // The thread could not create the window and has already ended.
            _ = thread.join();
            None
        }
    }

    /// Moves the bar to `done` of `total`; a size of 0 keeps it empty, since the release then
    /// announced no size.
    pub fn set(&self, done: u64, total: u64) {
        let percent = if total == 0 { 0 } else { done.saturating_mul(100).checked_div(total).unwrap_or(0).min(100) };
        let percent = usize::try_from(percent).unwrap_or_default();
        // SAFETY: the handle belongs to a window this process created, and `PostMessageW` may
        // be called on it from any thread. A window that is already gone makes it fail.
        _ = unsafe { PostMessageW(Some(self.viewer.0), WM_APP_PROGRESS, WPARAM(percent), LPARAM(0)) };
    }

    /// Closes the window and waits for its thread. `WM_CLOSE` is the path the user's close
    /// button takes too, so the message loop always ends there.
    pub fn close(mut self) {
        // SAFETY: the handle belongs to a window this process created, and `PostMessageW` may
        // be called on it from any thread.
        _ = unsafe { PostMessageW(Some(self.viewer.0), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            _ = thread.join();
        }
    }
}

/// Whether the user closed the window, which cancels the update.
pub fn cancelled() -> bool {
    CANCELLED.load(Ordering::Relaxed)
}

/// Makes the process per-monitor DPI aware, so the window is not blurry on a scaled display.
/// Must run before the first window is created, which is why `main` calls it first.
pub fn prepare() {
    // SAFETY: `SetProcessDpiAwarenessContext` only changes this process's DPI handling, and no
    // window exists yet.
    _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// A blocking error box: the launcher has no other way to say that nothing could be started.
pub fn error(message: &str) {
    let text = HSTRING::from(message);
    // SAFETY: a modal message box with two null-terminated strings, on the launcher's thread.
    _ = unsafe { MessageBoxW(None, &text, w!("Wraex"), MB_ICONERROR | MB_OK | MB_SETFOREGROUND) };
}

/// The window's handle, as the flow thread needs it.
#[derive(Debug, Clone, Copy)]
struct Viewer(HWND);

// SAFETY: a Win32 window handle is a process-wide value, and `PostMessageW` may be called on it
// from any thread of the process. That is the only thing this wrapper is used for.
unsafe impl Send for Viewer {}

/// The window thread: create the window, hand its handle to the flow, then pump messages until
/// the window is destroyed.
fn window_thread(text: &str, sender: &Sender<Option<Viewer>>) {
    let Some(viewer) = create(text) else {
        _ = sender.send(None);
        return;
    };
    if sender.send(Some(viewer)).is_err() {
        return;
    }
    message_loop();
}

/// Creates the window, its text and its bar, centred on the primary screen.
fn create(text: &str) -> Option<Viewer> {
    // SAFETY: a null module name asks for this process's own module; nothing is borrowed.
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.ok()?;
    let controls = INITCOMMONCONTROLSEX {
        dwSize: u32::try_from(size_of::<INITCOMMONCONTROLSEX>()).ok()?,
        dwICC: ICC_PROGRESS_CLASS,
    };
    // SAFETY: `controls` is a live local with the size the call reads.
    _ = unsafe { InitCommonControlsEx(&raw const controls) };

    let class = w!("WraexLauncherProgress");
    let window_class = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        hInstance: instance.into(),
        // SAFETY: `IDC_ARROW` is a stock cursor name; nothing is borrowed.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        // SAFETY: a system colour index returns the brush Windows owns for it.
        hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        lpszClassName: class,
        ..WNDCLASSW::default()
    };
    // SAFETY: `window_class` is a live local whose class name outlives the call.
    if unsafe { RegisterClassW(&raw const window_class) } == 0 {
        return None;
    }

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let mut frame = RECT { left: 0, top: 0, right: CLIENT_WIDTH, bottom: CLIENT_HEIGHT };
    // SAFETY: a live local `RECT` and the style the window is created with.
    unsafe { AdjustWindowRect(&raw mut frame, style, false) }.ok()?;
    let width = frame.right.saturating_sub(frame.left);
    let height = frame.bottom.saturating_sub(frame.top);
    // SAFETY: no arguments; reads the primary screen's width.
    let screen_width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    // SAFETY: no arguments; reads the primary screen's height.
    let screen_height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let x = screen_width.saturating_sub(width).checked_div(2).unwrap_or(0);
    let y = screen_height.saturating_sub(height).checked_div(2).unwrap_or(0);
    // SAFETY: the class is registered above, `instance` is this process's module, and the
    // strings are static literals.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Wraex"),
            style,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
    .ok()?;

    // SAFETY: `DEFAULT_GUI_FONT` is a stock object Windows owns.
    let font = unsafe { GetStockObject(DEFAULT_GUI_FONT) };
    let font = WPARAM(font.0.addr());
    let title = HSTRING::from(text);
    // SAFETY: a static class name, a live `HSTRING` and the window created above.
    let text_window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            &title,
            WS_CHILD | WS_VISIBLE,
            INSET,
            TEXT_TOP,
            CONTENT_WIDTH,
            TEXT_HEIGHT,
            Some(window),
            None,
            Some(instance.into()),
            None,
        )
    }
    .ok()?;
    // SAFETY: the progress bar class was loaded by `InitCommonControlsEx`, and the window
    // created above becomes its parent.
    let bar = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PROGRESS_CLASSW,
            w!(""),
            WS_CHILD | WS_VISIBLE,
            INSET,
            BAR_TOP,
            CONTENT_WIDTH,
            BAR_HEIGHT,
            Some(window),
            None,
            Some(instance.into()),
            None,
        )
    }
    .ok()?;

    BAR.store(bar.0, Ordering::Relaxed);
    // SAFETY: both handles are child windows of `window`, and `font` is the stock font.
    _ = unsafe { SendMessageW(text_window, WM_SETFONT, Some(font), Some(LPARAM(0))) };
    // SAFETY: as above, for the bar.
    _ = unsafe { SendMessageW(bar, WM_SETFONT, Some(font), Some(LPARAM(0))) };
    // SAFETY: `window` is the window created above.
    _ = unsafe { ShowWindow(window, SW_SHOW) };
    Some(Viewer(window))
}

/// The message loop: `GetMessageW` returns 0 for `WM_QUIT` and -1 for an error, and both end
/// the thread.
fn message_loop() {
    let mut message = MSG::default();
    loop {
        // SAFETY: a live local `MSG` that receives the message.
        let result = unsafe { GetMessageW(&raw mut message, None, 0, 0) };
        if result.0 <= 0 {
            break;
        }
        // SAFETY: `message` was filled in by `GetMessageW` above.
        _ = unsafe { TranslateMessage(&raw const message) };
        // SAFETY: as above; `DispatchMessageW` only reads the message.
        _ = unsafe { DispatchMessageW(&raw const message) };
    }
}

/// The window procedure: a percentage moves the bar, a close request sets the cancel flag, and
/// destroying the window ends the loop.
unsafe extern "system" fn wndproc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_APP_PROGRESS => {
            let bar = BAR.load(Ordering::Relaxed);
            if !bar.is_null() {
                // SAFETY: the pointer is the bar this module created, and it lives as long as
                // the window whose messages arrive here.
                _ = unsafe { SendMessageW(HWND(bar), PBM_SETPOS, Some(wparam), Some(LPARAM(0))) };
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            CANCELLED.store(true, Ordering::Relaxed);
            // SAFETY: `window` is the window this procedure belongs to.
            _ = unsafe { DestroyWindow(window) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: no arguments; it posts `WM_QUIT` to this thread's queue.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: the default procedure handles any message with the arguments it was given.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
