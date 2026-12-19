//! The main window: a Win32 window whose client area covers the caption, with a
//! thin title bar whose title the app draws and whose caption it
//! hit-tests here.
//!
//! `WM_NCCALCSIZE` removes the standard caption and the top frame but keeps the
//! invisible left, right and bottom resize borders as non-client area, so the
//! system still resizes from those. The frame is extended into the whole client
//! area (see `backdrop`), so DWM draws the minimize, maximize and close buttons
//! there and hit-tests them through `DwmDefWindowProc`, which the window procedure
//! calls first. That also gives Windows 11 snap layouts on the maximize button.
//! The top resize edge and the caption are reported by [`hit_test_at`].
//!
//! Fullscreen swaps `WS_OVERLAPPEDWINDOW` for `WS_POPUP` and covers the monitor
//! (Raymond Chen, "How do I switch a window between normal and fullscreen?"). Then
//! the whole window is client area, with no title bar, caption or resize edges.

use std::cell::{Cell, RefCell};

use lightimage_core::geometry::{PixelSize, Size};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmDefWindowProc;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromRect, MonitorFromWindow, ScreenToClient,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, GetDpiForWindow, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETSTATE, ABS_AUTOHIDE,
    APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, GWL_STYLE, GWLP_USERDATA, GetClientRect,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowPlacement, HICON, HTCAPTION, HTCLIENT, HTTOP,
    HTTOPLEFT, HTTOPRIGHT, HWND_TOP, IDC_ARROW, IMAGE_ICON, IsZoomed, LR_DEFAULTCOLOR, LoadCursorW,
    LoadIconW, LoadImageW, PostQuitMessage, RegisterClassExW, SM_CXFRAME, SM_CXPADDEDBORDER,
    SM_CXSMICON, SM_CYFRAME, SM_CYSMICON, SW_SHOWDEFAULT, SW_SHOWMAXIMIZED, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW,
    SetWindowPlacement, SetWindowPos, ShowWindow, WINDOWPLACEMENT, WM_DESTROY, WM_DPICHANGED,
    WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WNDCLASSEXW, WS_EX_NOREDIRECTIONBITMAP, WS_MAXIMIZE,
    WS_OVERLAPPEDWINDOW, WS_POPUP,
};
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

use crate::size_of_u32;

/// Title bar height in DIPs.
const TITLE_BAR_DIP: u32 = 32;
/// Top resize band in DIPs, when not maximized.
const RESIZE_BORDER_DIP: u32 = 8;
/// Initial client width in DIPs.
const INITIAL_WIDTH_DIP: u32 = 1200;
/// Initial client height in DIPs.
const INITIAL_HEIGHT_DIP: u32 = 800;
/// The DPI of 100 % scale, at which a DIP is a pixel.
pub(crate) const DEFAULT_DPI: u32 = 96;

/// The main window's class, by which a second launch finds the running instance.
pub(crate) const CLASS_NAME: PCWSTR = w!("lightimage.main");

/// Resource ID 1 of `app.rc`, as the integer-in-pointer `MAKEINTRESOURCE` form.
const ICON_RESOURCE: PCWSTR = PCWSTR(1 as _);

