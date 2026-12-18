//! One window only: a second launch hands its file to the running window and exits.
#![cfg(windows)]

use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowTextW};
use windows::core::w;

const EXE: &str = env!("CARGO_BIN_EXE_lightimage");
const TIMEOUT: Duration = Duration::from_secs(20);

/// A started lightimage, killed when dropped. Killed, not closed: a close would save
/// its placement over the user's real one.
struct Running(Child);

impl Running {
    fn start(arg: &std::path::Path) -> Self {
        Self(
            Command::new(EXE)
                .arg(arg)
                .spawn()
                .expect("start lightimage"),
        )
    }

    fn exited(&mut self) -> Option<ExitStatus> {
        self.0.try_wait().expect("query the process")
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

/// Calls `f` every 50 ms until it returns `Some`, failing after [`TIMEOUT`].
fn poll<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = f() {
            return value;
        }
        assert!(start.elapsed() < TIMEOUT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn main_window() -> Option<HWND> {
    // SAFETY: the class name is a static, null-terminated wide string.
    unsafe { FindWindowW(w!("lightimage.main"), None) }.ok()
}

fn title(hwnd: HWND) -> String {
    let mut text = [0; 260];
    // SAFETY: `text` is a writable buffer; a window that is gone just yields 0.
    let len = unsafe { GetWindowTextW(hwnd, &mut text) };
    String::from_utf16_lossy(&text[..usize::try_from(len).unwrap_or(0)])
}

#[test]
fn second_launch_hands_over_path() {
    assert!(main_window().is_none(), "close lightimage before this test");
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.png", "b.png"] {
        std::fs::write(dir.path().join(name), b"").unwrap();
    }

    let mut first = Running::start(&dir.path().join("a.png"));
    let hwnd = poll("the first window", || {
        main_window().filter(|&hwnd| title(hwnd) == "a.png")
    });

    let mut second = Running::start(&dir.path().join("b.png"));
    let status = poll("the second launch to exit", || second.exited());
    assert!(status.success(), "{status}");
    poll("b.png in the first window", || {
        (title(hwnd) == "b.png").then_some(())
    });
    assert_eq!(first.exited(), None);
    assert_eq!(main_window(), Some(hwnd));
}
