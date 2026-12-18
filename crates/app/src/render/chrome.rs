//! The title bar's box and colors, and the glyph and color of each control. All pure;
//! the drawing lives in the parent module and in `overlay`.

use lightimage_core::chrome::ControlId;
use lightimage_core::geometry::Rect;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::window::scale;

/// What the title bar looks like right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TitleBar {
    /// The window's DPI (96 at 100%).
    pub dpi: u32,
    /// The title bar height in physical pixels; zero in fullscreen, which has none.
    pub height: u32,
    /// Whether the window is the active (foreground) window.
    pub active: bool,
}

/// An sRGB color with straight alpha, all channels 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Color {
    /// Red.
    pub r: f32,
    /// Green.
    pub g: f32,
    /// Blue.
    pub b: f32,
    /// Alpha.
    pub a: f32,
}

impl Color {
    /// An opaque color from `0xRRGGBB`.
    #[must_use]
    pub(crate) const fn rgb(hex: u32) -> Self {
        Self::rgba(hex, 1.0)
    }

    /// A color from `0xRRGGBB` and an alpha.
    #[must_use]
    pub(crate) const fn rgba(hex: u32, a: f32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as f32 / 255.0,
            g: ((hex >> 8) & 0xFF) as f32 / 255.0,
            b: (hex & 0xFF) as f32 / 255.0,
            a,
        }
    }
}

impl From<Color> for D2D1_COLOR_F {
    fn from(c: Color) -> Self {
        Self {
            r: c.r,
            g: c.g,
            b: c.b,
            a: c.a,
        }
    }
}

/// Title and glyph text.
pub(crate) const TEXT: Color = Color::rgb(0xEE_F0F4);
/// The position readout, the empty-state message, and text of an inactive window.
pub(crate) const MUTED: Color = Color::rgb(0x9A_A0AD);
/// Behind a hovered button: `WinUI`'s `SubtleFillColorSecondary`.
pub(crate) const HOVER: Color = Color::rgba(0xFF_FFFF, 15.0 / 255.0);
/// Behind a pressed button: `WinUI`'s `SubtleFillColorTertiary`.
pub(crate) const PRESSED: Color = Color::rgba(0xFF_FFFF, 10.0 / 255.0);
/// A pressed button's glyph: `WinUI`'s `TextFillColorSecondary`.
pub(crate) const PRESSED_TEXT: Color = Color::rgba(0xFF_FFFF, 197.0 / 255.0);
/// The fill of the toolbar, previous / next, info card and notice.
pub(crate) const PANE: Color = Color::rgba(0x1C_1D21, 0.94);
/// The panes' hairline border and the toolbar separators.
pub(crate) const LINE: Color = Color::rgba(0xFF_FFFF, 0.09);
/// The checkerboard's two squares.
pub(crate) const CHECKER: [Color; 2] = [Color::rgb(0x2A_2D33), Color::rgb(0x33_363D)];
/// The checkerboard square size in DIPs.
pub(crate) const CHECKER_DIP: f32 = 8.0;
/// Space between the notice text and the ends of its pill, in DIPs.
pub(crate) const NOTICE_PADDING_DIP: f32 = 16.0;
/// The panes' corner radius in DIPs.
pub(crate) const RADIUS_DIP: f32 = 8.0;
/// A toolbar button's corner radius in DIPs: `WinUI`'s `ControlCornerRadius`.
pub(crate) const CONTROL_RADIUS_DIP: f32 = 4.0;
/// Width of each of the three system caption buttons in DIPs, as in Windows 11.
const CAPTION_BUTTON_DIP: u32 = 46;

/// The box the title is centered in, in physical pixels: the whole title bar minus
/// the width of the system caption buttons on each side, so the title stays centered
/// on the window.
#[must_use]
pub(crate) fn title_rect(client_w: u32, title_bar: &TitleBar) -> Rect {
    let inset = 3.0 * scale(CAPTION_BUTTON_DIP, title_bar.dpi) as f32;
    Rect {
        x: inset,
        y: 0.0,
        w: (client_w as f32 - 2.0 * inset).max(0.0),
        h: title_bar.height as f32,
    }
}