/// Receives every message sent to the window before the default handling.
pub(crate) trait WindowHandler {
    /// Handles `msg`. Return `Some` to consume it, or `None` for the default handling.
    ///
    /// A message that arrives while `on_message` is already running (sent
    /// synchronously from inside it) gets the default handling only.
    fn on_message(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT>;
}

/// The handler slot stored in `GWLP_USERDATA`, owned by the window and freed on `WM_NCDESTROY`.
type Slot = RefCell<Option<Box<dyn WindowHandler>>>;

/// The main window. DPI, size and state (fullscreen included) are read from the
/// window when asked, so they are never stale after a DPI change or resize.
pub(crate) struct Window {
    hwnd: HWND,
    /// The placement saved on entering fullscreen, restored on leaving it.
    restore: Cell<WINDOWPLACEMENT>,
}

impl Window {
    /// Creates the (hidden) main window: at the normal position of `placement` if there
    /// is one, so it starts at that monitor's DPI and [`show`] only moves it a little,
    /// otherwise 1200 × 800 DIP, centered on the primary monitor's work area. If it will
    /// be shown maximized it has that size at once, so the first decode is the right one.
    ///
    /// # Errors
    ///
    /// Returns the Win32 error if the class or window can't be created.
    pub(crate) fn create(title: &str, placement: Option<&WINDOWPLACEMENT>) -> Result<Self> {
        // SAFETY: GetModuleHandleW(None) returns this program's module, which lives for
        // the whole process. The class struct and its strings are valid for the call.
        let instance = unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let class = WNDCLASSEXW {
                cbSize: size_of_u32::<WNDCLASSEXW>(),
                // Double-clicks in the image area toggle fit and 100%.
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                // Resource 1 of app.rc: the big icon, and the small one at its own size.
                hIcon: LoadIconW(Some(instance), ICON_RESOURCE)?,
                hIconSm: small_icon(instance)?,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS_NAME,
                // No background brush: nothing is painted before the renderer.
                ..Default::default()
            };
            if RegisterClassExW(&raw const class) == 0 {
                return Err(Error::from_thread());
            }
            instance
        };

        let (x, y, width, height) = match placement {
            Some(p) => {
                let r = workspace_to_screen(p.rcNormalPosition);
                (r.left, r.top, r.right - r.left, r.bottom - r.top)
            }
            None => initial_rect()?,
        };

