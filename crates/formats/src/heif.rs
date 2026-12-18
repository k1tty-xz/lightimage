//! HEIC/HEIF and AVIF decoding with heifer.

use heifer::{Error, Options, PreviewOptions, decode_preview_rgba8};
use heifer_hevc_dec::Error as HevcError;
use heifer_isobmff::Error as ContainerError;
use lightimage_core::event::{DecodeError, DecodedInfo};
use lightimage_core::geometry::{PixelSize, decode_bound, fit_within};

use crate::pixels::{CpuImage, downscale, from_straight_rgba8};

/// Decodes the primary image of HEIC or AVIF `bytes`, upright and in sRGB.
///
/// With `max`, the result fits `max` (each axis clamped to `max_texture`); grids are
/// decoded tile by tile straight into it. Without, the full image is decoded and shrunk to
/// fit `max_texture` square if it is larger.
///
/// heifer applies `clap`, `irot` and `imir` itself, both in `read_info` (which reports the
/// displayed size) and in the decoders, so no orientation step follows; the
/// `iphone_portrait_is_upright` test (an `irot` 3 iPhone grid) checks this.
///
/// # Errors
///
/// Returns [`DecodeError::Corrupt`] for a damaged file, [`DecodeError::Unsupported`] for a
/// HEIF feature heifer can't decode (with ext `heic`; [`crate::decode`] names the real format).
pub fn decode(
    bytes: &[u8],
    max: Option<PixelSize>,
    max_texture: u32,
) -> Result<(CpuImage, DecodedInfo), DecodeError> {
    let info = heifer::read_info(bytes).map_err(|e| decode_error(&e))?;
    let full = PixelSize {
        w: info.width,
        h: info.height,
    };
    // heifer tone-maps PQ and HLG to sRGB. Color spaces it can't convert (a non-RGB or
    // unusable ICC profile, rare nclx codes) keep their coded values and the file still
    // opens, the same rule as the WIC path.
    let options = Options::new().with_fallback_to_coded_color(true);
    let bound = decode_bound(max, max_texture);
    let pixels = if max.is_some() {
        let preview = PreviewOptions::new(bound.w, bound.h).with_decode_options(options);
        let image = decode_preview_rgba8(bytes, &preview).map_err(|e| decode_error(&e))?;
        from_straight_rgba8(image.width, image.height, image.data)
    } else {
        let image = heifer::decode_srgb_rgba8(bytes, &options).map_err(|e| decode_error(&e))?;
        let pixels = from_straight_rgba8(image.width, image.height, image.data);
        let target = fit_within(pixels.size, bound);
        downscale(pixels, target)
    };
    let info = DecodedInfo {
        full,
        decoded: pixels.size,
        has_alpha: pixels.has_alpha,
        animated: false,
    };
    Ok((pixels, info))
}

fn decode_error(e: &Error) -> DecodeError {
    match e {
        // `formats::decode` renames the ext to the file's real format.
        Error::Unsupported(_)
        | Error::Container(ContainerError::Unimplemented(_))
        | Error::Hevc(HevcError::Unimplemented(_)) => {
            DecodeError::Unsupported { ext: "heic".into() }
        }
        // An AV1 feature heifer lacks lands here too: it doesn't re-export that error
        // type, and a bad AV1 bitstream is a damaged file in practice.
        _ => DecodeError::Corrupt {
            detail: e.to_string(),
        },
    }
}
