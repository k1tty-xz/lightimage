//! lightimage: a minimal image viewer for Windows 11.
#![cfg(windows)]

mod backdrop;
mod decode_worker;
mod folder_scan;
mod input;
mod modal;
mod playback;
mod pointer;
mod render;
mod runner;
pub mod settings;
pub mod shell;
pub mod wic;
mod window;

pub use crate::decode_worker::{clipboard_image, decode_file, read_info};

use std::path::Path;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx,
};
use windows::Win32::System::Threading::{
    CreateMutexW, INFINITE, ReleaseMutex, WaitForSingleObject,
};
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, FindWindowW, IsIconic, MSG, PM_REMOVE, PeekMessageW, SW_RESTORE,
    SetForegroundWindow, ShowWindow, WM_QUIT,
};
use windows::core::w;

use crate::backdrop::apply_backdrop;
use crate::modal::{DeferredQueue, send_path};
use crate::render::Renderer;
use crate::runner::Runner;
use crate::window::{CLASS_NAME, Window};

/// Size of a Win32 struct as the `u32` that `cbSize` fields and attribute APIs expect.
#[expect(
    clippy::cast_possible_truncation,
    reason = "Win32 structs are far smaller than 4 GiB"
)]
pub(crate) const fn size_of_u32<T>() -> u32 {
    size_of::<T>() as u32
}

/// Creates the main window and runs the message loop until it closes. If lightimage
/// is already running, hands the file to its window instead and returns.
///
/// # Errors
///
/// Returns the Win32 or graphics error if the window, its backdrop or the renderer
/// can't be created.
pub fn run() -> windows::core::Result<()> {
    // Absolute here: the running instance's current directory may differ.
    let path = std::env::args_os()
        .nth(1)
        .and_then(|path| std::path::absolute(path).ok());

    // Whoever owns the mutex is starting up; it is released once the window can take
    // a file. A launch right behind the first (Explorer opens a multi-selection as
    // one launch per file) waits for that, so it finds the window.
    // SAFETY: the name is a static wide string. The handle is never closed: it
    // marks the running instance until the process exits.
    let mutex = unsafe { CreateMutexW(None, true, w!("Local\\lightimage-single-instance")) }?;
    // SAFETY: GetLastError reads this thread's last error, set by CreateMutexW.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: our own mutex handle. A first instance that exits without releasing
        // abandons it, which also ends the wait.
        unsafe { WaitForSingleObject(mutex, INFINITE) };
        // SAFETY: the class name is a static wide string.
        if let Ok(hwnd) = unsafe { FindWindowW(CLASS_NAME, None) } {
            hand_over(hwnd, path.as_deref());
            return Ok(());
        }
        // The other instance closed meanwhile: this one takes over.
    }

    let started = start(path.as_deref());
    // Released on failure too, before main shows the error: a launch waiting for it
    // would otherwise hang until that box is closed.
    // SAFETY: this thread owns the mutex, from creating or waiting for it.
    let released = unsafe { ReleaseMutex(mutex) };
    // The startup error comes first: it is the one that explains.
    let (hwnd, deferred) = started?;
    released?;
    modal::message_loop(hwnd, &deferred);
    Ok(())
}

/// Creates and shows the window, opening `path` if given, ready for the message loop.
fn start(path: Option<&Path>) -> windows::core::Result<(HWND, DeferredQueue)> {
    // SAFETY: initializes COM for the UI thread, once, before any COM call. The Open
    // dialog needs an apartment-threaded UI thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
    let placement = settings::load_placement();
    let window = Window::create("lightimage", placement.as_ref())?;
    let hwnd = window.hwnd();
    // Without a handler the window would sit there taking launches' paths for nothing.
    let renderer = apply_backdrop(hwnd)
        .and_then(|()| Renderer::new(hwnd, window.client_size()))
        .inspect_err(|_| {
            // SAFETY: our own window, created above on this thread.
            _ = unsafe { DestroyWindow(hwnd) };
            // Destroying the main window queued WM_QUIT; drop it so main's error box stays up.
            // SAFETY: removes a message from this thread's own queue; the MSG is a valid
            // out-parameter.
            _ = unsafe { PeekMessageW(&mut MSG::default(), None, WM_QUIT, WM_QUIT, PM_REMOVE) };
        })?;
    // SAFETY: our own live window; files dropped on it arrive as WM_DROPFILES.
    unsafe { DragAcceptFiles(hwnd, true) };
    let mut runner = Runner::new(window, renderer);
    if let Some(path) = path {
        runner.open(path);
    }
    let deferred = runner.deferred_queue();
    window::set_handler(hwnd, Box::new(runner));
    window::show(hwnd, placement.as_ref());
    Ok((hwnd, deferred))
}

/// Opens `path` (if any) in the running instance's window `hwnd` and brings it to the
/// front.
fn hand_over(hwnd: HWND, path: Option<&Path>) {
    if let Some(path) = path {
        send_path(hwnd, path);
    }
    // This process may set the foreground window: Explorer, the foreground process,
    // started it, or the user's last input went to it. So it does that itself, and
    // no AllowSetForegroundWindow is needed. A minimized window must be restored too.
    // SAFETY: plain calls on another process's top-level window; if it is gone by
    // now they fail and do nothing.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            _ = ShowWindow(hwnd, SW_RESTORE);
        }
        _ = SetForegroundWindow(hwnd);
    }
}
