mod common;

use std::time::Instant;

use common::{MAX_TEXTURE, downloaded, fixture, size};
use heifer::{PreviewOptions, decode_preview_rgba8};
use lightimage_core::event::DecodeError;
use lightimage_formats::heif::decode;

#[test]
fn iphone_hdr_decodes_to_display_size() {
    let (pixels, info) = decode(
        &fixture("heic/iphone_hdr.heic"),
        Some(size(1000, 1000)),
        MAX_TEXTURE,
    )
    .unwrap();
    assert_eq!(info.decoded.w.max(info.decoded.h), 1000);
    assert_eq!(info.full, size(1512, 850));
    assert_eq!(pixels.size, info.decoded);
    assert_eq!(
        pixels.pbgra.len(),
        (4 * pixels.size.w * pixels.size.h) as usize
    );
}

#[test]
fn iphone_portrait_is_upright() {
    let Some(bytes) = downloaded("classic-car.heic") else {
        return;
    };
    let (_, info) = decode(&bytes, Some(size(1000, 1000)), MAX_TEXTURE).unwrap();
    assert!(info.decoded.h > info.decoded.w, "{:?}", info.decoded);
    assert_eq!(info.full, size(3024, 4032));
}

#[test]
fn samsung_and_ipad_decode() {
    for name in ["shelf-christmas-decoration.heic", "chef-with-trumpet.heic"] {
        let Some(bytes) = downloaded(name) else {
            continue;
        };
        let (_, info) = decode(&bytes, Some(size(1000, 1000)), MAX_TEXTURE).unwrap();
        assert_eq!(info.decoded.w.max(info.decoded.h), 1000, "{name}");
    }
}

#[test]
fn libheif_example_decodes() {
    let (pixels, info) = decode(
        &fixture("heic/libheif_example.heic"),
        Some(size(400, 400)),
        MAX_TEXTURE,
    )
    .unwrap();
    assert_eq!(info.full, size(1280, 854));
    assert_eq!(info.decoded, size(400, 267));
    assert_eq!(pixels.size, info.decoded);
}

#[test]
fn full_size_respects_max_texture() {
    let (pixels, info) = decode(&fixture("heic/iphone_hdr.heic"), None, 1024).unwrap();
    assert_eq!(info.decoded.w.max(info.decoded.h), 1024);
    assert_eq!(pixels.size, info.decoded);
    assert_eq!(info.full, size(1512, 850));
}

#[test]
fn p3_photo_is_converted() {
    let Some(bytes) = downloaded("classic-car.heic") else {
        return;
    };
    let (pixels, _) = decode(&bytes, Some(size(64, 64)), MAX_TEXTURE).unwrap();

    let coded = decode_preview_rgba8(&bytes, &PreviewOptions::new(64, 64).with_to_srgb(false))
        .unwrap()
        .data;

    // Display P3 is wider than sRGB, so converting a P3 color to sRGB pushes its channels
    // apart: a converted pixel's spread (max - min) never shrinks, and often grows.
    // The photo is opaque, so premultiplied BGRA is RGBA with red and blue swapped.
    let spread = |p: [u8; 3]| p.iter().max().unwrap() - p.iter().min().unwrap();
    let mut wider = 0;
    for (bgra, rgba) in pixels.pbgra.chunks(4).zip(coded.chunks(4)) {
        let converted = spread([bgra[2], bgra[1], bgra[0]]);
        let original = spread([rgba[0], rgba[1], rgba[2]]);
        assert!(converted >= original, "{bgra:?} vs {rgba:?}");
        wider += usize::from(converted > original);
    }
    assert!(wider > 1000, "only {wider} pixels moved");
}

#[test]
fn truncated_is_corrupt() {
    let bytes = fixture("heic/iphone_hdr.heic");
    let result = decode(
        &bytes[..bytes.len() / 2],
        Some(size(1000, 1000)),
        MAX_TEXTURE,
    );
    assert!(
        matches!(result, Err(DecodeError::Corrupt { .. })),
        "{:?}",
        result.err()
    );
}

#[test]
fn garbage_is_corrupt() {
    let mut bytes = b"\0\0\0\x18ftypheic".to_vec();
    bytes.resize(64, 0);
    let result = decode(&bytes, Some(size(1000, 1000)), MAX_TEXTURE);
    assert!(
        matches!(result, Err(DecodeError::Corrupt { .. })),
        "{:?}",
        result.err()
    );
}

#[test]
#[ignore = "timing; run with --ignored --nocapture"]
fn decode_time_12mp() {
    let Some(bytes) = downloaded("classic-car.heic") else {
        return;
    };
    let start = Instant::now();
    let (_, info) = decode(&bytes, Some(size(1920, 1080)), MAX_TEXTURE).unwrap();
    println!(
        "decode_time_12mp: {:?} for {:?} -> {:?}",
        start.elapsed(),
        info.full,
        info.decoded
    );
}
