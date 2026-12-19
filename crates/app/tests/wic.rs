//! WIC decoding against fixtures generated into a temp dir.
#![cfg(windows)]

mod common;

use std::io::Cursor;
use std::path::{Path, PathBuf};

use common::{MAX_TEXTURE, com, formats_fixture};
use image::codecs::jpeg::JpegEncoder;
use image::{ImageEncoder, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use lightimage::wic::decode;
use lightimage::{decode_file, read_info};
use lightimage_core::event::{DecodeError, DecodedInfo};
use lightimage_core::geometry::PixelSize;
use lightimage_formats::pixels::CpuImage;

const fn size(w: u32, h: u32) -> PixelSize {
    PixelSize { w, h }
}

fn decode_ok(path: &Path, max: Option<PixelSize>, max_texture: u32) -> (CpuImage, DecodedInfo) {
    com();
    decode(path, max, max_texture).expect("decode")
}

fn write_png(dir: &Path, name: &str, img: &RgbImage) -> PathBuf {
    let path = dir.join(name);
    img.save_with_format(&path, ImageFormat::Png).expect("png");
    path
}

#[test]
fn decodes_png_to_fit() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(
        dir.path(),
        "a.png",
        &RgbImage::from_pixel(4000, 3000, Rgb([10, 20, 30])),
    );
    let (img, info) = decode_ok(&path, Some(size(1000, 1000)), MAX_TEXTURE);
    assert_eq!(img.size, size(1000, 750));
    assert_eq!(img.pbgra.len(), 4000 * 750);
    assert_eq!(info.full, size(4000, 3000));
    assert_eq!(info.decoded, size(1000, 750));
    assert!(!info.has_alpha && !img.has_alpha);
    assert_eq!(img.pixel(500, 400), [30, 20, 10, 255]);
}

#[test]
fn never_upscales() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(
        dir.path(),
        "a.png",
        &RgbImage::from_pixel(200, 100, Rgb([0, 0, 0])),
    );
    let (img, info) = decode_ok(&path, Some(size(1000, 1000)), MAX_TEXTURE);
    assert_eq!(img.size, size(200, 100));
    assert_eq!(info.full, size(200, 100));
}

#[test]
fn full_request_capped_by_max_texture() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(
        dir.path(),
        "a.png",
        &RgbImage::from_pixel(3000, 2000, Rgb([1, 2, 3])),
    );
    let (img, info) = decode_ok(&path, None, 1024);
    assert_eq!(img.size, size(1024, 683));
    assert_eq!(info.full, size(3000, 2000));
}

/// A JPEG of `img` with an EXIF APP1 holding only Orientation = `orientation`.
fn jpeg_with_orientation(img: &RgbImage, orientation: u8) -> Vec<u8> {
    let mut jpeg = Cursor::new(Vec::new());
    img.write_to(&mut jpeg, ImageFormat::Jpeg).unwrap();
    #[rustfmt::skip]
    let app1 = [
        0xFF, 0xE1, 0, 34, // APP1 marker and length (itself included).
        b'E', b'x', b'i', b'f', 0, 0,
        b'M', b'M', 0, 42, 0, 0, 0, 8, // Big-endian TIFF header; IFD0 at offset 8.
        0, 1, // One entry:
        0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0, // Orientation, SHORT, 1 value.
        0, 0, 0, 0, // No next IFD.
    ];
    with_app1(&jpeg.into_inner(), &app1)
}

/// `jpeg` with the APP1 segment `app1` right after its JFIF APP0, which must come first.
fn with_app1(jpeg: &[u8], app1: &[u8]) -> Vec<u8> {
    assert_eq!(jpeg[2..4], [0xFF, 0xE0], "the encoder writes APP0");
    let at = 4 + usize::from(u16::from_be_bytes([jpeg[4], jpeg[5]]));
    [&jpeg[..at], app1, &jpeg[at..]].concat()
}

const WHITE: [u8; 3] = [255, 255, 255];
const GREEN: [u8; 3] = [0, 255, 0];
const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

