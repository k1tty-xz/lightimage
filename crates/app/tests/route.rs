//! Routing files to the bundled decoders or WIC by their contents.
#![cfg(windows)]

mod common;

use std::path::Path;

use common::{MAX_TEXTURE, com, formats_fixture};
use lightimage::{decode_file, read_info};
use lightimage_core::event::{DecodeError, DecodedInfo};
use lightimage_core::geometry::PixelSize;

const MAX: Option<PixelSize> = Some(PixelSize { w: 1000, h: 1000 });

fn decode(path: &Path) -> Result<DecodedInfo, DecodeError> {
    com();
    decode_file(path, MAX, MAX_TEXTURE).map(|decoded| decoded.info)
}

#[test]
fn heic_named_png_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.png");
    std::fs::copy(formats_fixture("heic/iphone_hdr.heic"), &path).unwrap();
    let info = decode(&path).unwrap();
    assert_eq!(info.full, PixelSize { w: 1512, h: 850 });
}

#[test]
fn zero_byte_jpg_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.jpg");
    std::fs::write(&path, b"").unwrap();
    let err = decode(&path).unwrap_err();
    assert!(matches!(err, DecodeError::Corrupt { .. }), "{err:?}");
    assert_eq!(
        err.message("photo.jpg"),
        "photo.jpg is damaged and can't be opened"
    );
}

#[test]
fn text_named_png_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.png");
    std::fs::write(&path, b"just some text, not an image").unwrap();
    let err = decode(&path).unwrap_err();
    assert!(matches!(err, DecodeError::Corrupt { .. }), "{err:?}");
}

#[test]
fn missing_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        decode(&dir.path().join("gone.heic")),
        Err(DecodeError::NotFound)
    );
}

#[test]
fn unsupported_feature_names_file_extension() {
    // The primary item's type `av01` renamed to one heifer doesn't know.
    let mut bytes = std::fs::read(formats_fixture("avif/paris_icc_exif_xmp.avif")).unwrap();
    let at = bytes.windows(4).position(|w| w == b"av01").unwrap();
    bytes[at..at + 4].copy_from_slice(b"zzzz");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.hif");
    std::fs::write(&path, bytes).unwrap();
    let err = decode(&path).unwrap_err();
    assert_eq!(err, DecodeError::UnsupportedFeature { ext: "hif".into() });
    assert_eq!(
        err.message("photo.hif"),
        "This HIF file uses a feature lightimage can't decode yet"
    );
}

/// A two-frame GIF on a 4 × 2 canvas: a red pixel, then a blue one over everything.
fn animated_gif() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = gif::Encoder::new(&mut bytes, 4, 2, &[255, 0, 0, 0, 0, 255]).unwrap();
    for (w, h, index) in [(1, 1, 0), (4, 2, 1)] {
        let frame = gif::Frame {
            width: w,
            height: h,
            buffer: vec![index; usize::from(w * h)].into(),
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    bytes
}

#[test]
fn animated_gif_named_png_opens_animated() {
    com();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moving.png");
    std::fs::write(&path, animated_gif()).unwrap();
    let opened = decode_file(&path, Some(PixelSize { w: 1, h: 1 }), MAX_TEXTURE).unwrap();
    assert!(opened.info.animated);
    // What the clipboard gets too.
    assert_eq!(opened.pixels.pixel(0, 0), [0, 0, 255, 255]);
    assert_eq!(opened.pixels.pixel(3, 1), [0; 4]);
    assert_eq!(opened.info.decoded, PixelSize { w: 4, h: 2 });
    let mut animation = opened.animation.unwrap().0;
    let second = animation.next_frame().unwrap().unwrap();
    assert_eq!(second.pixels.pixel(3, 1), [255, 0, 0, 255]);
    assert_eq!(read_info(&path).pixel_size, Some(PixelSize { w: 4, h: 2 }));
}

#[test]
fn wic_formats_open_as_stills() {
    com();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.png");
    image::RgbImage::new(4, 2).save(&path).unwrap();
    let opened = decode_file(&path, MAX, MAX_TEXTURE).unwrap();
    assert!(!opened.info.animated && opened.animation.is_none());
    assert_eq!(opened.pixels.size, PixelSize { w: 4, h: 2 });
}
