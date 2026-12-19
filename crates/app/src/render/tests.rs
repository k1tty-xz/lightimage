//! The drawing checked pixel by pixel, offscreen on the WARP software rasterizer.
//!
//! Each test draws into a target bitmap, copies it with `CopyFromBitmap` into a bitmap
//! made with `CPU_READ | CANNOT_DRAW` (the only flags `CPU_READ` combines with, and the
//! only way such a bitmap is filled), then reads it through `ID2D1Bitmap1::Map`, row by
//! row at the mapped pitch.
//! - <https://learn.microsoft.com/en-us/windows/win32/api/d2d1_1/ne-d2d1_1-d2d1_bitmap_options>
//! - <https://learn.microsoft.com/en-us/windows/win32/api/d2d1/nf-d2d1-id2d1bitmap-copyfrombitmap>
//! - <https://learn.microsoft.com/en-us/windows/win32/api/d2d1_1/nf-d2d1_1-id2d1bitmap1-map>

use lightimage_core::chrome::Layout;
use lightimage_core::geometry::Size;
use lightimage_formats::pixels::CpuImage;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_NONE,
    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_MAP_OPTIONS_READ,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

use super::chrome::CHECKER;
use super::overlay::premultiplied_bgra;
use super::*;

const DPIS: [f32; 4] = [96.0, 120.0, 144.0, 192.0];
const ROTATIONS: [Rotation; 4] = [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270];

type Bgra = [u8; 4];

/// A Direct2D context on a WARP device, drawing into a `size` target bitmap.
struct Canvas {
    dc: ID2D1DeviceContext,
    target: ID2D1Bitmap1,
    readback: ID2D1Bitmap1,
    size: PixelSize,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Self {
        let mut device = None;
        // SAFETY: plain COM object creation; the out pointer is a valid local.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                None,
            )
            .unwrap();
            let dxgi: IDXGIDevice3 = device.unwrap().cast().unwrap();
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let dc = factory
                .CreateDevice(&dxgi)
                .unwrap()
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .unwrap();
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let target = bitmap(&dc, w, h, None, D2D1_BITMAP_OPTIONS_TARGET);
            let readback = bitmap(
                &dc,
                w,
                h,
                None,
                D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            );
            dc.SetTarget(&target);
            Self {
                dc,
                target,
                readback,
                size: PixelSize { w, h },
            }
        }
    }

    /// Clears to transparent at `dpi`, runs `draw` between `BeginDraw` and `EndDraw`,
    /// and returns the pixels, row by row.
    fn draw(&self, dpi: f32, draw: impl FnOnce(&ID2D1DeviceContext)) -> Vec<Bgra> {
        // SAFETY: drawing and mapping on our own live objects. The mapped rect holds
        // `h` rows of `pitch` bytes, each starting with `w` BGRA pixels; it is read
        // before `Unmap`.
        unsafe {
            self.dc.SetDpi(dpi, dpi);
            self.dc.BeginDraw();
            self.dc.Clear(Some(&TRANSPARENT));
            draw(&self.dc);
            self.dc.EndDraw(None, None).unwrap();
            self.readback
                .CopyFromBitmap(None, &self.target, None)
                .unwrap();
            let mapped = self.readback.Map(D2D1_MAP_OPTIONS_READ).unwrap();
            let (w, h) = (self.size.w as usize, self.size.h as usize);
            let mut pixels = Vec::with_capacity(w * h);
            for row in 0..h {
                let line =
                    std::slice::from_raw_parts(mapped.bits.add(row * mapped.pitch as usize), 4 * w);
                pixels.extend_from_slice(line.as_chunks().0);
            }
            self.readback.Unmap().unwrap();
            pixels
        }
    }

    /// A 96-DPI premultiplied bitmap of `w × h` `pixels`.
    fn image(&self, w: u32, h: u32, pixels: &[Bgra]) -> ID2D1Bitmap1 {
        bitmap(
            &self.dc,
            w,
            h,
            Some(pixels.as_flattened()),
            D2D1_BITMAP_OPTIONS_NONE,
        )
    }
}

fn bitmap(
    dc: &ID2D1DeviceContext,
    w: u32,
    h: u32,
    pixels: Option<&[u8]>,
    options: D2D1_BITMAP_OPTIONS,
) -> ID2D1Bitmap1 {
    let properties = bitmap_properties(options);
    if let Some(pixels) = pixels {
        assert_eq!(pixels.len(), (4 * w * h) as usize);
    }
    // SAFETY: `pixels`, when given, holds `h` rows of `4 * w` bytes; it and
    // `properties` outlive the call.
    unsafe {
        dc.CreateBitmap(
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            pixels.map(|p| p.as_ptr().cast()),
            4 * w,
            &raw const properties,
        )
        .unwrap()
    }
}