#[test]
fn applies_every_exif_orientation() {
    // Stored as quadrants of 20x10: white, green / red, blue.
    let src = RgbImage::from_fn(40, 20, |x, y| match (x < 20, y < 10) {
        (true, true) => Rgb(WHITE),
        (false, true) => Rgb(GREEN),
        (true, false) => Rgb(RED),
        (false, false) => Rgb(BLUE),
    });
    // The quadrants as shown, top-left, top-right, bottom-left, bottom-right.
    let cases = [
        (1, [WHITE, GREEN, RED, BLUE]),
        (2, [GREEN, WHITE, BLUE, RED]), // Mirrored left to right.
        (3, [BLUE, RED, GREEN, WHITE]), // Turned 180°.
        (4, [RED, BLUE, WHITE, GREEN]), // Mirrored top to bottom.
        (5, [WHITE, RED, GREEN, BLUE]), // Transposed.
        (6, [RED, WHITE, BLUE, GREEN]), // Turned 90° clockwise.
        (7, [BLUE, GREEN, RED, WHITE]), // Transversed.
        (8, [GREEN, BLUE, WHITE, RED]), // Turned 90° counterclockwise.
    ];
    let dir = tempfile::tempdir().unwrap();
    let mut wrong = Vec::new();
    for (tag, expected) in cases {
        let path = dir.path().join(format!("{tag}.jpg"));
        std::fs::write(&path, jpeg_with_orientation(&src, tag)).unwrap();
        let (img, info) = decode_ok(&path, Some(size(1000, 1000)), MAX_TEXTURE);
        let shown = if tag >= 5 { size(20, 40) } else { size(40, 20) };
        assert_eq!((info.full, img.size), (shown, shown), "tag {tag}");
        let (qw, qh) = (shown.w / 4, shown.h / 4);
        let centers = [(qw, qh), (3 * qw, qh), (qw, 3 * qh), (3 * qw, 3 * qh)];
        let got = centers.map(|(x, y)| {
            let [b, g, r, _] = img.pixel(x, y);
            [r, g, b]
        });
        let close = |a: [u8; 3], e: [u8; 3]| a.iter().zip(e).all(|(&a, e)| a.abs_diff(e) < 60);
        if !got.iter().zip(expected).all(|(&g, e)| close(g, e)) {
            wrong.push((tag, got));
        }
    }
    assert!(wrong.is_empty(), "wrong orientations: {wrong:?}");
}

#[test]
fn missing_file_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    com();
    let result = decode(
        &dir.path().join("gone.png"),
        Some(size(100, 100)),
        MAX_TEXTURE,
    );
    assert_eq!(result.err(), Some(DecodeError::NotFound));
}

#[test]
fn garbage_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bad.png");
    std::fs::write(&path, b"not a png").unwrap();
    com();
    match decode_file(&path, Some(size(100, 100)), MAX_TEXTURE) {
        Err(DecodeError::Corrupt { .. }) => {}
        other => panic!("{:?}", other.map(|decoded| decoded.info)),
    }
}

#[test]
fn unicode_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(
        dir.path(),
        "Größe – Übersicht.png",
        &RgbImage::from_pixel(8, 6, Rgb([0, 0, 0])),
    );
    let (img, _) = decode_ok(&path, Some(size(100, 100)), MAX_TEXTURE);
    assert_eq!(img.size, size(8, 6));
}

/// WIC opens no path over 260 characters by name, unless the registry allows it.
#[test]
fn long_path() {
    let dir = tempfile::tempdir().unwrap();
    let deep = (0..5).fold(dir.path().to_path_buf(), |path, _| {
        path.join("d".repeat(60))
    });
    std::fs::create_dir_all(&deep).unwrap();
    let path = write_png(&deep, "a.png", &RgbImage::from_pixel(8, 6, Rgb([0, 0, 0])));
    assert!(path.as_os_str().len() > 300);
    let (img, _) = decode_ok(&path, Some(size(100, 100)), MAX_TEXTURE);
    assert_eq!(img.size, size(8, 6));
    assert_eq!(read_info(&path).pixel_size, Some(size(8, 6)));
}

#[test]
fn transparent_png_has_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clear.png");
    RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 0]))
        .save_with_format(&path, ImageFormat::Png)
        .unwrap();
    let (img, info) = decode_ok(&path, Some(size(100, 100)), MAX_TEXTURE);
    assert!(info.has_alpha && img.has_alpha);
    assert_eq!(img.pixel(1, 1), [0, 0, 0, 0]);
}

/// A baseline JPEG of solid `rgb`, with `icc` embedded when given.
fn solid_jpeg(dir: &Path, rgb: [u8; 3], icc: Option<Vec<u8>>) -> PathBuf {
    let img = RgbImage::from_pixel(64, 64, Rgb(rgb));
    let mut jpeg = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, 95);
    if let Some(icc) = icc {
        encoder
            .set_icc_profile(icc)
            .expect("JPEG takes an ICC profile");
    }
    encoder
        .write_image(img.as_raw(), 64, 64, image::ExtendedColorType::Rgb8)
        .unwrap();
    let path = dir.join("solid.jpg");
    std::fs::write(&path, jpeg).unwrap();
    path
}

