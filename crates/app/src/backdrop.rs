//! Mica backdrop and dark frame for the main window.

use windows::Win32::Foundation::{HWND, TRUE};
use windows::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWINDOWATTRIBUTE, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::core::Result;

use crate::size_of_u32;

/// Gives `hwnd` a dark frame and a Mica backdrop behind the whole window.
///
/// # Errors
///
/// Returns the DWM error if any attribute can't be set.
pub(crate) fn apply_backdrop(hwnd: HWND) -> Result<()> {
    set_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &TRUE)?;
    set_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_MAINWINDOW)?;
    let sheet = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    // SAFETY: `sheet` is a valid MARGINS that outlives the call.
    unsafe { DwmExtendFrameIntoClientArea(hwnd, &raw const sheet) }
}

fn set_attribute<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) -> Result<()> {
    // SAFETY: `value` points to a live `T` of exactly the size passed, which is the
    // type the attribute expects (BOOL, DWM_SYSTEMBACKDROP_TYPE).
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            std::ptr::from_ref(value).cast(),
            size_of_u32::<T>(),
        )
    }
}
