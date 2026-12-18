//! Image format decoding for lightimage.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod animation;
pub mod gif;
pub mod heif;
pub mod info;
pub mod pixels;
pub mod webp;

use std::time::Duration;

use lightimage_core::event::{DecodeError, DecodedInfo};
use lightimage_core::format::Format;
use lightimage_core::geometry::PixelSize;

use crate::animation::Animation;
use crate::pixels::CpuImage;

/// A decoded file.
pub struct Decoded {
    /// The image, or an animation's first frame.
    pub pixels: CpuImage,
    /// What it is.
    pub info: DecodedInfo,
    /// The rest of an animation, and how long its first frame stays.
    pub animation: Option<(Animation, Duration)>,
}

impl From<(CpuImage, DecodedInfo)> for Decoded {
    /// A still.
    fn from((pixels, info): (CpuImage, DecodedInfo)) -> Self {
        Self {
            pixels,
            info,
            animation: None,
        }
    }
}

/// Decodes `bytes` of a bundled `format` (HEIF, AVIF, WebP or GIF), upright and in sRGB,
/// to fit `max` (each axis clamped to `max_texture`); without `max`, or for an animation,
/// to `max_texture` square.
///
/// # Errors
///
/// Returns why the file couldn't be decoded. A file the decoder can't fully handle is
/// [`DecodeError::UnsupportedFeature`], named by `format`'s usual extension.
///
/// # Panics
///
/// If `format` is not a bundled one; the caller routes only these here.
pub fn decode(
    format: Format,
    bytes: &[u8],
    max: Option<PixelSize>,
    max_texture: u32,
) -> Result<Decoded, DecodeError> {
    let heif = || heif::decode(bytes, max, max_texture).map(Decoded::from);
    let (result, ext) = match format {
        Format::Heif => (heif(), "heic"),
        Format::Avif => (heif(), "avif"),
        Format::WebP => (webp::decode(bytes, max, max_texture), "webp"),
        Format::Gif => (gif::decode(bytes, max, max_texture), "gif"),
        other => panic!("{other:?} is not a bundled format"),
    };
    result.map_err(|e| match e {
        DecodeError::Unsupported { .. } => DecodeError::UnsupportedFeature { ext: ext.into() },
        e => e,
    })
}
