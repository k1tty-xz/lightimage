//! What the shell draws.

use crate::chrome::{ControlId, Layout};
use crate::effect::RequestId;
use crate::geometry::{Rect, Rotation};

/// The image to draw.
#[derive(Debug)]
pub struct FrameImage {
    /// The decode result to draw.
    pub id: RequestId,
    /// Destination rectangle in the viewport.
    pub dest: Rect,
    /// Rotation to apply.
    pub rotation: Rotation,
    /// Whether to draw a checkerboard behind the image.
    pub checkerboard: bool,
}

/// Everything on screen.
#[derive(Debug)]
pub struct Frame {
    /// Window title.
    pub title: String,
    /// 1-based position in the folder and the folder size.
    pub position: Option<(usize, usize)>,
    /// The image, if one is decoded.
    pub image: Option<FrameImage>,
    /// A message in place of the image.
    pub message: Option<String>,
    /// The floating controls, while they show.
    pub controls: Option<Controls>,
    /// The info card, while it is open and read.
    pub info: Option<InfoCard>,
    /// A short notice, such as "Image copied".
    pub notice: Option<String>,
    /// Where the controls go, the previous and next buttons only where they show: the
    /// layout clicks are hit-tested against.
    pub layout: Layout,
}

/// The toolbar and the previous / next buttons, laid out by `chrome::Layout`.
#[derive(Debug, PartialEq)]
pub struct Controls {
    /// The control under the pointer.
    pub hovered: Option<ControlId>,
    /// The zoom readout, such as `Fit` or `100%`.
    pub zoom_label: String,
    /// Whether the window is fullscreen, for the fullscreen button's glyph.
    pub fullscreen: bool,
}

/// The info card's text.
#[derive(Debug, PartialEq, Eq)]
pub struct InfoCard {
    /// Label and value per line. The first line is the file name, with an empty label.
    pub lines: Vec<(String, String)>,
}
