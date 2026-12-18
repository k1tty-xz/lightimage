//! GIF decoding with the `gif` crate, its frames drawn onto the canvas here.

use std::io::Cursor;
use std::sync::Arc;

use gif::{ColorOutput, DecodeOptions, Decoder, DecodingError, DisposalMethod};
use lightimage_core::event::DecodeError;
use lightimage_core::geometry::PixelSize;
use lightimage_core::orientation::Orientation;

use crate::Decoded;
use crate::animation::{Frames, animated, check_canvas, copy, corrupt};
use crate::pixels::CpuImage;

/// Decodes the first frame of GIF `bytes` on its canvas, shrunk to fit `max` (each axis
/// clamped to `max_texture`); without `max`, to `max_texture` square. An animation, whose
/// second frame can be decoded too, ignores `max` and comes with the rest of its frames.
///
/// # Errors
///
/// Returns [`DecodeError::Corrupt`] for a damaged file.
pub fn decode(
    bytes: &[u8],
    max: Option<PixelSize>,
    max_texture: u32,
) -> Result<Decoded, DecodeError> {
    let frames = Box::new(GifFrames::new(bytes)?);
    animated(frames, Orientation::Normal, max, max_texture)
}

/// The canvas size of GIF `bytes`, the same as `DecodedInfo::full`, read without decoding
/// pixels.
#[must_use]
pub fn canvas_size(bytes: &[u8]) -> Option<PixelSize> {
    GifFrames::new(bytes).ok().map(|frames| frames.canvas)
}

type Reader = Decoder<Cursor<Arc<[u8]>>>;

/// Part of the canvas, clipped to it.
#[derive(Clone, Copy)]
struct Rect {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

/// What to do with the last frame before the next is drawn.
enum Dispose {
    Keep,
    Clear(Rect),
    Restore,
}

/// A GIF's frames.
struct GifFrames {
    bytes: Arc<[u8]>,
    /// `None` once the file can't be read any further.
    reader: Option<Reader>,
    canvas: PixelSize,
    /// The canvas takes the first frame's size, and that frame the corner, because it is
    /// larger than the screen.
    from_first: bool,
    /// Whether the reader stands at the first frame, its descriptor already read.
    at_first: bool,
    /// The canvas, premultiplied BGRA (a GIF's pixels are either opaque or clear); empty
    /// until the first frame.
    pbgra: Vec<u8>,
    /// A frame read by `has_next` and not drawn yet.
    ahead: Option<Image>,
    dispose: Dispose,
    /// The canvas before a frame with [`Dispose::Restore`].
    saved: Vec<u8>,
    /// The color indexes of the frame read last.
    indexes: Vec<u8>,
}

impl GifFrames {
    fn new(bytes: &[u8]) -> Result<Self, DecodeError> {
        let bytes: Arc<[u8]> = Arc::from(bytes);
        let reader = first_descriptor(&bytes)?;
        let first = reader
            .current_frame_info()
            .ok_or_else(|| corrupt("no frames"))?;
        let from_first = first.width > reader.width() || first.height > reader.height();
        let (w, h) = if from_first {
            (first.width, first.height)
        } else {
            (reader.width(), reader.height())
        };
        Ok(Self {
            canvas: check_canvas(w.into(), h.into())?,
            bytes,
            reader: Some(reader),
            from_first,
            at_first: true,
            pbgra: Vec::new(),
            ahead: None,
            dispose: Dispose::Keep,
            saved: Vec::new(),
            indexes: Vec::new(),
        })
    }

    /// Reads the next frame's pixels without drawing them; `None` after the last.
    fn read(&mut self) -> Result<Option<Image>, DecodeError> {
        let Some(reader) = &mut self.reader else {
            return Err(corrupt("unreadable GIF"));
        };
        let first = std::mem::take(&mut self.at_first);
        if !first {
            match reader.next_frame_info() {
                Ok(Some(_)) => {}
                // Many files lack the trailer that should end them.
                Ok(None) | Err(DecodingError::UnexpectedEof) => return Ok(None),
                Err(e) => return Err(error(&e)),
            }
        }
        let Some(info) = reader.current_frame_info() else {
            return Ok(None);
        };
        let palette = info.palette.as_deref().or_else(|| reader.global_palette());
        let palette = palette.unwrap_or_default();
        let mut image = Image {
            left: info.left.into(),
            top: info.top.into(),
            width: info.width.into(),
            height: info.height.into(),
            delay: u32::from(info.delay) * 10,
            dispose: info.dispose,
            colors: Box::new(colors(palette, info.transparent)),
        };
        if first && self.from_first {
            (image.left, image.top) = (0, 0);
        }
        let len = image.width * image.height;
        self.indexes.clear();
        if len > 0 {
            check_canvas(info.width.into(), info.height.into())?;
            grow(&mut self.indexes, len)?;
            reader
                .read_into_buffer(&mut self.indexes)
                .map_err(|e| error(&e))?;
        }
        Ok(Some(image))
    }

