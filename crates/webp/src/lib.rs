//! A safe interface to the parts of libwebp that lightimage uses. All its C calls are
//! here.

#![warn(missing_docs)]

use std::ffi::c_int;
use std::fmt;
use std::mem::MaybeUninit;
use std::ptr::{self, NonNull};
use std::slice;
use std::sync::Arc;

use libwebp_sys as ffi;

/// Why libwebp refused a file.
#[derive(Debug, PartialEq, Eq)]
pub struct Error(pub &'static str);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Error {}

/// What a file's header says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// The canvas width in pixels.
    pub width: u32,
    /// The canvas height in pixels.
    pub height: u32,
    /// Whether the file is flagged as an animation.
    pub animated: bool,
}

/// Reads the header of WebP `bytes`.
///
/// # Errors
///
/// If it isn't a WebP header or is cut off.
pub fn info(bytes: &[u8]) -> Result<Info, Error> {
    const BAD: Error = Error("not a valid WebP header");
    let mut features = MaybeUninit::<ffi::WebPBitstreamFeatures>::zeroed();
    // SAFETY: the pointer and length are those of `bytes`, and `features` is writable.
    // All zeros is a valid value of this plain C struct.
    let (status, features) = unsafe {
        let status = ffi::WebPGetFeatures(bytes.as_ptr(), bytes.len(), features.as_mut_ptr());
        (status, features.assume_init())
    };
    if status != ffi::VP8StatusCode::VP8_STATUS_OK {
        return Err(BAD);
    }
    Ok(Info {
        width: u32::try_from(features.width).map_err(|_| BAD)?,
        height: u32::try_from(features.height).map_err(|_| BAD)?,
        animated: features.has_animation != 0,
    })
}

/// Decodes a still image to its width, height and straight RGBA pixels.
///
/// # Errors
///
/// If the file is damaged or an animation, or there isn't enough memory.
pub fn decode_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), Error> {
    const TOO_LARGE: Error = Error("image too large");
    /// The largest side a still can have (14 bits). Only a file without a picture claims
    /// more, and would get gigabytes of memory for it.
    const MAX_SIDE: u32 = 1 << 14;
    let Info { width, height, .. } = info(bytes)?;
    if width.max(height) > MAX_SIDE {
        return Err(TOO_LARGE);
    }
    let stride = c_int::try_from(u64::from(width) * 4).map_err(|_| TOO_LARGE)?;
    let len = usize::try_from(u64::from(width) * u64::from(height) * 4).map_err(|_| TOO_LARGE)?;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(len).map_err(|_| TOO_LARGE)?;
    rgba.resize(len, 0);
    // SAFETY: the pointers and lengths are those of live buffers; libwebp writes only
    // within the given output size and reports an error otherwise.
    let out = unsafe {
        ffi::WebPDecodeRGBAInto(
            bytes.as_ptr(),
            bytes.len(),
            rgba.as_mut_ptr(),
            rgba.len(),
            stride,
        )
    };
    if out.is_null() {
        return Err(Error("damaged WebP image"));
    }
    Ok((width, height, rgba))
}

/// Decodes an animation frame by frame.
pub struct AnimDecoder {
    raw: NonNull<ffi::WebPAnimDecoder>,
    /// The bytes of one canvas.
    canvas_len: usize,
    size: (u32, u32),
    /// libwebp keeps a pointer into these bytes.
    _bytes: Arc<[u8]>,
}

// SAFETY: libwebp's decoder has no ties to the thread that made it (`use_threads` is
// off), and `AnimDecoder` is its only owner.
unsafe impl Send for AnimDecoder {}

impl AnimDecoder {
    /// Opens an animation.
    ///
    /// # Errors
    ///
    /// If the file is damaged or cut off, or there isn't enough memory.
    pub fn new(bytes: Arc<[u8]>) -> Result<Self, Error> {
        const BAD: Error = Error("damaged WebP animation");
        let data = ffi::WebPData {
            bytes: bytes.as_ptr(),
            size: bytes.len(),
        };
        let mut options = MaybeUninit::<ffi::WebPAnimDecoderOptions>::zeroed();
        // SAFETY: `options` is writable, and all zeros is a valid value of it (the color
        // mode 0 is `MODE_RGB`). `data` describes `bytes`, which the returned decoder
        // keeps alive; the structs themselves are read during the calls only.
        let raw = unsafe {
            if ffi::WebPAnimDecoderOptionsInit(options.as_mut_ptr()) == 0 {
                return Err(Error("libwebp version mismatch"));
            }
            let mut options = options.assume_init();
            options.color_mode = ffi::WEBP_CSP_MODE::MODE_RGBA;
            options.use_threads = 0;
            ffi::WebPAnimDecoderNew(&raw const data, &raw const options)
        };
        let raw = NonNull::new(raw).ok_or(BAD)?;
        let mut decoder = Self {
            raw,
            canvas_len: 0,
            size: (0, 0),
            _bytes: bytes,
        };
        let mut info = ffi::WebPAnimInfo::default();
        // SAFETY: the decoder is live and `info` is writable.
        if unsafe { ffi::WebPAnimDecoderGetInfo(raw.as_ptr(), &raw mut info) } == 0 {
            return Err(BAD);
        }
        decoder.size = (info.canvas_width, info.canvas_height);
        let len = u64::from(info.canvas_width) * u64::from(info.canvas_height) * 4;
        decoder.canvas_len = usize::try_from(len).map_err(|_| BAD)?;
        Ok(decoder)
    }

    /// The canvas width and height.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Whether [`Self::next_frame`] has another frame to decode.
    #[must_use]
    pub fn has_next(&self) -> bool {
        // SAFETY: the decoder is live.
        unsafe { ffi::WebPAnimDecoderHasMoreFrames(self.raw.as_ptr()) != 0 }
    }

    /// The next whole canvas in straight RGBA and when it ends, in milliseconds from the
    /// start of the loop; `None` after the last frame.
    ///
    /// # Errors
    ///
    /// If the frame is damaged.
    pub fn next_frame(&mut self) -> Result<Option<(&[u8], u32)>, Error> {
        if !self.has_next() {
            return Ok(None);
        }
        let raw = self.raw.as_ptr();
        let mut canvas = ptr::null_mut();
        let mut end: c_int = 0;
        // SAFETY: the decoder is live and both out pointers are writable.
        let ok = unsafe { ffi::WebPAnimDecoderGetNext(raw, &raw mut canvas, &raw mut end) };
        if ok == 0 || canvas.is_null() {
            return Err(Error("damaged WebP frame"));
        }
        // SAFETY: on success libwebp gives a canvas of width * height * 4 bytes, valid
        // until its next call on this decoder; the returned borrow of `self` rules that
        // out.
        let canvas = unsafe { slice::from_raw_parts(canvas, self.canvas_len) };
        Ok(Some((canvas, u32::try_from(end).unwrap_or(0))))
    }

    /// Starts over from the first frame.
    pub fn reset(&mut self) {
        // SAFETY: the decoder is live.
        unsafe { ffi::WebPAnimDecoderReset(self.raw.as_ptr()) };
    }
}

impl Drop for AnimDecoder {
    fn drop(&mut self) {
        // SAFETY: the decoder is live and never used again.
        unsafe { ffi::WebPAnimDecoderDelete(self.raw.as_ptr()) };
    }
}
