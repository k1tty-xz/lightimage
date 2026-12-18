//! The lightimage executable: runs the viewer, or reports why it could not start.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
    use windows::core::{HSTRING, w};

    match lightimage::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // There is no window to show the error in.
        Err(err) => {
            let text = HSTRING::from(format!("lightimage couldn't start: {err}"));
            // SAFETY: both strings live for the call; the box has no owner window.
            unsafe { MessageBoxW(None, &text, w!("lightimage"), MB_ICONERROR) };
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("lightimage runs on Windows only");
    std::process::exit(1);
}