        let mut style = WS_OVERLAPPEDWINDOW;
        if placement.is_some_and(|p| p.showCmd == SW_SHOWMAXIMIZED.0.cast_unsigned()) {
            style |= WS_MAXIMIZE;
        }
        // SAFETY: the class was registered above with `wndproc`; all pointers are valid
        // for the call. The slot is handed to the window, which frees it on WM_NCDESTROY.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                CLASS_NAME,
                &HSTRING::from(title),
                style,
                x,
                y,
                width,
                height,
                None,
                None,
                Some(instance),
                None,
            )?;
            let slot: Box<Slot> = Box::new(RefCell::new(None));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(slot) as isize);
            Ok(Self {
                hwnd,
                restore: Cell::new(WINDOWPLACEMENT::default()),
            })
        }
    }

    /// The window handle.
    #[must_use]
    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// The window's current DPI (96 at 100% scale).
    #[must_use]
    pub(crate) fn dpi(&self) -> u32 {
        // SAFETY: `hwnd` is this window.
        unsafe { GetDpiForWindow(self.hwnd) }
    }

    /// The client area size in physical pixels, title bar included.
    #[must_use]
    pub(crate) fn client_size(&self) -> PixelSize {
        client_size(self.hwnd)
    }

    /// The title bar height in physical pixels: 32 DIP at the window's DPI plus what
    /// [`Window::hidden_top`] takes, or 0 in fullscreen, which has no title bar.
    #[must_use]
    pub(crate) fn title_bar_height(&self) -> u32 {
        title_bar_height_at(self.dpi(), is_maximized(self.hwnd), self.is_fullscreen())
    }

    /// How much of the title bar is above the screen, in physical pixels.
    #[must_use]
    pub(crate) fn hidden_top(&self) -> u32 {
        hidden_top_at(self.dpi(), is_maximized(self.hwnd))
    }

    /// The image area below the title bar (the whole client in fullscreen), in
    /// physical pixels.
    #[must_use]
    pub(crate) fn image_area(&self) -> Size {
        image_area_at(self.client_size(), self.title_bar_height())
    }

    /// Whether the window is fullscreen.
    #[must_use]
    pub(crate) fn is_fullscreen(&self) -> bool {
        is_fullscreen(self.hwnd)
    }

    /// Enters fullscreen on the window's monitor, or leaves it for exactly the size,
    /// position and maximized state it had before. The viewer only asks for the
    /// other state.
    pub(crate) fn set_fullscreen(&self, on: bool) {
        let style = style(self.hwnd);
        if on {
            self.restore.set(self.current_placement());
            let monitor = monitor_rect(self.hwnd);
            // WS_MAXIMIZE goes too: the saved placement says maximized, and restoring it
            // onto a window still marked maximized would not move it back.
            let popup = (style & !(WS_OVERLAPPEDWINDOW.0 | WS_MAXIMIZE.0)) | WS_POPUP.0;
            // SAFETY: restyling and moving our own window. WS_VISIBLE is kept;
            // SWP_FRAMECHANGED applies the new style.
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, to_style(popup));
                _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOP),
                    monitor.left,
                    monitor.top,
                    monitor.right - monitor.left,
                    monitor.bottom - monitor.top,
                    SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                );
            }
        } else {
            let placement = self.restore.get();
            // SAFETY: restyling and placing our own window with the placement saved on
            // entering, whose length is set. The final SetWindowPos applies the style.
            unsafe {
                SetWindowLongPtrW(
                    self.hwnd,
                    GWL_STYLE,
                    to_style((style & !WS_POPUP.0) | WS_OVERLAPPEDWINDOW.0),
                );
                _ = SetWindowPlacement(self.hwnd, &raw const placement);
                _ = SetWindowPos(
                    self.hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                );
            }
        }
    }

    /// The placement to remember for the window: the current one, or while fullscreen
    /// the one saved on entering it.
    #[must_use]
    pub(crate) fn restore_placement(&self) -> WINDOWPLACEMENT {
        if self.is_fullscreen() {
            return self.restore.get();
        }
        self.current_placement()
    }

    /// The window's placement right now.
    fn current_placement(&self) -> WINDOWPLACEMENT {
        let mut placement = WINDOWPLACEMENT {
            length: size_of_u32::<WINDOWPLACEMENT>(),
            ..Default::default()
        };
        // SAFETY: `placement` is a valid out pointer with its length set; it only fails
        // for an invalid handle, and we pass our own live window.
        _ = unsafe { GetWindowPlacement(self.hwnd, &raw mut placement) };
        placement
    }
}

/// The icon at the small-icon size (title bar, taskbar), which `LoadIconW` can't give.
///
/// # Errors
///
/// Returns the Win32 error if the resource can't be loaded.
fn small_icon(instance: HINSTANCE) -> Result<HICON> {
    // SAFETY: ICON_RESOURCE names an icon in this module; the call has no other inputs.
    let handle = unsafe {
        LoadImageW(
            Some(instance),
            ICON_RESOURCE,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        )?
    };
    Ok(HICON(handle.0))
}

/// The title bar height in physical pixels at `dpi`: none in fullscreen.
fn title_bar_height_at(dpi: u32, maximized: bool, fullscreen: bool) -> u32 {
    if fullscreen {
        0
    } else {
        scale(TITLE_BAR_DIP, dpi) + hidden_top_at(dpi, maximized)
    }
}

/// How much of the client area is above the screen: a maximized window hangs off the
/// monitor by its frame. The system draws its buttons below that, at their full height.
fn hidden_top_at(dpi: u32, maximized: bool) -> u32 {
    if maximized {
        frame_thickness(dpi).1.unsigned_abs()
    } else {
        0
    }
}

/// The image area of a `client`-sized client area: all of it below the title bar.
#[must_use]
pub(crate) fn image_area_at(client: PixelSize, title_bar: u32) -> Size {
    Size {
        w: client.w as f32,
        h: client.h.saturating_sub(title_bar) as f32,
    }
}

