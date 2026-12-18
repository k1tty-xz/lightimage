//! Shell operations on the open file: the clipboard and File Explorer.
//!
//! All of these run on the UI thread, which is apartment-threaded.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use lightimage_formats::pixels::{CpuImage, unpremultiply};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalReAlloc, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIBV5, CF_UNICODETEXT};
use windows::Win32::UI::ColorSystem::LCS_sRGB;
use windows::Win32::UI::Shell::{ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName};
use windows::core::{HSTRING, w};

use crate::size_of_u32;

/// `LCS_GM_IMAGES` (wingdi.h): perceptual rendering intent, for photographs.
const LCS_GM_IMAGES: u32 = 4;

/// Opens File Explorer on the folder of `path` with the file selected.
///
/// # Errors
///
/// Returns the shell's error.
pub fn show_in_explorer(path: &Path) -> windows::core::Result<()> {
    let mut pidl = std::ptr::null_mut();
    // SAFETY: COM is initialized on this thread; the path string outlives the call.
    // SHParseDisplayName has no MAX_PATH limit. On success the ID list is ours and
    // freed with ILFree after its last use.
    unsafe {
        SHParseDisplayName(&HSTRING::from(path), None, &raw mut pidl, 0, None)?;
        // With no item array, the ID list is the one item to select.
        let result = SHOpenFolderAndSelectItems(pidl, None, 0);
        ILFree(Some(pidl));
        result
    }
}

/// Puts `path` on the clipboard as text.
///
/// # Errors
///
/// Returns the system's error, as when another window has the clipboard open.
pub fn copy_path(hwnd: HWND, path: &Path) -> windows::core::Result<()> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut text = Global::alloc(wide.len() * 2)?;
    text.with_bytes(|out| {
        for (out, c) in out.as_chunks_mut::<2>().0.iter_mut().zip(&wide) {
            *out = c.to_le_bytes();
        }
    })?;
    with_clipboard(hwnd, || put(u32::from(CF_UNICODETEXT.0), text))
}

/// A block of global memory (`GlobalAlloc` with `GMEM_MOVEABLE`) that is freed when
/// dropped, unless [`Global::into_raw`] hands it to the system.
pub struct Global {
    mem: HGLOBAL,
    /// The bytes in use: what was asked of `GlobalAlloc`, which may have rounded up.
    len: usize,
}

// SAFETY: an HGLOBAL is a handle to process-wide memory, not tied to the thread that
// allocated it. `Global` is its only owner and is not `Sync`.
unsafe impl Send for Global {}

impl Global {
    /// Allocates `len` bytes.
    fn alloc(len: usize) -> windows::core::Result<Self> {
        // SAFETY: a plain allocation; the handle is owned by the returned value.
        let mem = unsafe { GlobalAlloc(GMEM_MOVEABLE, len) }?;
        Ok(Self { mem, len })
    }

    /// Takes ownership of the handle `mem`, whose first `len` bytes are in use.
    ///
    /// # Safety
    ///
    /// `mem` must be a live `GMEM_MOVEABLE` global handle that nothing else frees.
    pub(crate) unsafe fn from_raw(mem: HGLOBAL, len: usize) -> Self {
        Self { mem, len }
    }

    /// Runs `f` on the bytes, locked only while it runs.
    pub(crate) fn with_bytes<R>(
        &mut self,
        f: impl FnOnce(&mut [u8]) -> R,
    ) -> windows::core::Result<R> {
        // SAFETY: `mem` is a live handle of at least `len` bytes, locked (checked for
        // NULL) only for `f`, and `&mut self` keeps the slice unique.
        unsafe {
            let bytes = GlobalLock(self.mem);
            if bytes.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            let result = f(std::slice::from_raw_parts_mut(bytes.cast::<u8>(), self.len));
            // FALSE with no error just means the lock count reached zero.
            _ = GlobalUnlock(self.mem);
            Ok(result)
        }
    }

    /// Gives back the memory past the first `len` bytes.
    pub(crate) fn shrink_to(&mut self, len: usize) -> windows::core::Result<()> {
        // SAFETY: `mem` is live and unlocked. If this fails the old handle stays valid.
        self.mem = unsafe { GlobalReAlloc(self.mem, len, GMEM_MOVEABLE.0) }?;
        self.len = len;
        Ok(())
    }

    /// The handle, no longer freed on drop: the system owns it now.
    fn into_raw(self) -> HGLOBAL {
        let mem = self.mem;
        std::mem::forget(self);
        mem
    }
}

impl Drop for Global {
    fn drop(&mut self) {
        // SAFETY: `mem` is live and owned by this value; a locked block may be freed.
        _ = unsafe { GlobalFree(Some(self.mem)) };
    }
}

