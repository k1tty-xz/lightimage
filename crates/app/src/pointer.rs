//! The pointer over the image area: presses, drags (panning), the wheel and hover.

use lightimage_core::chrome::ControlId;
use lightimage_core::event::Event;
use lightimage_core::geometry::Point;
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::WHEEL_DELTA;

use crate::runner::{Runner, now_ms};
use crate::size_of_u32;
use crate::window::{high_word, point_from_lparam};

/// A left-button press in the image area, until its release.
#[derive(Clone, Copy)]
pub(crate) enum Press {
    /// On this visible control: a release on it is a click, and moves never pan.
    Control(ControlId),
    /// Elsewhere: moves pan the image.
    Pan {
        /// The last pointer position, in client pixels.
        last: POINT,
        /// Whether it panned, which makes the release no click.
        moved: bool,
    },
}

impl Press {
    /// The control held down.
    pub(crate) fn control(self) -> Option<ControlId> {
        match self {
            Self::Control(id) => Some(id),
            Self::Pan { .. } => None,
        }
    }

    /// Whether a release with the pointer over `hovered` makes the press a click.
    fn is_click(self, hovered: Option<ControlId>) -> bool {
        match self {
            Self::Control(id) => hovered == Some(id),
            Self::Pan { moved, .. } => !moved,
        }
    }
}

impl Runner {
    /// A client point in image-area pixels, which start below the title bar.
    pub(crate) fn image_point(&self, client: POINT) -> Point {
        Point {
            x: client.x as f32,
            y: client.y as f32 - self.window.title_bar_height() as f32,
        }
    }

    /// Zooms around the pointer by the wheel turn in `WM_MOUSEWHEEL`'s `w` and `l`.
    pub(crate) fn wheel(&mut self, w: WPARAM, l: LPARAM) {
        #[expect(
            clippy::cast_possible_wrap,
            reason = "the wheel delta is a signed word"
        )]
        let delta = high_word(w.0) as i16;
        // The pointer comes in screen coordinates.
        let mut pt = point_from_lparam(l);
        // SAFETY: `pt` is a valid in/out pointer; our own window.
        _ = unsafe { ScreenToClient(self.window.hwnd(), &raw mut pt) };
        self.handle(Event::Wheel {
            notches: f32::from(delta) / WHEEL_DELTA as f32,
            at: self.image_point(pt),
        });
    }

    /// Pans while dragging and tells the viewer where the pointer is.
    pub(crate) fn mouse_move(&mut self, l: LPARAM) -> LRESULT {
        self.track_leave();
        let pt = point_from_lparam(l);
        let mut screen = pt;
        // SAFETY: `screen` is a valid in/out pointer; our own window.
        _ = unsafe { ClientToScreen(self.window.hwnd(), &raw mut screen) };
        if self.last_cursor.replace(screen) == Some(screen) {
            return LRESULT(0);
        }
        if let Some(Press::Pan { last, .. }) = self.press
            && pt != last
        {
            self.press = Some(Press::Pan {
                last: pt,
                moved: true,
            });
            self.handle(Event::DragBy(Point {
                x: (pt.x - last.x) as f32,
                y: (pt.y - last.y) as f32,
            }));
        }
        self.handle(Event::PointerMoved {
            at: self.image_point(pt),
            now_ms: now_ms(),
        });
        LRESULT(0)
    }

    /// A left-button press (or the second press of a double-click on a control) at
    /// the client point in `l`.
    pub(crate) fn press(&mut self, l: LPARAM) {
        self.press = Some(if let Some(id) = self.viewer.hovered() {
            Press::Control(id)
        } else {
            Press::Pan {
                last: point_from_lparam(l),
                moved: false,
            }
        });
        // SAFETY: captures the mouse for our own window, from its thread.
        unsafe { SetCapture(self.window.hwnd()) };
        self.invalidate();
    }

    /// The release of an image-area press at the client point in `l`: a click unless
    /// it panned or left the control it began on.
    pub(crate) fn release(&mut self, l: LPARAM) {
        let press = self.press.take();
        // SAFETY: releases the capture taken on the press. The WM_CAPTURECHANGED it
        // sends finds the press already over.
        _ = unsafe { ReleaseCapture() };
        if press.is_some_and(|press| press.is_click(self.viewer.hovered())) {
            let at = self.image_point(point_from_lparam(l));
            self.handle(Event::Click(at));
        }
    }

    /// Asks for a leave notice for the image area, unless one is pending.
    fn track_leave(&mut self) {
        if self.leave_tracked {
            return;
        }
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of_u32::<TRACKMOUSEEVENT>(),
            dwFlags: TME_LEAVE,
            hwndTrack: self.window.hwnd(),
            dwHoverTime: 0,
        };
        // SAFETY: `track` is a valid TRACKMOUSEEVENT for our own window.
        self.leave_tracked = unsafe { TrackMouseEvent(&raw mut track) }.is_ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_is_clicked_only_by_a_release_on_it() {
        let press = Press::Control(ControlId::ZoomIn);
        assert!(press.is_click(Some(ControlId::ZoomIn)));
        assert!(!press.is_click(Some(ControlId::Copy)));
        assert!(!press.is_click(None));
    }

    #[test]
    fn a_pan_is_no_click() {
        let last = POINT::default();
        assert!(Press::Pan { last, moved: false }.is_click(None));
        assert!(!Press::Pan { last, moved: true }.is_click(None));
    }
}