/// `width × height` opaque pixels of seeded noise (xorshift32).
fn noise(width: u32, height: u32, mut seed: u32) -> Vec<Bgra> {
    (0..width * height)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let [b, g, r, _] = seed.to_le_bytes();
            [b, g, r, 255]
        })
        .collect()
}

/// `pixels` (`w × h`) turned clockwise by `rotation`, with the turned size.
fn turned(pixels: &[Bgra], w: u32, h: u32, rotation: Rotation) -> (Vec<Bgra>, u32, u32) {
    let (tw, th) = match rotation {
        Rotation::R0 | Rotation::R180 => (w, h),
        Rotation::R90 | Rotation::R270 => (h, w),
    };
    let mut out = vec![[0; 4]; pixels.len()];
    for ((u, v), &pixel) in coords(w, h).zip(pixels) {
        let (x, y) = match rotation {
            Rotation::R0 => (u, v),
            Rotation::R90 => (h - 1 - v, u),
            Rotation::R180 => (w - 1 - u, h - 1 - v),
            Rotation::R270 => (v, w - 1 - u),
        };
        out[(y * tw + x) as usize] = pixel;
    }
    (out, tw, th)
}

/// Every (x, y) of a `w × h` image, row by row.
fn coords(w: u32, h: u32) -> impl Iterator<Item = (u32, u32)> {
    (0..h).flat_map(move |y| (0..w).map(move |x| (x, y)))
}

/// A `size` canvas of transparent pixels with `image` (`w × h`) at (`x`, `y`).
fn placed(size: PixelSize, image: &[Bgra], (x, y, w, h): (u32, u32, u32, u32)) -> Vec<Bgra> {
    let mut out = vec![[0; 4]; (size.w * size.h) as usize];
    for row in 0..h {
        for col in 0..w {
            out[((y + row) * size.w + x + col) as usize] = image[(row * w + col) as usize];
        }
    }
    out
}

/// Panics with the number of differing pixels and the first few, if any.
fn assert_pixels(actual: &[Bgra], expected: &[Bgra], width: u32, what: &str) {
    let height = (actual.len() / width as usize).try_into().unwrap();
    let wrong: Vec<_> = coords(width, height)
        .zip(actual.iter().zip(expected))
        .filter(|(_, (a, e))| a != e)
        .map(|((x, y), (a, e))| (x, y, *a, *e))
        .collect();
    assert!(
        wrong.is_empty(),
        "{what}: {} pixels differ; first (x, y, got, want): {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(5)]
    );
}

fn rect(x: u32, y: u32, w: u32, h: u32) -> Rect {
    Rect {
        x: x as f32,
        y: y as f32,
        w: w as f32,
        h: h as f32,
    }
}

const SRC_W: u32 = 37;
const SRC_H: u32 = 23;
const AT: (u32, u32) = (13, 7);

#[test]
fn one_to_one_at_every_dpi_and_rotation() {
    let canvas = Canvas::new(64, 64);
    let source = noise(SRC_W, SRC_H, 0x1234_5678);
    let image = canvas.image(SRC_W, SRC_H, &source);
    for dpi in DPIS {
        for rotation in ROTATIONS {
            let (turned, tw, th) = turned(&source, SRC_W, SRC_H, rotation);
            let dest = (AT.0, AT.1, tw, th);
            let actual = canvas.draw(dpi, |dc| {
                // SAFETY: inside BeginDraw/EndDraw; the bitmap is on this device.
                unsafe {
                    draw_image(
                        dc,
                        &image,
                        rect(0, 0, 64, 64),
                        rect(dest.0, dest.1, tw, th),
                        rotation,
                        None,
                        dpi,
                    );
                }
            });
            let expected = placed(canvas.size, &turned, dest);
            assert_pixels(
                &actual,
                &expected,
                canvas.size.w,
                &format!("{dpi} DPI, {rotation:?}"),
            );
        }
    }
}

