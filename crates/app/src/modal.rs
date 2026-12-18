//! Work that runs a modal message loop, queued for [`message_loop`].
//! Also the paths handed to the window: [`send_path`] and dropped files.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use lightimage_core::format::KNOWN_EXTENSIONS;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    DragFinish, DragQueryFileW, FOS_FORCEFILESYSTEM, FileOpenDialog, HDROP, IFileOpenDialog,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, SendMessageW, TranslateMessage, WM_APP, WM_COPYDATA,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::runner::Runner;
use crate::shell;

/// Posted after queuing a [`Deferred`], to wake the message loop for it.
pub(crate) const WM_APP_DEFERRED: u32 = WM_APP + 2;
/// `COPYDATASTRUCT::dwData` of a `WM_COPYDATA` whose data is a path to open, in UTF-16.
const COPYDATA_OPEN: usize = 1;

/// Work the message loop runs between messages, outside the handler.
pub(crate) enum Deferred {
    /// Show the Open dialog.
    OpenDialog,
    /// Open File Explorer with this file selected.
    ShowInExplorer(PathBuf),
}

/// The work queued for the message loop, shared with the runner.
pub(crate) type DeferredQueue = Rc<RefCell<VecDeque<Deferred>>>;

impl Runner {
    /// A `WM_COPYDATA`: opens the path in one from [`send_path`].
    pub(crate) fn copy_data(&mut self, l: LPARAM) -> Option<LRESULT> {
        // SAFETY: lParam points to a COPYDATASTRUCT, valid while this message is
        // handled. See https://learn.microsoft.com/windows/win32/dataxchg/wm-copydata
        let data = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
        // Anything else isn't ours: the default handling returns FALSE.
        // Any process may send one, so a null lpData is possible.
        if data.dwData != COPYDATA_OPEN || data.lpData.is_null() {
            return None;
        }
        // SAFETY: with COPYDATA_OPEN, lpData is non-null and holds cbData bytes of
        // UTF-16 (from `send_path`), read-only and valid for this message.
        let wide = unsafe {
            std::slice::from_raw_parts(
                data.lpData.cast_const().cast::<u16>(),
                data.cbData as usize / 2,
            )
        };
        self.open(&PathBuf::from(OsString::from_wide(wide)));
        Some(LRESULT(1))
    }
}

/// Runs the message loop until the window closes.
///
/// [`Deferred`] work runs here rather than in the runner, after each message: the
/// modal loop of the Open dialog must reach the runner (decode results, paints, ticks)
/// while it runs, and messages that arrive while the runner is handling one get only
/// the default handling.
pub(crate) fn message_loop(hwnd: HWND, deferred: &DeferredQueue) {
    let mut msg = MSG::default();
    // SAFETY: `msg` is a valid, writable MSG for the duration of each call.
    // GetMessageW returns -1 only for an invalid window handle or message pointer,
    // and we pass neither, so `> 0` ends the loop exactly on WM_QUIT.
    while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
        // WM_APP_DEFERRED only wakes the loop for the work below.
        if msg.message != WM_APP_DEFERRED {
            // SAFETY: `msg` was just filled in by GetMessageW.
            unsafe {
                _ = TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
        // Taken one at a time: running one can dispatch messages that queue more.
        loop {
            let Some(work) = deferred.borrow_mut().pop_front() else {
                break;
            };
            run_deferred(hwnd, work);
        }
    }
}

/// Runs `work` for the window `hwnd`, outside its handler.
fn run_deferred(hwnd: HWND, work: Deferred) {
    match work {
        Deferred::OpenDialog => {
            if let Some(path) = pick_image(hwnd) {
                send_path(hwnd, &path);
            }
        }
        // Explorer shows its own errors where it can; nothing else to tell the user.
        Deferred::ShowInExplorer(path) => _ = shell::show_in_explorer(&path),
    }
}

/// Has the window `hwnd`, ours or a running instance's, open the absolute `path`,
/// with a `WM_COPYDATA`. Returns once it has.
pub(crate) fn send_path(hwnd: HWND, path: &Path) {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let data = COPYDATASTRUCT {
        dwData: COPYDATA_OPEN,
        cbData: u32::try_from(wide.len() * 2).expect("a path is far below 4 GiB"),
        lpData: wide.as_ptr().cast_mut().cast(),
    };
    // SAFETY: `data` and `wide` outlive the call, which returns only once the window
    // has handled the message; it only reads them. No sender window: wParam is 0.
    unsafe {
        SendMessageW(
            hwnd,
            WM_COPYDATA,
            None,
            Some(LPARAM(&raw const data as isize)),
        )
    };
}

/// Shows the Open dialog over `hwnd`, filtered to the known image extensions. The chosen
/// file, or `None` when the user cancels (or the dialog fails).
fn pick_image(hwnd: HWND) -> Option<PathBuf> {
    let spec = KNOWN_EXTENSIONS
        .iter()
        .map(|ext| format!("*.{ext}"))
        .collect::<Vec<_>>()
        .join(";");
    let spec = HSTRING::from(spec);
    // SAFETY: COM is initialized apartment-threaded on this, the UI thread. `spec`
    // outlives the dialog. The returned name is ours to free with CoTaskMemFree.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog
            .SetOptions(dialog.GetOptions().ok()? | FOS_FORCEFILESYSTEM)
            .ok()?;
        dialog
            .SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("Images"),
                pszSpec: PCWSTR(spec.as_ptr()),
            }])
            .ok()?;
        dialog.Show(Some(hwnd)).ok()?;
        let name = dialog
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0.cast_const().cast()));
        Some(path)
    }
}

/// The first file of a `WM_DROPFILES` drop, which is then finished.
pub(crate) fn dropped_file(hdrop: HDROP) -> PathBuf {
    // SAFETY: `hdrop` is the live handle from WM_DROPFILES, which always names at least
    // one file. The buffer has room for the name and its terminator. DragFinish frees
    // the handle after its last use.
    unsafe {
        let len = DragQueryFileW(hdrop, 0, None);
        let mut name = vec![0; len as usize + 1];
        let copied = DragQueryFileW(hdrop, 0, Some(&mut name));
        DragFinish(hdrop);
        PathBuf::from(OsString::from_wide(&name[..copied as usize]))
    }
}
