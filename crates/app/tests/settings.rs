//! The window placement saved in the registry.
#![cfg(windows)]

use lightimage::settings::{load_placement_in, save_placement_in};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMAXIMIZED, WINDOWPLACEMENT};
use windows::core::HSTRING;

/// A test-only key, so the real settings stay untouched.
const KEY: &str = r"Software\lightimage-test";

#[test]
fn placement_roundtrip() {
    let saved = WINDOWPLACEMENT {
        length: u32::try_from(size_of::<WINDOWPLACEMENT>()).unwrap(),
        showCmd: SW_SHOWMAXIMIZED.0.cast_unsigned(),
        ptMaxPosition: POINT { x: -8, y: -8 },
        rcNormalPosition: RECT {
            left: 100,
            top: 120,
            right: 1300,
            bottom: 920,
        },
        ..Default::default()
    };
    save_placement_in(KEY, &saved);
    let loaded = load_placement_in(KEY);
    // SAFETY: deletes the test key, which this test created. Nothing else uses it.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(KEY)) }
        .ok()
        .unwrap();
    let loaded = loaded.expect("a saved placement loads");
    assert_eq!(loaded.length, saved.length);
    assert_eq!(loaded.showCmd, saved.showCmd);
    assert_eq!(loaded.ptMaxPosition, saved.ptMaxPosition);
    assert_eq!(loaded.rcNormalPosition, saved.rcNormalPosition);
}

#[test]
fn nothing_saved_loads_nothing() {
    assert!(load_placement_in(r"Software\lightimage-test-missing").is_none());
}

#[test]
fn placement_with_wrong_length_loads_nothing() {
    const WRONG: &str = r"Software\lightimage-test-length";
    // The right size for the blob, but a `length` SetWindowPlacement would refuse.
    save_placement_in(WRONG, &WINDOWPLACEMENT::default());
    let loaded = load_placement_in(WRONG);
    // SAFETY: deletes the test key, which this test created. Nothing else uses it.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(WRONG)) }
        .ok()
        .unwrap();
    assert!(loaded.is_none());
}