    /// Draws `image`, whose pixels were just read.
    fn draw(&mut self, image: &Image) -> Result<(), DecodeError> {
        let canvas_len = 4 * self.canvas.w as usize * self.canvas.h as usize;
        if self.pbgra.is_empty() {
            grow(&mut self.pbgra, canvas_len)?;
        }
        let stride = 4 * self.canvas.w as usize;
        match std::mem::replace(&mut self.dispose, Dispose::Keep) {
            Dispose::Keep => {}
            Dispose::Clear(rect) => {
                for y in rect.top..rect.bottom {
                    self.pbgra[y * stride..][4 * rect.left..4 * rect.right].fill(0);
                }
            }
            Dispose::Restore => self.pbgra.copy_from_slice(&self.saved),
        }
        let rect = image.clipped(self.canvas);
        self.dispose = match image.dispose {
            DisposalMethod::Any | DisposalMethod::Keep => Dispose::Keep,
            DisposalMethod::Background => Dispose::Clear(rect),
            DisposalMethod::Previous => {
                if self.saved.is_empty() {
                    grow(&mut self.saved, canvas_len)?;
                }
                self.saved.copy_from_slice(&self.pbgra);
                Dispose::Restore
            }
        };
        for y in rect.top..rect.bottom {
            // `rect` starts at the frame's corner: only its far sides are clipped.
            let row = &mut self.pbgra[y * stride..][4 * rect.left..4 * rect.right];
            let from = &self.indexes[(y - rect.top) * image.width..];
            for (pixel, &index) in row.as_chunks_mut::<4>().0.iter_mut().zip(from) {
                let color = image.colors[usize::from(index)];
                if color[3] != 0 {
                    *pixel = color;
                }
            }
        }
        Ok(())
    }
}

impl Frames for GifFrames {
    fn advance(&mut self) -> Result<Option<u32>, DecodeError> {
        let image = match self.ahead.take() {
            Some(image) => image,
            None => match self.read()? {
                Some(image) => image,
                None => return Ok(None),
            },
        };
        self.draw(&image)?;
        Ok(Some(image.delay))
    }

    fn canvas(&mut self, last: bool) -> Result<CpuImage, DecodeError> {
        let pbgra = if last {
            std::mem::take(&mut self.pbgra)
        } else {
            copy(&self.pbgra)?
        };
        Ok(CpuImage::packed(self.canvas, pbgra))
    }

    fn size(&self) -> PixelSize {
        self.canvas
    }

    fn has_next(&mut self) -> bool {
        if self.ahead.is_none() {
            self.ahead = self.read().ok().flatten();
        }
        self.ahead.is_some()
    }

    fn rewind(&mut self) {
        self.reader = first_descriptor(&self.bytes).ok();
        self.at_first = true;
        self.ahead = None;
        self.pbgra.fill(0);
        self.dispose = Dispose::Keep;
    }
}

/// A frame's description; its pixels are in [`GifFrames::indexes`].
struct Image {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    /// In milliseconds.
    delay: u32,
    dispose: DisposalMethod,
    /// The color of every index.
    colors: Box<[[u8; 4]; 256]>,
}

impl Image {
    /// The part of `canvas` the frame covers.
    fn clipped(&self, canvas: PixelSize) -> Rect {
        let (w, h) = (canvas.w as usize, canvas.h as usize);
        Rect {
            left: self.left.min(w),
            top: self.top.min(h),
            right: (self.left + self.width).min(w),
            bottom: (self.top + self.height).min(h),
        }
    }
}

/// The premultiplied BGRA color of every index. The transparent one, and any not in
/// `palette`, is clear.
fn colors(palette: &[u8], transparent: Option<u8>) -> [[u8; 4]; 256] {
    let mut colors = [[0; 4]; 256];
    for (color, &[r, g, b]) in colors.iter_mut().zip(palette.as_chunks().0) {
        *color = [b, g, r, 255];
    }
    if let Some(index) = transparent {
        colors[usize::from(index)] = [0; 4];
    }
    colors
}

/// A reader of `bytes` that has read the first frame's descriptor.
fn first_descriptor(bytes: &Arc<[u8]>) -> Result<Reader, DecodeError> {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::Indexed);
    options.allow_unknown_blocks(true);
    let mut reader = options
        .read_info(Cursor::new(Arc::clone(bytes)))
        .map_err(|e| error(&e))?;
    reader.next_frame_info().map_err(|e| error(&e))?;
    Ok(reader)
}

/// Makes `buffer` `len` zeros, or an error when memory runs out.
fn grow(buffer: &mut Vec<u8>, len: usize) -> Result<(), DecodeError> {
    buffer.clear();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| corrupt("image too large"))?;
    buffer.resize(len, 0);
    Ok(())
}

fn error(e: &DecodingError) -> DecodeError {
    corrupt(&e.to_string())
}