/// Sets the handler that receives the messages of the main window `hwnd`, replacing
/// any previous one. A free function, as the handler usually owns the [`Window`].
///
/// # Panics
///
/// If called from inside [`WindowHandler::on_message`].
pub(crate) fn set_handler(hwnd: HWND, handler: Box<dyn WindowHandler>) {
    if let Some(slot) = slot(hwnd) {
        slot.replace(Some(handler));
    }
}

/// Shows the window where `placement` says, or if there is none as the program was asked
/// to start (normal, minimized, maximized). `SetWindowPlacement` moves a window that
/// would be completely off the screen (its monitor gone, say) back onto it.
/// See <https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setwindowplacement>.
pub(crate) fn show(hwnd: HWND, placement: Option<&WINDOWPLACEMENT>) {
    if let Some(placement) = placement {
        // SAFETY: `hwnd` is our window and `placement` a live struct with its length
        // set. If it fails the window just isn't shown yet.
        _ = unsafe { SetWindowPlacement(hwnd, placement) };
    } else {
        // SAFETY: `hwnd` is our window. The return value is the previous visibility.
        _ = unsafe { ShowWindow(hwnd, SW_SHOWDEFAULT) };
    }
}

/// Hit-tests a client point against the title bar, where `DwmDefWindowProc`
/// did not find a caption button.
///
/// As in native Windows 11 windows, the top resize band (8 DIP, only when not
/// maximized, where the system top frame was removed) comes first, then the caption,
/// then the client area. Fullscreen has no title bar: all is client.
#[must_use]
pub(crate) fn hit_test_at(
    pt: POINT,
    client: PixelSize,
    dpi: u32,
    maximized: bool,
    fullscreen: bool,
) -> u32 {
    if fullscreen {
        return HTCLIENT;
    }
    let (x, y) = (i64::from(pt.x), i64::from(pt.y));
    let width = i64::from(client.w);
    let title = i64::from(title_bar_height_at(dpi, maximized, fullscreen));
    let border = i64::from(scale(RESIZE_BORDER_DIP, dpi));

    if !maximized && y < border {
        return if x < border {
            HTTOPLEFT
        } else if x >= width - border {
            HTTOPRIGHT
        } else {
            HTTOP
        };
    }
    if y < title { HTCAPTION } else { HTCLIENT }
}

/// `dip` scaled to `dpi`, rounded to the nearest pixel.
pub(crate) fn scale(dip: u32, dpi: u32) -> u32 {
    (dip * dpi + DEFAULT_DPI / 2) / DEFAULT_DPI
}

/// The first-run window rect (x, y, width, height): 1200 × 800 DIP of client area,
/// centered on the primary monitor's work area.
fn initial_rect() -> Result<(i32, i32, i32, i32)> {
    let mut dpi = 0;
    let mut dpi_y = 0;
    // SAFETY: MonitorFromPoint with MONITOR_DEFAULTTOPRIMARY always returns a valid
    // monitor; `dpi` and `dpi_y` are valid out pointers.
    let monitor = unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi, &raw mut dpi_y)?;
        monitor
    };
    // The primary monitor, so it can't fail.
    let info = monitor_info(monitor);
    // The window rect adds the side and bottom resize borders kept by WM_NCCALCSIZE.
    let (frame_x, frame_y) = frame_thickness(dpi);
    // Clamped to the work area so the title bar always starts on screen.
    let work = info.rcWork;
    let width = (to_i32(scale(INITIAL_WIDTH_DIP, dpi)) + 2 * frame_x).min(work.right - work.left);
    let height = (to_i32(scale(INITIAL_HEIGHT_DIP, dpi)) + frame_y).min(work.bottom - work.top);
    let x = work.left + (work.right - work.left - width) / 2;
    let y = work.top + (work.bottom - work.top - height) / 2;
    Ok((x, y, width, height))
}

