//! WebP decoding with libwebp.

use std::sync::Arc;

use heifer::Exif;
use lightimage_core::event::DecodeError;
use lightimage_core::geometry::PixelSize;
use lightimage_core::orientation::Orientation;
use lightimage_webp::{AnimDecoder, Error, decode_rgba, info};

use crate::Decoded;
use crate::animation::{Frames, animated, check_canvas, copy, corrupt, still};
use crate::pixels::{CpuImage, from_straight_rgba8};

/// Decodes WebP `bytes`, upright, in its coded colors (an embedded ICC profile is
/// ignored). An animation comes with the rest of its frames.
///
/// The image is decoded whole and then shrunk to fit `max` (each axis clamped to
/// `max_texture`); without `max`, or for an animation, to `max_texture` square. `full` is
/// the coded size with the EXIF orientation applied.
///
/// A wrong file length or a cut-off end is tolerated as far as the pixels allow. A missing
/// or unreadable EXIF block means no rotation, since it is optional metadata.
///
/// # Errors
///
/// Returns [`DecodeError::Corrupt`] for a damaged file.
pub fn decode(
    bytes: &[u8],
    max: Option<PixelSize>,
    max_texture: u32,
) -> Result<Decoded, DecodeError> {
    decode_exact(bytes, max, max_texture).or_else(|e| match repaired(bytes) {
        Some(repaired) => decode_exact(&repaired, max, max_texture),
        None => Err(e),
    })
}

/// [`decode`] for bytes libwebp takes as they are.
fn decode_exact(
    bytes: &[u8],
    max: Option<PixelSize>,
    max_texture: u32,
) -> Result<Decoded, DecodeError> {
    let info = info(bytes).map_err(decode_error)?;
    let orientation = orientation(bytes);
    if !info.animated {
        let (w, h, rgba) = decode_rgba(bytes).map_err(decode_error)?;
        let image = from_straight_rgba8(w, h, rgba);
        return Ok(still(image, orientation, max, max_texture));
    }
    // Before libwebp allocates its canvases.
    check_canvas(info.width, info.height)?;
    let decoder = AnimDecoder::new(Arc::from(bytes)).map_err(decode_error)?;
    let frames = WebpFrames {
        decoder,
        end: 0,
        image: None,
    };
    animated(Box::new(frames), orientation, max, max_texture)
}

/// An animated file's frames.
struct WebpFrames {
    decoder: AnimDecoder,
    /// When the last frame ends, in milliseconds from the start of the loop.
    end: u32,
    /// The current canvas, until it is taken.
    image: Option<CpuImage>,
}

impl Frames for WebpFrames {
    fn advance(&mut self) -> Result<Option<u32>, DecodeError> {
        let PixelSize { w, h } = self.size();
        let Some((canvas, end)) = self.decoder.next_frame().map_err(decode_error)? else {
            return Ok(None);
        };
        self.image = Some(from_straight_rgba8(w, h, copy(canvas)?));
        let delay = end.saturating_sub(self.end);
        self.end = end;
        Ok(Some(delay))
    }

    fn canvas(&mut self, _last: bool) -> Result<CpuImage, DecodeError> {
        self.image.take().ok_or_else(|| corrupt("no frame"))
    }

    fn size(&self) -> PixelSize {
        let (w, h) = self.decoder.size();
        PixelSize { w, h }
    }

    fn has_next(&mut self) -> bool {
        self.decoder.has_next()
    }

    fn rewind(&mut self) {
        self.decoder.reset();
        self.end = 0;
    }
}

/// The canvas size of WebP `bytes`, not yet turned by [`orientation`].
pub(crate) fn coded_size(bytes: &[u8]) -> Option<PixelSize> {
    let info = info(bytes)
        .or_else(|e| repaired(bytes).map_or(Err(e), |repaired| info(&repaired)))
        .ok()?;
    Some(PixelSize {
        w: info.width,
        h: info.height,
    })
}

/// A chunk of a WebP file.
struct Chunk<'a> {
    fourcc: [u8; 4],
    /// The length the file claims.
    claimed: usize,
    /// The payload, as much of it as the file has.
    payload: &'a [u8],
}

/// The chunks of WebP `bytes` up to the end of the file, whatever length its header
/// claims.
fn chunks(bytes: &[u8]) -> impl Iterator<Item = Chunk<'_>> {
    let webp = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP");
    let mut rest = if webp { &bytes[12..] } else { &[] };
    std::iter::from_fn(move || {
        let (&fourcc, after) = rest.split_first_chunk::<4>()?;
        let (&claimed, after) = after.split_first_chunk::<4>()?;
        let claimed = u32::from_le_bytes(claimed) as usize;
        let payload = &after[..claimed.min(after.len())];
        let padded = claimed.saturating_add(claimed % 2);
        rest = &after[padded.min(after.len())..];
        Some(Chunk {
            fourcc,
            claimed,
            payload,
        })
    })
}

/// WebP `bytes` put together again from its whole chunks, for the files libwebp refuses
/// over a wrong RIFF size, a lost pad byte, or an end that is cut off. `None` if that
/// changes nothing. A lossy image missing its last byte is whole enough: its decoder only
/// reads ahead that far.
fn repaired(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut body = b"WEBP".to_vec();
    for chunk in chunks(bytes) {
        let missing = chunk.claimed - chunk.payload.len();
        if missing > 1 || (missing == 1 && chunk.fourcc != *b"VP8 ") {
            break;
        }
        body.extend(chunk.fourcc);
        body.extend(u32::try_from(chunk.claimed).ok()?.to_le_bytes());
        body.extend(chunk.payload);
        body.resize(body.len() + missing + chunk.claimed % 2, 0);
    }
    let size = u32::try_from(body.len()).ok()?.to_le_bytes();
    let repaired = [&b"RIFF"[..], &size, &body].concat();
    (repaired != bytes).then_some(repaired)
}

/// The TIFF-structured EXIF block of WebP `bytes`, if the file has one. Some writers keep
/// the `Exif\0\0` prefix of the JPEG APP1 segment; it is stripped here.
pub(crate) fn exif_block(bytes: &[u8]) -> Option<&[u8]> {
    let exif = chunks(bytes).find(|chunk| chunk.fourcc == *b"EXIF")?;
    let whole = exif.payload.len() == exif.claimed;
    whole.then(|| {
        exif.payload
            .strip_prefix(b"Exif\0\0")
            .unwrap_or(exif.payload)
    })
}

/// The EXIF orientation of WebP `bytes`; a missing or unreadable EXIF block is
/// [`Orientation::Normal`].
pub(crate) fn orientation(bytes: &[u8]) -> Orientation {
    exif_block(bytes)
        .and_then(|exif| Exif::parse(exif)?.orientation())
        .map_or(Orientation::Normal, Orientation::from_exif)
}

fn decode_error(Error(detail): Error) -> DecodeError {
    corrupt(detail)
}