/// The two clipboard forms of an image, each in its final global memory.
pub struct ClipboardImage {
    /// A `CF_DIBV5`: [`BITMAPV5HEADER`] and the straight-alpha BGRA rows.
    pub(crate) dib: Global,
    /// The PNG file of the same pixels.
    pub(crate) png: Global,
}

/// The bytes of the [`BITMAPV5HEADER`] at the start of a `CF_DIBV5` block.
pub(crate) const DIB_HEADER_LEN: usize = size_of::<BITMAPV5HEADER>();

/// A `CF_DIBV5` block of `pixels`, as straight-alpha BGRA: the premultiplied pixels are
/// unpremultiplied straight into it, row by row, and freed on return.
///
/// # Errors
///
/// Returns the system's error if the memory can't be allocated or locked.
///
/// # Panics
///
/// If the DIB would be 4 GiB or larger. Copied images are decoded at most 16384
/// pixels a side, 1 GiB.
pub(crate) fn dib_from(pixels: CpuImage) -> windows::core::Result<Global> {
    let (w, h) = (pixels.size.w, pixels.size.h);
    let row = 4 * w as usize;
    let header = BITMAPV5HEADER {
        bV5Size: size_of_u32::<BITMAPV5HEADER>(),
        bV5Width: i32::try_from(w).expect("decoded at most 16384 wide"),
        // Negative: top-down rows, as the pixels are.
        bV5Height: -i32::try_from(h).expect("decoded at most 16384 high"),
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: u32::try_from(row * h as usize).expect("at most 1 GiB"),
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        bV5CSType: LCS_sRGB.0.cast_unsigned(),
        bV5Intent: LCS_GM_IMAGES,
        ..BITMAPV5HEADER::default()
    };
    let mut dib = Global::alloc(DIB_HEADER_LEN + row * h as usize)?;
    dib.with_bytes(|out| {
        let (head, bits) = out.split_at_mut(DIB_HEADER_LEN);
        // SAFETY: BITMAPV5HEADER is plain data without padding (only 4-byte and
        // paired 2-byte fields), so all its `DIB_HEADER_LEN` bytes are initialized.
        head.copy_from_slice(unsafe {
            std::slice::from_raw_parts((&raw const header).cast::<u8>(), DIB_HEADER_LEN)
        });
        let rows = pixels.pbgra.chunks_exact(row);
        for (out, src) in bits.chunks_exact_mut(row).zip(rows) {
            out.copy_from_slice(src);
            unpremultiply(out);
        }
    })?;
    // Freed here, before the caller encodes the PNG.
    drop(pixels);
    Ok(dib)
}

/// Puts an image on the clipboard as a PNG (the registered "PNG" format, which keeps
/// transparency for apps that read it) and as a 32bpp `CF_DIBV5` with an alpha mask.
/// On success the system owns the memory; on any failure it is freed.
///
/// # Errors
///
/// Returns the system's error, as when another window has the clipboard open.
pub fn copy_image(hwnd: HWND, image: ClipboardImage) -> windows::core::Result<()> {
    // SAFETY: a static wide string. Registering a format already registered returns
    // its existing id.
    let png_format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    if png_format == 0 {
        return Err(windows::core::Error::from_thread());
    }
    let ClipboardImage { dib, png } = image;
    with_clipboard(hwnd, || {
        put(png_format, png)?;
        put(u32::from(CF_DIBV5.0), dib)
    })
}

/// Opens and empties the clipboard for `hwnd`, which then owns it, runs `fill`, and
/// closes the clipboard again.
fn with_clipboard(
    hwnd: HWND,
    fill: impl FnOnce() -> windows::core::Result<()>,
) -> windows::core::Result<()> {
    // SAFETY: our own window, on its thread. A window (not NULL) must open it, or
    // EmptyClipboard leaves no owner and SetClipboardData fails.
    unsafe { OpenClipboard(Some(hwnd)) }?;
    // SAFETY: the clipboard is open, on this thread.
    let result = unsafe { EmptyClipboard() }.and_then(|()| fill());
    // SAFETY: closes the clipboard opened above; every buffer put is unlocked.
    let closed = unsafe { CloseClipboard() };
    result.and(closed)
}

/// Puts `mem` on the open clipboard as `format`. If that fails, `mem` is freed.
fn put(format: u32, mem: Global) -> windows::core::Result<()> {
    // SAFETY: `mem` is a live GMEM_MOVEABLE handle, unlocked. Once SetClipboardData
    // succeeds the system owns it, so it is released from `Global` only then.
    unsafe { SetClipboardData(format, Some(HANDLE(mem.mem.0))) }?;
    mem.into_raw();
    Ok(())
}