/// `rect` from workspace coordinates, in which a window's saved normal position is
/// (WINDOWPLACEMENT, Remarks), to screen coordinates: they differ by how far the
/// monitor's work area starts from the monitor's own corner (a taskbar at the top or
/// left).
fn workspace_to_screen(rect: RECT) -> RECT {
    // SAFETY: `rect` is a valid pointer; MONITOR_DEFAULTTONEAREST always yields a monitor.
    let monitor = unsafe { MonitorFromRect(&raw const rect, MONITOR_DEFAULTTONEAREST) };
    let info = monitor_info(monitor);
    let dx = info.rcWork.left - info.rcMonitor.left;
    let dy = info.rcWork.top - info.rcMonitor.top;
    RECT {
        left: rect.left + dx,
        top: rect.top + dy,
        right: rect.right + dx,
        bottom: rect.bottom + dy,
    }
}

/// The rect of the monitor `hwnd` is on, all of it, as fullscreen covers.
fn monitor_rect(hwnd: HWND) -> RECT {
    // SAFETY: MONITOR_DEFAULTTONEAREST always yields a monitor.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    monitor_info(monitor).rcMonitor
}

/// The geometry of `monitor`. If the query fails, which it only does for an invalid
/// handle, every rect is empty.
fn monitor_info(monitor: HMONITOR) -> MONITORINFO {
    let mut info = MONITORINFO {
        cbSize: size_of_u32::<MONITORINFO>(),
        ..Default::default()
    };
    // SAFETY: `info` is a valid out pointer with its size set.
    _ = unsafe { GetMonitorInfoW(monitor, &raw mut info) };
    info
}

/// A window size in pixels as the signed value Win32 takes.
#[expect(
    clippy::cast_possible_wrap,
    reason = "window sizes are far below `i32::MAX`"
)]
fn to_i32(px: u32) -> i32 {
    px as i32
}

/// The sizing frame thickness (horizontal, vertical) at `dpi`, as the system computes it.
fn frame_thickness(dpi: u32) -> (i32, i32) {
    // SAFETY: GetSystemMetricsForDpi only reads system metrics.
    unsafe {
        let padding = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (
            GetSystemMetricsForDpi(SM_CXFRAME, dpi) + padding,
            GetSystemMetricsForDpi(SM_CYFRAME, dpi) + padding,
        )
    }
}

/// Pulls the maximized client rect, which covers its monitor, in by a pixel on each
/// edge of that monitor where an auto-hide taskbar sits. A window covering the whole
/// monitor counts as full screen, and the taskbar then won't come up at that edge.
fn leave_auto_hide_gap(client: &mut RECT) {
    let mut bar = APPBARDATA {
        cbSize: size_of_u32::<APPBARDATA>(),
        ..Default::default()
    };
    // SAFETY: `bar` is a valid APPBARDATA with cbSize set, all ABM_GETSTATE reads.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &raw mut bar) };
    if state & ABS_AUTOHIDE as usize == 0 {
        return;
    }
    // SAFETY: `client` is a valid reference; MONITOR_DEFAULTTONEAREST always yields a
    // monitor.
    let monitor = unsafe { MonitorFromRect(client, MONITOR_DEFAULTTONEAREST) };
    bar.rc = monitor_info(monitor).rcMonitor;
    for edge in [ABE_LEFT, ABE_TOP, ABE_RIGHT, ABE_BOTTOM] {
        bar.uEdge = edge;
        // SAFETY: `bar` has the cbSize, uEdge and rc that ABM_GETAUTOHIDEBAREX reads.
        // It returns the auto-hide bar's window on that edge of that monitor, or 0.
        if unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &raw mut bar) } != 0 {
            match edge {
                ABE_LEFT => client.left += 1,
                ABE_TOP => client.top += 1,
                ABE_RIGHT => client.right -= 1,
                _ => client.bottom -= 1,
            }
        }
    }
}

/// The window style bits, `GWL_STYLE`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "styles are 32 bits"
)]
fn style(hwnd: HWND) -> u32 {
    // SAFETY: GetWindowLongPtrW only reads the window's style.
    unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 }
}

