//! The clipboard, against a message-only window and temp files.
#![cfg(windows)]

use std::path::Path;
use std::sync::Mutex;

use image::{ImageFormat, Rgba, RgbaImage};
use lightimage::clipboard_image;
use lightimage::shell::{copy_image, copy_path};
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::BITMAPV5HEADER;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIBV5, CF_UNICODETEXT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::w;

/// The clipboard is one per session: tests that use it take turns.
static CLIPBOARD: Mutex<()> = Mutex::new(());

/// A message-only window on this thread, to own the clipboard, with COM initialized.
fn window() -> HWND {
    // SAFETY: joins this test thread to an STA, as the UI thread is; then creates a
    // message-only window of the system's STATIC class on it.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .expect("CoInitializeEx");
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
        .expect("message-only window")
    }
}

/// The bytes of clipboard format `format`.
fn read_clipboard(hwnd: HWND, format: u32) -> Vec<u8> {
    // SAFETY: opens the clipboard for this thread's window and copies out the data of
    // a format it holds, locked only while it is read; then closes it again.
    unsafe {
        OpenClipboard(Some(hwnd)).expect("OpenClipboard");
        let mem = HGLOBAL(GetClipboardData(format).expect("GetClipboardData").0);
        let ptr = GlobalLock(mem).cast::<u8>();
        assert!(!ptr.is_null());
        let bytes = std::slice::from_raw_parts(ptr, GlobalSize(mem)).to_vec();
        _ = GlobalUnlock(mem);
        CloseClipboard().expect("CloseClipboard");
        bytes
    }
}

fn close(hwnd: HWND) {
    // SAFETY: destroys this thread's own window.
    unsafe { DestroyWindow(hwnd) }.expect("DestroyWindow");
}

#[test]
fn copy_path_roundtrip() {
    let _turn = CLIPBOARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let hwnd = window();
    let path = Path::new(r"C:\Pictures\été 2026\a b.png");
    copy_path(hwnd, path).expect("copy_path");
    let bytes = read_clipboard(hwnd, u32::from(CF_UNICODETEXT.0));
    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| u16::from_le_bytes(b))
        .take_while(|&c| c != 0)
        .collect();
    assert_eq!(String::from_utf16(&wide).unwrap(), path.to_str().unwrap());
    close(hwnd);
}

/// Whether two channel values are within the rounding of premultiplying and back.
fn near(a: u8, b: u8) -> bool {
    a.abs_diff(b) <= 2
}

#[test]
fn copy_image_has_png_and_dibv5() {
    let _turn = CLIPBOARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let hwnd = window();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    let mut img = RgbaImage::from_pixel(3, 2, Rgba([10, 20, 30, 255]));
    img.put_pixel(0, 0, Rgba([200, 100, 50, 128]));
    img.put_pixel(2, 1, Rgba([0, 0, 0, 0]));
    img.save_with_format(&path, ImageFormat::Png).unwrap();

    let image = clipboard_image(&path).expect("clipboard_image");
    copy_image(hwnd, image).expect("copy_image");

    // SAFETY: a static wide string.
    let png_format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    let png = read_clipboard(hwnd, png_format);
    // Exactly the PNG: no unused memory from the stream's growth after its IEND chunk.
    assert!(png.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]));
    let decoded = image::load_from_memory_with_format(&png, ImageFormat::Png)
        .expect("a PNG")
        .to_rgba8();
    assert_eq!(decoded.dimensions(), (3, 2));
    let p = decoded.get_pixel(0, 0).0;
    assert!(
        near(p[0], 200) && near(p[1], 100) && near(p[2], 50) && p[3] == 128,
        "{p:?}"
    );
    assert_eq!(decoded.get_pixel(1, 1).0, [10, 20, 30, 255]);

    let dib = read_clipboard(hwnd, u32::from(CF_DIBV5.0));
    let header_size = size_of::<BITMAPV5HEADER>();
    assert!(dib.len() >= header_size + 3 * 2 * 4);
    // SAFETY: the buffer is at least a BITMAPV5HEADER long; it is read unaligned.
    let header = unsafe { dib.as_ptr().cast::<BITMAPV5HEADER>().read_unaligned() };
    assert_eq!(header.bV5Size as usize, header_size);
    assert_eq!((header.bV5Width, header.bV5Height), (3, -2));
    assert_eq!(header.bV5BitCount, 32);
    assert_eq!(header.bV5Compression.0, 3); // BI_BITFIELDS
    assert_eq!(
        (
            header.bV5RedMask,
            header.bV5GreenMask,
            header.bV5BlueMask,
            header.bV5AlphaMask
        ),
        (0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000)
    );
    let bits = &dib[header_size..];
    // Top-down: the first pixel is the top left one, straight BGRA.
    let first = &bits[..4];
    assert!(
        near(first[0], 50) && near(first[1], 100) && near(first[2], 200) && first[3] == 128,
        "{first:?}"
    );
    assert_eq!(&bits[4..8], [30, 20, 10, 255]);
    assert_eq!(&bits[20..24], [0, 0, 0, 0]);
    close(hwnd);
}
