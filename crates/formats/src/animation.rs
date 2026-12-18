//! Animations, decoded frame by frame.

use std::time::Duration;

use lightimage_core::event::{DecodeError, DecodedInfo};
use lightimage_core::geometry::{PixelSize, decode_bound, fit_within};
use lightimage_core::orientation::Orientation;

use crate::Decoded;
use crate::pixels::{CpuImage, downscale, orient};

/// The most pixels a canvas may have; a file that claims more is treated as damaged. Its
/// few bytes could otherwise claim gigabytes of memory.
const MAX_CANVAS_PIXELS: u64 = 1 << 27;

/// The most pixels a canvas that plays may have: 8K. A larger one shows its first frame.
const MAX_PLAYING_PIXELS: u64 = 1 << 25;

/// How long a frame stays that the file wants shown for `ms`. Like Chrome and Firefox,
/// 10 ms or less means 100 ms.
#[must_use]
pub fn shown_delay(ms: u32) -> Duration {
    Duration::from_millis(if ms <= 10 { 100 } else { ms.into() })
}

/// One frame, drawn over those before it.
pub struct AnimFrame {
    /// The whole canvas, upright.
    pub pixels: CpuImage,
    /// How long it stays.
    pub delay: Duration,
}

/// An animation being played.
pub struct Animation {
    frames: Box<dyn Frames>,
    fit: Fit,
}

/// A format's frames, as whole canvases.
pub(crate) trait Frames: Send {
    /// Goes to the next frame and returns the file's delay in milliseconds; `None` after
    /// the last.
    fn advance(&mut self) -> Result<Option<u32>, DecodeError>;
    /// The canvas of the current frame, asked for at most once. With `last`, no other
    /// frame will be asked for.
    fn canvas(&mut self, last: bool) -> Result<CpuImage, DecodeError>;
    /// The canvas size.
    fn size(&self) -> PixelSize;
    /// Whether there is a frame after the current one. The canvas stays as it is.
    fn has_next(&mut self) -> bool;
    /// Starts over, with a cleared canvas.
    fn rewind(&mut self);
}

/// How a decoded image becomes the one shown.
#[derive(Clone, Copy)]
struct Fit {
    /// The size it is shrunk to, before it is turned.
    target: PixelSize,
    orientation: Orientation,
}

impl Fit {
    /// Turns an image of `size` by `orientation` and fits it within `max` (each axis
    /// clamped to `max_texture`), which is for the upright image.
    fn new(
        size: PixelSize,
        orientation: Orientation,
        max: Option<PixelSize>,
        max_texture: u32,
    ) -> Self {
        let full = orientation.oriented(size);
        Self {
            target: orientation.oriented(fit_within(full, decode_bound(max, max_texture))),
            orientation,
        }
    }

    fn apply(self, image: CpuImage) -> CpuImage {
        orient(downscale(image, self.target), self.orientation)
    }
}

impl Animation {
    /// The next frame, or `None` at the end of a loop; [`Self::rewind`] starts the next.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::Corrupt`] for a damaged frame.
    pub fn next_frame(&mut self) -> Result<Option<AnimFrame>, DecodeError> {
        let Some(delay) = self.frames.advance()? else {
            return Ok(None);
        };
        Ok(Some(AnimFrame {
            pixels: self.fit.apply(self.frames.canvas(false)?),
            delay: shown_delay(delay),
        }))
    }

    /// Goes back to the first frame.
    pub fn rewind(&mut self) {
        self.frames.rewind();
    }
}

/// A still `image` turned by `orientation` and fitted within `max` and `max_texture`.
pub(crate) fn still(
    image: CpuImage,
    orientation: Orientation,
    max: Option<PixelSize>,
    max_texture: u32,
) -> Decoded {
    let fit = Fit::new(image.size, orientation, max, max_texture);
    decoded(image, fit, None)
}

/// The first of `frames`, with the rest as an animation if there are more: that ignores
/// `max`.
pub(crate) fn animated(
    mut frames: Box<dyn Frames>,
    orientation: Orientation,
    max: Option<PixelSize>,
    max_texture: u32,
) -> Result<Decoded, DecodeError> {
    let delay = frames.advance()?.ok_or_else(|| corrupt("no frames"))?;
    if pixel_count(frames.size()) > MAX_PLAYING_PIXELS || !frames.has_next() {
        let image = frames.canvas(true)?;
        drop(frames);
        return Ok(still(image, orientation, max, max_texture));
    }
    let image = frames.canvas(false)?;
    let fit = Fit::new(image.size, orientation, None, max_texture);
    let rest = (Animation { frames, fit }, shown_delay(delay));
    Ok(decoded(image, fit, Some(rest)))
}

fn decoded(image: CpuImage, fit: Fit, animation: Option<(Animation, Duration)>) -> Decoded {
    let full = fit.orientation.oriented(image.size);
    let pixels = fit.apply(image);
    let info = DecodedInfo {
        full,
        decoded: pixels.size,
        has_alpha: pixels.has_alpha,
        animated: animation.is_some(),
    };
    Decoded {
        pixels,
        info,
        animation,
    }
}

fn pixel_count(size: PixelSize) -> u64 {
    u64::from(size.w) * u64::from(size.h)
}

/// The canvas size `w` × `h`, if it may be decoded.
pub(crate) fn check_canvas(w: u32, h: u32) -> Result<PixelSize, DecodeError> {
    let size = PixelSize { w, h };
    if !(1..=MAX_CANVAS_PIXELS).contains(&pixel_count(size)) {
        return Err(corrupt("canvas size out of range"));
    }
    Ok(size)
}

pub(crate) fn corrupt(detail: &str) -> DecodeError {
    DecodeError::Corrupt {
        detail: detail.into(),
    }
}

/// A copy of `bytes`, or an error when memory runs out.
pub(crate) fn copy(bytes: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::new();
    out.try_reserve_exact(bytes.len())
        .map_err(|_| corrupt("image too large"))?;
    out.extend_from_slice(bytes);
    Ok(out)
}