/// Style bits as `SetWindowLongPtrW` takes them.
#[expect(
    clippy::cast_possible_wrap,
    reason = "lossless on 64-bit Windows, our only target"
)]
fn to_style(bits: u32) -> isize {
    bits as isize
}

/// Fullscreen is the only time the window has the `WS_POPUP` style.
fn is_fullscreen(hwnd: HWND) -> bool {
    style(hwnd) & WS_POPUP.0 != 0
}

fn is_maximized(hwnd: HWND) -> bool {
    // SAFETY: IsZoomed only reads the window state.
    unsafe { IsZoomed(hwnd) }.as_bool()
}

fn client_size(hwnd: HWND) -> PixelSize {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out pointer. GetClientRect only fails for an invalid
    // handle, and we only pass our own live window.
    _ = unsafe { GetClientRect(hwnd, &raw mut rect) };
    // The client rect starts at (0, 0), so right and bottom are the non-negative size.
    PixelSize {
        w: rect.right.unsigned_abs(),
        h: rect.bottom.unsigned_abs(),
    }
}

/// The handler slot of `hwnd`, or `None` before it is set up or after `WM_NCDESTROY`.
fn slot<'a>(hwnd: HWND) -> Option<&'a Slot> {
    // SAFETY: GWLP_USERDATA is 0 or the slot leaked in `Window::create`, which stays
    // alive until WM_NCDESTROY resets it to 0 and frees it. All of this happens on the
    // window's thread, so the reference can't outlive the slot while it is used.
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Slot).as_ref() }
}

/// The point packed in a mouse message's `lParam` (`GET_X_LPARAM` / `GET_Y_LPARAM`):
/// screen coordinates for non-client messages, client coordinates for client ones.
#[expect(
    clippy::cast_possible_truncation,
    reason = "taking the signed low and high words is the point"
)]
pub(crate) fn point_from_lparam(l: LPARAM) -> POINT {
    POINT {
        x: i32::from(l.0 as i16),
        y: i32::from((l.0 >> 16) as i16),
    }
}

/// The low word of a message parameter.
#[expect(
    clippy::cast_possible_truncation,
    reason = "taking the low word is the point"
)]
pub(crate) fn low_word(x: usize) -> u16 {
    x as u16
}

/// The high word (bits 16 to 31) of a message parameter.
pub(crate) fn high_word(x: usize) -> u16 {
    low_word(x >> 16)
}

/// An `HT*` code as a window procedure result.
#[expect(clippy::cast_possible_wrap, reason = "HT* codes are below 32")]
fn hit_result(ht: u32) -> LRESULT {
    LRESULT(ht as isize)
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // DWM draws the caption buttons in the extended frame, and hit-tests and tracks
    // them when it sees the messages first, `WM_NCMOUSELEAVE` included.
    // See https://learn.microsoft.com/windows/win32/dwm/customframe
    let mut dwm = LRESULT(0);
    // SAFETY: forwards the system's own message to DWM for our live window, with a
    // valid out pointer for the result.
    if unsafe { DwmDefWindowProc(hwnd, msg, w, l, &raw mut dwm) }.as_bool() {
        return dwm;
    }
    if let Some(slot) = slot(hwnd)
        && let Ok(mut handler) = slot.try_borrow_mut()
        && let Some(handler) = handler.as_mut()
        && let Some(result) = handler.on_message(msg, w, l)
    {
        return result;
    }
    // SAFETY: called from the window procedure with the arguments the system passed.
    unsafe { default_handling(hwnd, msg, w, l) }
}

