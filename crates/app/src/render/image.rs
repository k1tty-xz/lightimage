//! Decoded images on the GPU, keyed by the decode request that produced them.

use std::collections::HashMap;

use lightimage_core::effect::RequestId;
use lightimage_formats::pixels::{CpuImage, check_layout};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_NONE, ID2D1Bitmap1, ID2D1DeviceContext,
};
use windows::core::Result;

use super::{bitmap_properties, pixel_size};

/// The uploaded bitmaps. They belong to the renderer's device and go with it.
pub(crate) struct BitmapStore {
    dc: ID2D1DeviceContext,
    bitmaps: HashMap<RequestId, ID2D1Bitmap1>,
}

impl BitmapStore {
    pub(crate) fn new(dc: ID2D1DeviceContext) -> Self {
        Self {
            dc,
            bitmaps: HashMap::new(),
        }
    }

    /// Uploads `pixels` as the result of request `id`, then frees the CPU copy.
    ///
    /// # Errors
    ///
    /// Returns the Direct2D error if the bitmap can't be created (for example, out of
    /// video memory, or larger than [`Self::max_texture_size`]).
    ///
    /// # Panics
    ///
    /// If `pbgra` isn't `4 * w * h` bytes.
    pub(crate) fn insert(&mut self, id: RequestId, pixels: CpuImage) -> Result<()> {
        check_layout(&pixels);
        let properties = bitmap_properties(D2D1_BITMAP_OPTIONS_NONE);
        let size = D2D_SIZE_U {
            width: pixels.size.w,
            height: pixels.size.h,
        };
        // SAFETY: `check_layout` made sure `pbgra` holds exactly `h` rows of `4 * w`
        // bytes. Direct2D reads them during the call only.
        let bitmap = unsafe {
            self.dc.CreateBitmap(
                size,
                Some(pixels.pbgra.as_ptr().cast()),
                4 * pixels.size.w,
                &raw const properties,
            )?
        };
        drop(pixels);
        self.bitmaps.insert(id, bitmap);
        Ok(())
    }

    /// Replaces the pixels of request `id`'s bitmap with `pixels`.
    ///
    /// # Errors
    ///
    /// Returns `E_INVALIDARG` if there is no such bitmap or it has another size, or the
    /// Direct2D error.
    ///
    /// # Panics
    ///
    /// If `pbgra` isn't `4 * w * h` bytes.
    pub(crate) fn update(&mut self, id: RequestId, pixels: &CpuImage) -> Result<()> {
        check_layout(pixels);
        let bitmap = self.bitmaps.get(&id).ok_or(E_INVALIDARG)?;
        if pixel_size(bitmap) != pixels.size {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: the bitmap is `w` x `h` pixels of 4 bytes, and `check_layout` made sure
        // `pbgra` holds exactly that. Direct2D reads it during the call only.
        unsafe { bitmap.CopyFromMemory(None, pixels.pbgra.as_ptr().cast(), 4 * pixels.size.w) }
    }

    /// Frees the bitmap of request `id`, if there is one.
    pub(crate) fn remove(&mut self, id: RequestId) {
        self.bitmaps.remove(&id);
    }

    /// The largest width or height a bitmap can have on this device.
    #[must_use]
    pub(crate) fn max_texture_size(&self) -> u32 {
        // SAFETY: a plain query on our device context.
        unsafe { self.dc.GetMaximumBitmapSize() }
    }

    pub(crate) fn get(&self, id: RequestId) -> Option<&ID2D1Bitmap1> {
        self.bitmaps.get(&id)
    }
}