/// The RGB of the center pixel of `path`, decoded through WIC.
fn center_rgb(path: &Path) -> [u8; 3] {
    let (img, _) = decode_ok(path, Some(size(1000, 1000)), MAX_TEXTURE);
    let [b, g, r, _] = img.pixel(32, 32);
    [r, g, b]
}

fn assert_close(got: [u8; 3], want: [u8; 3]) {
    assert!(
        got.iter().zip(want).all(|(&g, w)| g.abs_diff(w) <= 3),
        "got {got:?}, want {want:?}"
    );
}

/// The ICC profile `name` from the formats fixtures.
fn icc(name: &str) -> Vec<u8> {
    std::fs::read(formats_fixture(&format!("icc/{name}"))).unwrap()
}

#[test]
fn p3_jpeg_is_converted() {
    let dir = tempfile::tempdir().unwrap();
    let path = solid_jpeg(dir.path(), [200, 100, 50], Some(icc("display-p3.icc")));
    // Display P3 [200, 100, 50] is sRGB [215, 93, 31] (computed with moxcms 0.9.2).
    assert_close(center_rgb(&path), [215, 93, 31]);
}

#[test]
fn exif_r03_jpeg_is_not_taken_as_adobe_rgb() {
    // IFD0 points to an Exif IFD with ColorSpace 0xFFFF (uncalibrated), which points
    // to an Interoperability IFD whose InteropIndex "R03" says Adobe RGB (DCF option).
    #[rustfmt::skip]
    let app1 = [
        0xFF, 0xE1, 0, 82, // APP1 marker and length (itself included).
        b'E', b'x', b'i', b'f', 0, 0,
        b'M', b'M', 0, 42, 0, 0, 0, 8, // Big-endian TIFF header; IFD0 at offset 8.
        0, 1, // IFD0, one entry:
        0x87, 0x69, 0, 4, 0, 0, 0, 1, 0, 0, 0, 26, // ExifIFD pointer, to offset 26.
        0, 0, 0, 0,
        0, 2, // Exif IFD at 26, two entries:
        0xA0, 0x01, 0, 3, 0, 0, 0, 1, 0xFF, 0xFF, 0, 0, // ColorSpace, SHORT, 0xFFFF.
        0xA0, 0x05, 0, 4, 0, 0, 0, 1, 0, 0, 0, 56, // InteropIFD pointer, to offset 56.
        0, 0, 0, 0,
        0, 1, // Interoperability IFD at 56, one entry:
        0x00, 0x01, 0, 2, 0, 0, 0, 4, b'R', b'0', b'3', 0, // InteropIndex, ASCII "R03".
        0, 0, 0, 0,
    ];
    let img = RgbImage::from_pixel(64, 64, Rgb([200, 100, 50]));
    let mut jpeg = Cursor::new(Vec::new());
    img.write_to(&mut jpeg, ImageFormat::Jpeg).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("adobe.jpg");
    std::fs::write(&path, with_app1(&jpeg.into_inner(), &app1)).unwrap();

    // Found on Windows 11: WIC's JPEG decoder reports no Adobe RGB color context for
    // ColorSpace 0xFFFF with InteropIndex "R03", so the pixels pass through as coded
    // (read as Adobe RGB they would turn to [227, 100, 42] in sRGB).
    assert_close(center_rgb(&path), [200, 100, 50]);
}

#[test]
fn untagged_jpeg_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = solid_jpeg(dir.path(), [200, 100, 50], None);
    assert_close(center_rgb(&path), [200, 100, 50]);
}

#[test]
fn paris_icc_jpeg_decodes() {
    let path = &formats_fixture("jpeg/paris_exif_xmp_icc.jpg");
    let (img, info) = decode_ok(path, Some(size(1000, 1000)), MAX_TEXTURE);
    assert_eq!(img.size, info.decoded);
}