/// The window's own handling, then `DefWindowProcW`.
///
/// # Safety
///
/// Must be called from the window procedure with the system's arguments, so that
/// `l` points to what each message documents.
unsafe fn default_handling(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        // Fullscreen covers the monitor exactly, all of it client.
        WM_NCCALCSIZE if is_fullscreen(hwnd) => LRESULT(0),
        WM_NCCALCSIZE => {
            // SAFETY: lParam points to the proposed window rect, to be turned into the
            // client rect. With wParam TRUE (the usual case) it points to an
            // NCCALCSIZE_PARAMS whose first field, rgrc[0], is that rect; with wParam
            // FALSE (sent while the window is created) it points to the RECT itself.
            // See https://learn.microsoft.com/windows/win32/winmsg/wm-nccalcsize
            let client = unsafe { &mut *(l.0 as *mut RECT) };
            // SAFETY: `hwnd` is the live window being sized.
            let (frame_x, frame_y) = frame_thickness(unsafe { GetDpiForWindow(hwnd) });
            client.left += frame_x;
            client.right -= frame_x;
            client.bottom -= frame_y;
            // A maximized window hangs off the monitor by the frame on every side. The
            // top is left in the client area all the same: with any non-client strip
            // there, DWM stops hit-testing the caption buttons it draws, so they lose
            // their hover, press and snap layouts. The title bar is taller by it instead
            // (`hidden_top_at`).
            if is_maximized(hwnd) {
                leave_auto_hide_gap(client);
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            // SAFETY: forwarding the system's own message.
            let system = unsafe { DefWindowProcW(hwnd, msg, w, l) };
            if system != hit_result(HTCLIENT) {
                // The side and bottom resize borders.
                return system;
            }
            let mut pt = point_from_lparam(l);
            // SAFETY: `pt` is a valid in/out pointer.
            _ = unsafe { ScreenToClient(hwnd, &raw mut pt) };
            // SAFETY: GetDpiForWindow only reads our live window's DPI.
            let dpi = unsafe { GetDpiForWindow(hwnd) };
            hit_result(hit_test_at(
                pt,
                client_size(hwnd),
                dpi,
                is_maximized(hwnd),
                is_fullscreen(hwnd),
            ))
        }
        WM_DPICHANGED => {
            // Fullscreen keeps covering its monitor; the suggested rect would scale the
            // window off it.
            let rect = if is_fullscreen(hwnd) {
                &monitor_rect(hwnd)
            } else {
                // SAFETY: lParam points to the suggested window RECT for the new DPI.
                unsafe { &*(l.0 as *const RECT) }
            };
            // SAFETY: repositioning our own window. Nothing to do if it fails.
            _ = unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: posts WM_QUIT to this thread's queue.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_NCDESTROY => {
            // SAFETY: the last message the window gets. Detach the slot so no later call
            // can reach it, then free it unless the handler is still running further up
            // the stack (it destroyed the window from inside on_message): then it leaks.
            unsafe {
                let raw = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut Slot;
                if !raw.is_null() && (*raw).try_borrow_mut().is_ok() {
                    drop(Box::from_raw(raw));
                }
                DefWindowProcW(hwnd, msg, w, l)
            }
        }
        // SAFETY: forwarding the system's own message.
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENT_96: PixelSize = PixelSize { w: 1200, h: 800 };
    const CLIENT_144: PixelSize = PixelSize { w: 1800, h: 1200 };

    fn at(x: i32, y: i32) -> POINT {
        POINT { x, y }
    }

    /// Hit-tests a window that isn't fullscreen.
    fn hit(pt: POINT, client: PixelSize, dpi: u32, maximized: bool) -> u32 {
        hit_test_at(pt, client, dpi, maximized, false)
    }

    #[test]
    fn maximized_start_has_its_size_before_it_is_shown() {
        let placement = WINDOWPLACEMENT {
            length: size_of_u32::<WINDOWPLACEMENT>(),
            showCmd: SW_SHOWMAXIMIZED.0.cast_unsigned(),
            rcNormalPosition: RECT {
                left: 100,
                top: 100,
                right: 900,
                bottom: 700,
            },
            ..Default::default()
        };
        let window = Window::create("test", Some(&placement)).unwrap();
        let hidden = window.image_area();
        show(window.hwnd, Some(&placement));
        assert_eq!(hidden, window.image_area());
        // The normal position is still the one to restore to.
        assert_eq!(
            window.restore_placement().rcNormalPosition,
            placement.rcNormalPosition
        );
    }

    #[test]
    fn top_right_corner_pixel_is_resize_unless_maximized() {
        assert_eq!(hit(at(1199, 0), CLIENT_96, 96, false), HTTOPRIGHT);
        assert_eq!(hit(at(1199, 0), CLIENT_96, 96, true), HTCAPTION);
    }

    #[test]
    fn center_of_title_bar_is_caption() {
        assert_eq!(hit(at(600, 16), CLIENT_96, 96, false), HTCAPTION);
    }

    #[test]
    fn top_left_is_resize_corner_unless_maximized() {
        assert_eq!(hit(at(2, 2), CLIENT_96, 96, false), HTTOPLEFT);
        assert_eq!(hit(at(2, 2), CLIENT_96, 96, true), HTCAPTION);
    }

    #[test]
    fn top_edge_is_resize_unless_maximized() {
        assert_eq!(hit(at(600, 7), CLIENT_96, 96, false), HTTOP);
        assert_eq!(hit(at(600, 8), CLIENT_96, 96, false), HTCAPTION);
        assert_eq!(hit(at(600, 2), CLIENT_96, 96, true), HTCAPTION);
    }

    #[test]
    fn below_title_bar_is_client() {
        assert_eq!(hit(at(600, 32), CLIENT_96, 96, false), HTCLIENT);
        assert_eq!(hit(at(1199, 32), CLIENT_96, 96, false), HTCLIENT);
    }

    #[test]
    fn fullscreen_hit_test_is_client_everywhere() {
        for (x, y) in [
            (0, 0),
            (2, 2),
            (600, 0),
            (600, 16),
            (1199, 0),
            (1150, 16),
            (1199, 799),
        ] {
            for maximized in [false, true] {
                assert_eq!(
                    hit_test_at(at(x, y), CLIENT_96, 96, maximized, true),
                    HTCLIENT
                );
            }
        }
    }

    #[test]
    fn image_area_full_in_fullscreen() {
        assert_eq!(
            image_area_at(CLIENT_144, title_bar_height_at(144, false, true)),
            Size {
                w: 1800.0,
                h: 1200.0
            }
        );
        // Not fullscreen: the 48 px title bar at 144 DPI is taken off the top.
        assert_eq!(
            image_area_at(CLIENT_144, title_bar_height_at(144, false, false)),
            Size {
                w: 1800.0,
                h: 1152.0
            }
        );
    }

    #[test]
    fn maximized_title_bar_is_as_tall_on_the_screen() {
        for dpi in [96, 120, 144, 192] {
            // The frame is what a maximized window has above the screen.
            let above = frame_thickness(dpi).1;
            assert!(above > 0);
            let bottom = above + to_i32(scale(TITLE_BAR_DIP, dpi));
            let height = title_bar_height_at(dpi, true, false);
            assert_eq!(to_i32(height), bottom, "{dpi} DPI");
            assert_eq!(hit(at(600, bottom - 1), CLIENT_96, dpi, true), HTCAPTION);
            assert_eq!(hit(at(600, bottom), CLIENT_96, dpi, true), HTCLIENT);
        }
    }

    #[test]
    fn title_bar_scales_with_dpi() {
        // At 144 DPI (150%) the resize band is 12 px and the title bar 48 px tall.
        assert_eq!(hit(at(900, 11), CLIENT_144, 144, false), HTTOP);
        assert_eq!(hit(at(900, 12), CLIENT_144, 144, false), HTCAPTION);
        assert_eq!(hit(at(1799, 47), CLIENT_144, 144, false), HTCAPTION);
        assert_eq!(hit(at(1799, 48), CLIENT_144, 144, false), HTCLIENT);
    }
}