#[test]
fn zoomed_image_stays_out_of_the_title_bar() {
    let canvas = Canvas::new(64, 64);
    let image = canvas.image(1, 1, &[[0x10, 0x20, 0x30, 0xFF]]);
    let checkerboard = Checkerboard::new(&canvas.dc).unwrap();
    let title_bar = 20;
    // Zoomed in: larger than the canvas on every side.
    let dest = Rect {
        x: -50.0,
        y: -50.0,
        w: 200.0,
        h: 200.0,
    };
    for dpi in DPIS {
        for rotation in ROTATIONS {
            let actual = canvas.draw(dpi, |dc| {
                // SAFETY: inside BeginDraw/EndDraw; every resource is on this device.
                unsafe {
                    let area = rect(0, title_bar, 64, 64 - title_bar);
                    draw_image(dc, &image, area, dest, rotation, Some(&checkerboard), dpi);
                }
            });
            for ((x, y), [.., alpha]) in coords(64, 64).zip(actual) {
                let expected = if y < title_bar { 0 } else { 0xFF };
                assert_eq!(alpha, expected, "({x}, {y}) at {dpi} DPI, {rotation:?}");
            }
        }
    }
}

#[test]
fn opaque_image_never_shows_the_checkerboard() {
    let canvas = Canvas::new(64, 48);
    let source = noise(SRC_W, SRC_H, 0x9E37_79B9);
    let image = canvas.image(SRC_W, SRC_H, &source);
    let checkerboard = Checkerboard::new(&canvas.dc).unwrap();
    let dest = (AT.0, AT.1, SRC_W, SRC_H);
    for dpi in DPIS {
        let actual = canvas.draw(dpi, |dc| {
            // SAFETY: inside BeginDraw/EndDraw; bitmap and checkerboard are on this device.
            unsafe {
                draw_image(
                    dc,
                    &image,
                    rect(0, 0, canvas.size.w, canvas.size.h),
                    rect(AT.0, AT.1, SRC_W, SRC_H),
                    Rotation::R0,
                    Some(&checkerboard),
                    dpi,
                );
            }
        });
        let expected = placed(canvas.size, &source, dest);
        assert_pixels(&actual, &expected, canvas.size.w, &format!("{dpi} DPI"));
    }
}

#[test]
fn transparent_pixels_show_the_checkerboard_only_there() {
    let canvas = Canvas::new(64, 48);
    // Every third pixel transparent, the rest opaque noise.
    let mut source = noise(SRC_W, SRC_H, 0x0BAD_F00D);
    for (i, pixel) in source.iter_mut().enumerate() {
        if i % 3 == 0 {
            *pixel = [0; 4];
        }
    }
    let image = canvas.image(SRC_W, SRC_H, &source);
    let checkerboard = Checkerboard::new(&canvas.dc).unwrap();
    let squares = CHECKER.map(premultiplied_bgra);
    for dpi in DPIS {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a whole number of pixels at each of these DPIs"
        )]
        let square = (CHECKER_DIP * dpi / 96.0) as u32;
        let shown: Vec<Bgra> = coords(SRC_W, SRC_H)
            .zip(&source)
            .map(|((x, y), &pixel)| {
                if pixel[3] == 0 {
                    squares[((x / square + y / square) % 2) as usize]
                } else {
                    pixel
                }
            })
            .collect();
        let actual = canvas.draw(dpi, |dc| {
            // SAFETY: inside BeginDraw/EndDraw; bitmap and checkerboard are on this device.
            unsafe {
                draw_image(
                    dc,
                    &image,
                    rect(0, 0, canvas.size.w, canvas.size.h),
                    rect(AT.0, AT.1, SRC_W, SRC_H),
                    Rotation::R0,
                    Some(&checkerboard),
                    dpi,
                );
            }
        });
        let expected = placed(canvas.size, &shown, (AT.0, AT.1, SRC_W, SRC_H));
        assert_pixels(&actual, &expected, canvas.size.w, &format!("{dpi} DPI"));
    }
}

