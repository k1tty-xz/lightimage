//! Keyboard and mouse-button shortcuts.

use lightimage_core::event::Command;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_0, VK_1, VK_ADD, VK_C, VK_ESCAPE, VK_F, VK_F11, VK_I, VK_L, VK_LEFT, VK_O,
    VK_OEM_MINUS, VK_OEM_PLUS, VK_R, VK_RIGHT, VK_SUBTRACT, VK_XBUTTON1, VK_XBUTTON2,
};
use windows::Win32::UI::WindowsAndMessaging::KF_REPEAT;

/// The command for a `WM_KEYDOWN` of `vk` with the key `flags` (the high word of its
/// `lParam`), as [`map_key`] gives it. An auto-repeat of a held key (`KF_REPEAT` set)
/// acts only for the commands that repeat, so holding I toggles the info card once.
/// See <https://learn.microsoft.com/windows/win32/inputdev/about-keyboard-input#keystroke-message-flags>.
#[must_use]
pub(crate) fn key_down(vk: VIRTUAL_KEY, ctrl: bool, shift: bool, flags: u16) -> Option<Command> {
    let repeat = u32::from(flags) & KF_REPEAT != 0;
    map_key(vk, ctrl, shift).filter(|c| !repeat || c.repeats())
}

/// The command for key (or mouse button) `vk` pressed with Ctrl and Shift as given.
///
/// Plain keys act only without modifiers. Ctrl shortcuts ignore Shift, so Ctrl+Shift+=
/// (Ctrl++) zooms in too, except Ctrl+Shift+C, which copies the path. Shift+R turns
/// left, as L does. The side mouse buttons act whatever is held. Esc closes the info
/// card first; the viewer decides.
#[must_use]
pub(crate) fn map_key(vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<Command> {
    match (vk, ctrl, shift) {
        (VK_XBUTTON1, ..) | (VK_LEFT, false, false) => Some(Command::Previous),
        (VK_XBUTTON2, ..) | (VK_RIGHT, false, false) => Some(Command::Next),
        (VK_F, false, false) => Some(Command::Fit),
        (VK_1, false, false) | (VK_0, true, _) => Some(Command::ActualSize),
        (VK_OEM_PLUS | VK_ADD, true, _) => Some(Command::ZoomIn),
        (VK_OEM_MINUS | VK_SUBTRACT, true, _) => Some(Command::ZoomOut),
        (VK_O, true, _) => Some(Command::Open),
        (VK_I, false, false) => Some(Command::ToggleInfo),
        (VK_C, true, false) => Some(Command::Copy),
        (VK_C, true, true) => Some(Command::CopyPath),
        (VK_F11, false, false) => Some(Command::ToggleFullscreen),
        (VK_ESCAPE, false, false) => Some(Command::Escape),
        (VK_R, false, false) => Some(Command::RotateRight),
        (VK_R, false, true) | (VK_L, false, false) => Some(Command::RotateLeft),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_keys_repeat_only_browsing_zoom_and_rotation() {
        // A held key repeats with KF_REPEAT set in the high word of lParam.
        let repeat = u16::try_from(KF_REPEAT).unwrap();
        assert_eq!(
            key_down(VK_RIGHT, false, false, repeat),
            Some(Command::Next)
        );
        assert_eq!(
            key_down(VK_OEM_PLUS, true, false, repeat),
            Some(Command::ZoomIn)
        );
        assert_eq!(key_down(VK_I, false, false, repeat), None);
        assert_eq!(key_down(VK_F11, false, false, repeat), None);
        assert_eq!(key_down(VK_I, false, false, 0), Some(Command::ToggleInfo));
        assert_eq!(
            key_down(VK_R, false, false, repeat),
            Some(Command::RotateRight)
        );
        assert_eq!(
            key_down(VK_R, false, true, repeat),
            Some(Command::RotateLeft)
        );
        assert_eq!(
            key_down(VK_L, false, false, repeat),
            Some(Command::RotateLeft)
        );
        assert_eq!(key_down(VK_R, false, false, 0), Some(Command::RotateRight));
    }

    #[test]
    fn map_key_rotate() {
        assert_eq!(map_key(VK_R, false, false), Some(Command::RotateRight));
        assert_eq!(map_key(VK_R, false, true), Some(Command::RotateLeft));
        assert_eq!(map_key(VK_L, false, false), Some(Command::RotateLeft));
        assert_eq!(map_key(VK_R, true, false), None);
        assert_eq!(map_key(VK_L, false, true), None);
    }

    #[test]
    fn map_key_arrows() {
        assert_eq!(map_key(VK_LEFT, false, false), Some(Command::Previous));
        assert_eq!(map_key(VK_RIGHT, false, false), Some(Command::Next));
    }

    #[test]
    fn map_key_ctrl_zero_is_actual() {
        assert_eq!(map_key(VK_0, true, false), Some(Command::ActualSize));
    }

    #[test]
    fn map_key_plain_zero_is_none() {
        assert_eq!(map_key(VK_0, false, false), None);
    }

    #[test]
    fn map_key_shell_commands() {
        assert_eq!(map_key(VK_I, false, false), Some(Command::ToggleInfo));
        assert_eq!(map_key(VK_I, true, false), None);
        assert_eq!(map_key(VK_C, true, false), Some(Command::Copy));
        assert_eq!(map_key(VK_C, true, true), Some(Command::CopyPath));
        assert_eq!(map_key(VK_C, false, false), None);
        assert_eq!(
            map_key(VK_F11, false, false),
            Some(Command::ToggleFullscreen)
        );
        assert_eq!(map_key(VK_ESCAPE, false, false), Some(Command::Escape));
    }

    #[test]
    fn map_key_zoom_open_and_side_buttons() {
        assert_eq!(map_key(VK_OEM_PLUS, true, true), Some(Command::ZoomIn));
        assert_eq!(map_key(VK_SUBTRACT, true, false), Some(Command::ZoomOut));
        assert_eq!(map_key(VK_OEM_PLUS, false, false), None);
        assert_eq!(map_key(VK_O, true, false), Some(Command::Open));
        assert_eq!(map_key(VK_F, false, true), None);
        assert_eq!(map_key(VK_XBUTTON1, false, false), Some(Command::Previous));
        assert_eq!(map_key(VK_XBUTTON2, false, false), Some(Command::Next));
    }
}
