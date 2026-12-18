mod common;

use std::time::Instant;

use common::{MAX_TEXTURE, downloaded, fixture, size};
use heifer::{PreviewOptions, decode_preview_rgba8};
use lightimage_core::event::DecodeError;
use lightimage_formats::heif::decode;

#[test]
fn irot_alpha_fixture_is_upright_with_alpha() {
    let (pixels, info) = decode(
        &fixture("avif/abc_color_irot_alpha_irot.avif"),
        Some(size(1000, 1000)),
        MAX_TEXTURE,
    )
    .unwrap();
    let mut opaque = 0;
    let mut mismatched = 0;
    for px in pixels.pbgra.chunks(4) {
        // Black letters are opaque; the white background is translucent. With the alpha
        // plane rotated like the color plane, the two agree on every pixel.
        let is_letter = px[1] < 128;
        opaque += usize::from(px[3] == 255);
        mismatched += usize::from(is_letter != (px[3] == 255));
    }
    // Only anti-aliased edge pixels disagree; a misplaced alpha plane would put every
    // letter pixel in the mismatch count twice over.
    assert!(mismatched * 4 < opaque, "{mismatched} of {opaque}");
    assert!(info.has_alpha);
    assert_eq!(info.full, size(256, 512));

    let (_, info) = decode(
        &fixture("avif/abc_color_irot_alpha_irot.avif"),
        None,
        MAX_TEXTURE,
    )
    .unwrap();
    assert_eq!(info.decoded, size(256, 512));
}

#[test]
fn grid_decodes() {
    let (pixels, info) = decode(
        &fixture("avif/sofa_grid1x5_420.avif"),
        Some(size(1000, 1000)),
        MAX_TEXTURE,
    )
    .unwrap();
    assert_eq!(pixels.size, size(1000, 752));
    assert_eq!(info.full, size(1024, 770));
}

/// The file claims a width its tiles don't cover, which made heifer 0.10.0 panic.
#[test]
fn grid_wider_than_its_tiles_does_not_panic() {
    let mut bytes = fixture("avif/sofa_grid1x5_420.avif");
    // The low byte of the grid's output width: 0x0400 becomes 0x04FF.
    assert_eq!(bytes[568..576], *b"at\0\0\x04\0\x04\0");
    bytes[575] = 0xFF;
    for max in [None, Some(size(1000, 1000))] {
        _ = decode(&bytes, max, MAX_TEXTURE);
    }
}

#[test]
fn ten_bit_decodes() {
    let (pixels, info) = decode(
        &fixture("avif/cosmos1650_yuv444_10bpc_p3pq.avif"),
        Some(size(1000, 1000)),
        MAX_TEXTURE,
    )
    .unwrap();
    assert_eq!(pixels.size, info.decoded);
}

#[test]
fn srgb_icc_fixture_keeps_its_colors() {
    let bytes = fixture("avif/paris_icc_exif_xmp.avif");
    let (pixels, _) = decode(&bytes, Some(size(64, 64)), MAX_TEXTURE).unwrap();

    let coded = decode_preview_rgba8(&bytes, &PreviewOptions::new(64, 64).with_to_srgb(false))
        .unwrap()
        .data;

    // The embedded profile is sRGB-equivalent, so the conversion keeps the coded colors.
    // The photo is opaque, so premultiplied BGRA is RGBA with red and blue swapped.
    for (bgra, rgba) in pixels.pbgra.chunks(4).zip(coded.chunks(4)) {
        let expected = [rgba[2], rgba[1], rgba[0], rgba[3]];
        for (a, b) in bgra.iter().zip(expected) {
            assert!(a.abs_diff(b) <= 3, "{bgra:?} vs {expected:?}");
        }
    }
}

#[test]
fn truncated_is_corrupt() {
    let bytes = fixture("avif/sofa_grid1x5_420.avif");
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
#[ignore = "timing; run with --ignored --nocapture"]
fn decode_time_largest() {
    for name in [
        "cosmos1650_yuv444_10bpc_p3pq.avif",
        "paris_icc_exif_xmp.avif",
        "sofa_grid1x5_420.avif",
    ] {
        let bytes = fixture(&format!("avif/{name}"));
        let start = Instant::now();
        let (_, info) = decode(&bytes, Some(size(1000, 1000)), MAX_TEXTURE).unwrap();
        println!(
            "decode_time_largest {name}: {:?} for {:?} -> {:?}",
            start.elapsed(),
            info.full,
            info.decoded
        );
    }
}

#[test]
fn animated_avif_shows_its_first_frame() {
    let Some(bytes) = downloaded("colors-animated-8bpc.avif") else {
        return;
    };
    let (pixels, info) = decode(&bytes, None, MAX_TEXTURE).unwrap();
    assert_eq!(pixels.size, info.full);
    assert!(info.full.w > 0 && info.full.h > 0);
    assert!(pixels.pbgra.iter().any(|&b| b != 0), "a blank frame");
}