#[test]
fn panes_leave_the_photo_outside_them_untouched() {
    let (width, height) = (800, 480);
    let canvas = Canvas::new(width, height);
    let source = noise(width, height, 0xC0FF_EE00);
    let image = canvas.image(width, height, &source);
    let text = Text::new().unwrap();
    // SAFETY: plain object creation on our live context.
    let brush = unsafe {
        canvas
            .dc
            .CreateSolidColorBrush(&chrome::TEXT.into(), None)
            .unwrap()
    };
    for dpi in DPIS {
        let scale = 96.0 / dpi;
        let frame = Frame {
            title: String::new(),
            position: None,
            image: None,
            message: None,
            controls: None,
            info: None,
            notice: Some("Image copied".to_owned()),
            layout: Layout::new(
                Size {
                    w: width as f32,
                    h: height as f32,
                },
                dpi / 96.0,
            ),
        };
        let panes = PaneBuilder {
            text: &text,
            layout: &frame.layout,
            pressed: None,
            title_h: 0.0,
            scale,
        }
        .panes(&frame)
        .unwrap();
        assert_eq!(panes.len(), 1);
        let dest = rect(0, 0, width, height);
        let actual = canvas.draw(dpi, |dc| {
            // SAFETY: inside BeginDraw/EndDraw; every resource is on this device.
            unsafe {
                draw_image(dc, &image, dest, dest, Rotation::R0, None, dpi);
                draw_panes(dc, &brush, &panes, scale);
            }
        });

        // The pane's bounds in pixels, grown by one pixel for its antialiased edge.
        let bounds = panes[0].shape.rect;
        let (left, top, right, bottom) = (
            bounds.left / scale - 1.0,
            bounds.top / scale - 1.0,
            bounds.right / scale + 1.0,
            bounds.bottom / scale + 1.0,
        );
        let (mut near, mut changed) = (0, 0);
        let expected: Vec<Bgra> = coords(width, height)
            .zip(actual.iter().zip(&source))
            .map(|((x, y), (&drawn, &photo))| {
                let (x, y) = (x as f32, y as f32);
                if x + 1.0 > left && x < right && y + 1.0 > top && y < bottom {
                    // Anything goes on the pane and its edge.
                    near += 1;
                    changed += usize::from(drawn != photo);
                    drawn
                } else {
                    photo
                }
            })
            .collect();
        assert!(changed > near / 2, "{dpi} DPI: the pane didn't draw");
        assert_pixels(&actual, &expected, width, &format!("{dpi} DPI"));
    }
}

/// Where the bitmap point (`u`, `v`) lands under `m`.
fn apply(m: Matrix3x2, (u, v): (f32, f32)) -> (f32, f32) {
    (u * m.M11 + v * m.M21 + m.M31, u * m.M12 + v * m.M22 + m.M32)
}

#[test]
fn image_transform_maps_corners_for_every_rotation() {
    let dest = Rect {
        x: 10.0,
        y: 20.0,
        w: 120.0,
        h: 80.0,
    };
    let (left, top, right, bottom) = (10.0, 20.0, 130.0, 100.0);
    // Turned a quarter, a 40 × 60 bitmap fills the 120 × 80 dest at 2×.
    let wide = PixelSize { w: 60, h: 40 };
    let tall = PixelSize { w: 40, h: 60 };
    // The bitmap's top-left, top-right, bottom-right and bottom-left corners.
    for (rotation, bitmap, expected) in [
        (
            Rotation::R0,
            wide,
            [(left, top), (right, top), (right, bottom), (left, bottom)],
        ),
        (
            Rotation::R90,
            tall,
            [(right, top), (right, bottom), (left, bottom), (left, top)],
        ),
        (
            Rotation::R180,
            wide,
            [(right, bottom), (left, bottom), (left, top), (right, top)],
        ),
        (
            Rotation::R270,
            tall,
            [(left, bottom), (left, top), (right, top), (right, bottom)],
        ),
    ] {
        let m = image_transform(dest, rotation, bitmap);
        let (w, h) = (bitmap.w as f32, bitmap.h as f32);
        let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|c| apply(m, c));
        assert_eq!(corners, expected, "{rotation:?}");
    }
}

/// A 2 × 2 (or `w` × 2) opaque image of one color.
fn solid(w: u32, color: Bgra) -> CpuImage {
    CpuImage::packed(PixelSize { w, h: 2 }, color.repeat(2 * w as usize))
}

#[test]
fn update_replaces_a_bitmaps_pixels_or_changes_nothing() {
    const RED: Bgra = [0, 0, 255, 255];
    const BLUE: Bgra = [255, 0, 0, 255];
    let canvas = Canvas::new(2, 2);
    let mut store = BitmapStore::new(canvas.dc.clone());
    let shown = |store: &BitmapStore| {
        let bitmap = store.get(1).unwrap();
        // SAFETY: draws our own live bitmap between `BeginDraw` and `EndDraw`.
        canvas.draw(96.0, |dc| unsafe {
            dc.DrawBitmap(
                bitmap,
                None,
                1.0,
                D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
                None,
            );
        })
    };
    store.insert(1, solid(2, RED)).unwrap();
    assert_eq!(shown(&store), [RED; 4]);
    store.update(1, &solid(2, BLUE)).unwrap();
    assert_eq!(shown(&store), [BLUE; 4]);
    assert!(store.update(1, &solid(3, RED)).is_err());
    assert!(store.update(9, &solid(2, RED)).is_err());
    assert_eq!(shown(&store), [BLUE; 4]);
}