#[test]
fn every_wic_format_decodes() {
    // Each codec answers GetColorContexts its own way; none may fail the decode.
    let dir = tempfile::tempdir().unwrap();
    let img = RgbaImage::from_pixel(16, 16, Rgba([200, 100, 50, 255]));
    let mut failed = Vec::new();
    for (name, format) in [
        ("a.bmp", ImageFormat::Bmp),
        ("a.gif", ImageFormat::Gif),
        ("a.ico", ImageFormat::Ico),
        ("a.png", ImageFormat::Png),
        ("a.tif", ImageFormat::Tiff),
    ] {
        let path = dir.path().join(name);
        img.save_with_format(&path, format).unwrap();
        com();
        if let Err(e) = decode_file(&path, Some(size(100, 100)), MAX_TEXTURE) {
            failed.push((name, e));
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

/// A baseline grayscale JPEG of solid `luma`, with `icc` embedded when given.
fn gray_jpeg(dir: &Path, name: &str, luma: u8, icc: Option<Vec<u8>>) -> PathBuf {
    let img = image::GrayImage::from_pixel(64, 64, image::Luma([luma]));
    let mut jpeg = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, 95);
    if let Some(icc) = icc {
        encoder
            .set_icc_profile(icc)
            .expect("JPEG takes an ICC profile");
    }
    encoder
        .write_image(img.as_raw(), 64, 64, image::ExtendedColorType::L8)
        .unwrap();
    let path = dir.join(name);
    std::fs::write(&path, jpeg).unwrap();
    path
}

#[test]
fn gray_icc_jpeg_is_untouched() {
    // A non-RGB profile doesn't describe the PBGRA pixels WIC hands over, so it is not
    // applied: the pixels match the same JPEG without a profile.
    let dir = tempfile::tempdir().unwrap();
    let tagged = center_rgb(&gray_jpeg(
        dir.path(),
        "tagged.jpg",
        120,
        Some(icc("gray-gamma-2.2.icc")),
    ));
    let plain = center_rgb(&gray_jpeg(dir.path(), "plain.jpg", 120, None));
    assert!(
        tagged.iter().zip(plain).all(|(&t, p)| t.abs_diff(p) <= 1),
        "tagged {tagged:?}, plain {plain:?}"
    );
}

#[test]
fn png_with_unknown_extension_decodes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.xyz");
    RgbImage::from_pixel(8, 6, Rgb([10, 20, 30]))
        .save_with_format(&path, ImageFormat::Png)
        .unwrap();
    com();
    let img = decode_file(&path, Some(size(100, 100)), MAX_TEXTURE)
        .expect("decode")
        .pixels;
    assert_eq!(img.size, size(8, 6));
}

#[test]
fn unusable_rgb_icc_jpeg_keeps_coded_colors() {
    // A real RGB header (bytes 16..20 are "RGB ") followed by junk instead of a tag
    // table: the file still opens with the same pixels as without a profile.
    let mut profile = icc("display-p3.icc")[..128].to_vec();
    profile.extend([0xAB; 64]);
    assert_eq!(&profile[16..20], b"RGB ");
    let dir = tempfile::tempdir().unwrap();
    let plain = center_rgb(&solid_jpeg(dir.path(), [200, 100, 50], None));
    let tagged = center_rgb(&solid_jpeg(dir.path(), [200, 100, 50], Some(profile)));
    assert!(
        tagged.iter().zip(plain).all(|(&t, p)| t.abs_diff(p) <= 1),
        "tagged {tagged:?}, plain {plain:?}"
    );
}

#[test]
fn jpeg_paris_meta() {
    let path = &formats_fixture("jpeg/paris_exif_xmp_icc.jpg");
    // The independent reader: heifer parses the TIFF block of the file's APP1 segment.
    let jpeg = std::fs::read(path).unwrap();
    let at = jpeg
        .windows(6)
        .position(|w| w == b"Exif\0\0")
        .expect("APP1 EXIF")
        + 6;
    let exif = heifer::Exif::parse(&jpeg[at..]).expect("EXIF");
    let taken = exif.date_time().expect("date").to_owned();
    let camera = format!("{} {}", exif.make().unwrap(), exif.model().unwrap());

    com();
    let info = read_info(path);
    assert_eq!(info.taken, Some(taken));
    assert_eq!(info.camera, Some(camera));
    assert_eq!(
        info.pixel_size,
        Some(decode_ok(path, None, MAX_TEXTURE).1.full)
    );
    assert_eq!(info.file_bytes, jpeg.len() as u64);
    assert_eq!(info.folder, path.parent().unwrap().display().to_string());
}

#[test]
fn png_info_has_size_and_no_camera() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(dir.path(), "a.png", &RgbImage::new(30, 20));
    com();
    let info = read_info(&path);
    assert_eq!(info.pixel_size, Some(size(30, 20)));
    assert_eq!((info.taken, info.camera), (None, None));
}
