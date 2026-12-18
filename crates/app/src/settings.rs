//! What the viewer remembers between runs: where its window was.

use std::ffi::c_void;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SW_SHOWNORMAL, WINDOWPLACEMENT, WINDOWPLACEMENT_FLAGS,
    WPF_RESTORETOMAXIMIZED,
};
use windows::core::{HSTRING, w};

use crate::size_of_u32;

/// The key under `HKEY_CURRENT_USER` that holds the settings.
const KEY: &str = r"Software\lightimage";

/// Saves `placement`, as the window should reopen.
pub fn save_placement(placement: &WINDOWPLACEMENT) {
    save_placement_in(KEY, placement);
}

/// The saved placement, if there is one, ready for `SetWindowPlacement`.
#[must_use]
pub fn load_placement() -> Option<WINDOWPLACEMENT> {
    load_placement_in(KEY)
}

/// [`save_placement`] under the key `subkey` of `HKEY_CURRENT_USER`.
pub fn save_placement_in(subkey: &str, placement: &WINDOWPLACEMENT) {
    // SAFETY: `placement` is a live struct of exactly the size given. The call creates
    // the subkey if it is missing. A failure leaves the old placement, which only
    // costs the window reopening where it did before.
    _ = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            w!("Placement"),
            REG_BINARY.0,
            Some(std::ptr::from_ref(placement).cast::<c_void>()),
            size_of_u32::<WINDOWPLACEMENT>(),
        )
    };
}

/// [`load_placement`] under the key `subkey` of `HKEY_CURRENT_USER`.
#[must_use]
pub fn load_placement_in(subkey: &str) -> Option<WINDOWPLACEMENT> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of_u32::<WINDOWPLACEMENT>(),
        ..Default::default()
    };
    let mut size = size_of_u32::<WINDOWPLACEMENT>();
    // SAFETY: the buffer is `placement`, with its size in `size`. A value of another
    // size or type is refused by the call (ERROR_MORE_DATA or a type mismatch), or
    // comes back shorter, which the size check below catches.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            w!("Placement"),
            RRF_RT_REG_BINARY,
            None,
            Some(std::ptr::from_mut(&mut placement).cast::<c_void>()),
            Some(&raw mut size),
        )
    };
    // The blob's own `length` too: SetWindowPlacement fails on a wrong one, which would
    // leave the window hidden.
    (status == ERROR_SUCCESS
        && size == size_of_u32::<WINDOWPLACEMENT>()
        && placement.length == size_of_u32::<WINDOWPLACEMENT>())
    .then(|| restorable(placement))
}

/// `placement` with a minimized window turned into the one it restores to: the window
/// opens as it was last restored, not as an icon. `WPF_RESTORETOMAXIMIZED` says it
/// was maximized before it was minimized.
fn restorable(mut placement: WINDOWPLACEMENT) -> WINDOWPLACEMENT {
    if placement.showCmd == SW_SHOWMINIMIZED.0.cast_unsigned() {
        placement.showCmd = if placement.flags.contains(WPF_RESTORETOMAXIMIZED) {
            SW_SHOWMAXIMIZED
        } else {
            SW_SHOWNORMAL
        }
        .0
        .cast_unsigned();
        placement.flags = WINDOWPLACEMENT_FLAGS::default();
    }
    placement
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimized_restores_as_normal() {
        let minimized = WINDOWPLACEMENT {
            showCmd: SW_SHOWMINIMIZED.0.cast_unsigned(),
            ..Default::default()
        };
        assert_eq!(
            restorable(minimized).showCmd,
            SW_SHOWNORMAL.0.cast_unsigned()
        );
    }

    #[test]
    fn minimized_from_maximized_restores_as_maximized() {
        let minimized = WINDOWPLACEMENT {
            showCmd: SW_SHOWMINIMIZED.0.cast_unsigned(),
            flags: WPF_RESTORETOMAXIMIZED,
            ..Default::default()
        };
        let restored = restorable(minimized);
        assert_eq!(restored.showCmd, SW_SHOWMAXIMIZED.0.cast_unsigned());
        assert_eq!(restored.flags, WINDOWPLACEMENT_FLAGS::default());
    }
}