/// The Segoe Fluent Icons glyph for control `id`. The fullscreen button shows
/// `BackToWindow` while fullscreen. Code points from Microsoft Learn's "Segoe Fluent
/// Icons font" page.
#[must_use]
pub(crate) fn control_glyph(id: ControlId, fullscreen: bool) -> char {
    match id {
        ControlId::ZoomOut => '\u{E71F}', // ZoomOut
        ControlId::ZoomIn => '\u{E8A3}',  // ZoomIn
        ControlId::Fit => '\u{E9A6}',     // FitPage
        // `Rotate` (E7AD) on the page; the page lists no left twin, so rotate left
        // draws the same glyph mirrored (see `overlay`).
        ControlId::RotateLeft | ControlId::RotateRight => '\u{E7AD}', // Rotate
        ControlId::Info => '\u{E946}',                                // Info
        ControlId::Copy => '\u{E8C8}',                                // Copy
        ControlId::ShowInExplorer => '\u{E838}',                      // FolderOpen
        ControlId::Fullscreen if fullscreen => '\u{E73F}',            // BackToWindow
        ControlId::Fullscreen => '\u{E740}',                          // FullScreen
        ControlId::Previous => '\u{E76B}',                            // ChevronLeft
        ControlId::Next => '\u{E76C}',                                // ChevronRight
    }
}

/// The notice's pill for text `text_w` pixels wide, with `padding` pixels on each
/// end, centered in core's notice `band` and never wider than it.
#[must_use]
pub(crate) fn notice_rect(band: Rect, text_w: f32, padding: f32) -> Rect {
    let w = (text_w + 2.0 * padding).min(band.w);
    Rect {
        x: band.x + (band.w - w) / 2.0,
        w,
        ..band
    }
}

/// The title color: muted when the window is inactive.
#[must_use]
pub(crate) fn text_color(title_bar: &TitleBar) -> Color {
    if title_bar.active { TEXT } else { MUTED }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_glyphs_match_the_fluent_icons_page() {
        assert_eq!(control_glyph(ControlId::ZoomOut, false), '\u{E71F}');
        assert_eq!(control_glyph(ControlId::Fit, false), '\u{E9A6}');
        assert_eq!(control_glyph(ControlId::RotateLeft, false), '\u{E7AD}');
        assert_eq!(control_glyph(ControlId::RotateRight, false), '\u{E7AD}');
        assert_eq!(control_glyph(ControlId::ShowInExplorer, false), '\u{E838}');
        assert_eq!(control_glyph(ControlId::Fullscreen, false), '\u{E740}');
        assert_eq!(control_glyph(ControlId::Fullscreen, true), '\u{E73F}');
        assert_eq!(control_glyph(ControlId::Previous, true), '\u{E76B}');
        assert_eq!(control_glyph(ControlId::Next, false), '\u{E76C}');
    }

    #[test]
    fn notice_fits_its_text_within_the_band() {
        let band = Rect {
            x: 360.0,
            y: 640.0,
            w: 480.0,
            h: 36.0,
        };
        assert_eq!(
            notice_rect(band, 100.0, 16.0),
            Rect {
                x: 534.0,
                y: 640.0,
                w: 132.0,
                h: 36.0
            }
        );
        // Long text is trimmed to the band.
        assert_eq!(notice_rect(band, 5000.0, 16.0), band);
    }

    fn title_bar(dpi: u32) -> TitleBar {
        TitleBar {
            dpi,
            height: scale(32, dpi),
            active: true,
        }
    }

    #[test]
    fn title_is_centered_between_button_widths() {
        let r = title_rect(1200, &title_bar(96));
        assert_eq!(
            r,
            Rect {
                x: 138.0,
                y: 0.0,
                w: 924.0,
                h: 32.0
            }
        );
        assert_eq!(title_rect(200, &title_bar(96)).w, 0.0);
    }

    #[test]
    fn inactive_title_is_muted() {
        let mut c = title_bar(96);
        assert_eq!(text_color(&c), TEXT);
        c.active = false;
        assert_eq!(text_color(&c), MUTED);
    }

    #[test]
    fn colors_decode_hex() {
        assert_eq!(
            Color::rgba(0xFF_0080, 0.5),
            Color {
                r: 1.0,
                g: 0.0,
                b: 128.0 / 255.0,
                a: 0.5
            }
        );
    }
}
