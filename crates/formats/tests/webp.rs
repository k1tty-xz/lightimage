#![expect(clippy::cast_possible_truncation, reason = "test blobs are tiny")]

mod common;

use common::{MAX_TEXTURE, chunk, le24, size};
use image_webp::{ColorType, WebPEncoder};
use lightimage_core::event::{DecodeError, DecodedInfo};
use lightimage_core::format::Format;
use lightimage_core::geometry::PixelSize;
use lightimage_formats::pixels::CpuImage;
use lightimage_formats::webp;

fn decode(
    bytes: &[u8],
    max: Option<PixelSize>,
    max_texture: u32,
) -> Result<(CpuImage, DecodedInfo), DecodeError> {
    webp::decode(bytes, max, max_texture).map(|decoded| (decoded.pixels, decoded.info))
}

fn encode(rgba: &[u8], w: u32, h: u32, icc: Option<Vec<u8>>, exif: Option<Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = WebPEncoder::new(&mut out);
    if let Some(icc) = icc {
        encoder.set_icc_profile(icc);
    }
    if let Some(exif) = exif {
        encoder.set_exif_metadata(exif);
    }
    encoder.encode(rgba, w, h, ColorType::Rgba8).unwrap();
    out
}

/// A TIFF block holding only Orientation = `orientation`.
fn exif(orientation: u8) -> Vec<u8> {
    #[rustfmt::skip]
    let tiff = vec![
        b'M', b'M', 0, 42, 0, 0, 0, 8, // Big-endian TIFF header; IFD0 at offset 8.
        0, 1, // One entry:
        0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0, // Orientation, SHORT, 1 value.
        0, 0, 0, 0, // No next IFD.
    ];
    tiff
}

#[test]
fn lossless_decodes_and_downscales() {
    let rgba = [10, 20, 30, 255].repeat(400 * 200);
    let (pixels, info) = decode(
        &encode(&rgba, 400, 200, None, None),
        Some(size(100, 100)),
        MAX_TEXTURE,
    )
    .unwrap();
    assert_eq!(pixels.size, size(100, 50));
    assert_eq!(info.full, size(400, 200));
    assert_eq!(info.decoded, size(100, 50));
    assert_eq!(pixels.pixel(5, 5), [30, 20, 10, 255]);
}

#[test]
fn exif_orientation_6_rotates() {
    const WHITE: [u8; 3] = [255, 255, 255];
    const GREEN: [u8; 3] = [0, 255, 0];
    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    let mut rgba = Vec::new();
    for y in 0..20 {
        for x in 0..40 {
            let c = match (x < 20, y < 10) {
                (true, true) => WHITE,
                (false, true) => GREEN,
                (true, false) => RED,
                (false, false) => BLUE,
            };
            rgba.extend([c[0], c[1], c[2], 255]);
        }
    }
    let bytes = encode(&rgba, 40, 20, None, Some(exif(6)));
    let (pixels, info) = decode(&bytes, Some(size(1000, 1000)), MAX_TEXTURE).unwrap();
    assert_eq!(info.full, size(20, 40));
    assert_eq!(pixels.size, size(20, 40));
    // Turned 90 degrees clockwise: red, white / blue, green.
    let got = [(5, 10), (15, 10), (5, 30), (15, 30)].map(|(x, y)| {
        let [b, g, r, _] = pixels.pixel(x, y);
        [r, g, b]
    });
    assert_eq!(got, [RED, WHITE, BLUE, GREEN]);
}

#[test]
fn orientation_swaps_the_target_box() {
    let rgba = [1, 2, 3, 255].repeat(400 * 200);
    let bytes = encode(&rgba, 400, 200, None, Some(exif(6)));
    let (pixels, info) = decode(&bytes, Some(size(100, 100)), MAX_TEXTURE).unwrap();
    assert_eq!(info.full, size(200, 400));
    assert_eq!(pixels.size, size(50, 100));
}

#[test]
fn icc_profile_is_ignored() {
    let bytes = encode(&[1, 2, 3, 255].repeat(4), 2, 2, Some(vec![1, 2, 3]), None);
    let (pixels, _) = decode(&bytes, None, MAX_TEXTURE).unwrap();
    assert_eq!(pixels.pixel(1, 1), [3, 2, 1, 255]);
}

#[test]
fn exif_with_its_jpeg_style_prefix_rotates() {
    let bytes = encode(
        &[1, 2, 3, 255].repeat(4 * 2),
        4,
        2,
        None,
        Some([&b"Exif\0\0"[..], &exif(6)].concat()),
    );
    let (_, info) = decode(&bytes, None, MAX_TEXTURE).unwrap();
    assert_eq!(info.full, size(2, 4));
}

#[test]
fn opaque_rgba_has_no_alpha() {
    // The encoder flags alpha for any RGBA input; the pixels decide.
    let bytes = encode(&[1, 2, 3, 255].repeat(4), 2, 2, None, None);
    let (pixels, info) = decode(&bytes, None, MAX_TEXTURE).unwrap();
    assert!(!info.has_alpha && !pixels.has_alpha);
}

#[test]
fn unparseable_exif_is_ignored() {
    let bytes = encode(&[1, 2, 3, 255].repeat(4), 2, 2, None, Some(vec![1, 2, 3]));
    let (_, info) = decode(&bytes, None, MAX_TEXTURE).unwrap();
    assert_eq!(info.full, size(2, 2));
}

#[test]
fn alpha_preserved() {
    let rgba = [[9, 9, 9, 0], [200, 100, 50, 255]].concat();
    let (pixels, info) = decode(&encode(&rgba, 2, 1, None, None), None, MAX_TEXTURE).unwrap();
    assert!(info.has_alpha);
    assert_eq!(pixels.pixel(0, 0), [0, 0, 0, 0]);
    assert_eq!(pixels.pixel(1, 0), [50, 100, 200, 255]);
}

/// A two-frame animated WebP of `w` × `h`, built by hand around lossless frames: red,
/// then blue.
fn animated(w: u32, h: u32) -> Vec<u8> {
    let anmf = |rgba: [u8; 4]| {
        let simple = encode(&rgba.repeat((w * h) as usize), w, h, None, None);
        // Skip the RIFF header and the chunk header: the frame data is the `VP8L` chunk.
        let frame = &simple[12..];
        let mut anmf = [le24(0), le24(0), le24(w - 1), le24(h - 1), le24(100)].concat();
        anmf.push(0);
        anmf.extend(frame);
        chunk(*b"ANMF", &anmf)
    };
    let mut vp8x = vec![0x02, 0, 0, 0];
    vp8x.extend([le24(w - 1), le24(h - 1)].concat());
    let mut body = b"WEBP".to_vec();
    body.extend(chunk(*b"VP8X", &vp8x));
    body.extend(chunk(*b"ANIM", &[0, 0, 0, 0, 0, 0]));
    body.extend(anmf([255, 0, 0, 255]));
    body.extend(anmf([0, 0, 255, 255]));
    [&b"RIFF"[..], &(body.len() as u32).to_le_bytes(), &body].concat()
}

#[test]
fn animated_shows_first_frame() {
    let (pixels, info) = decode(&animated(16, 8), None, MAX_TEXTURE).unwrap();
    assert_eq!(info.full, size(16, 8));
    let [b, g, r, a] = pixels.pixel(3, 3);
    assert!(b <= 1 && g <= 1 && r >= 254 && a == 255);
}

#[test]
fn truncated_is_corrupt() {
    let bytes = encode(&[1, 2, 3, 255].repeat(100 * 100), 100, 100, None, None);
    let err = decode(&bytes[..bytes.len() / 2], None, MAX_TEXTURE)
        .err()
        .unwrap();
    assert!(matches!(err, DecodeError::Corrupt { .. }), "{err:?}");
}

#[test]
fn rgb_without_alpha_expands_to_opaque() {
    // 7 × 5 with distinct per-pixel values, so a shifted expansion shows.
    let rgb: Vec<u8> = (0..7 * 5 * 3u32).map(|i| (i * 7 % 251) as u8).collect();
    let mut bytes = Vec::new();
    WebPEncoder::new(&mut bytes)
        .encode(&rgb, 7, 5, ColorType::Rgb8)
        .unwrap();
    let (pixels, info) = decode(&bytes, None, MAX_TEXTURE).unwrap();
    assert!(!info.has_alpha);
    for y in 0..5u32 {
        for x in 0..7u32 {
            let i = 3 * (y * 7 + x) as usize;
            assert_eq!(
                pixels.pixel(x, y),
                [rgb[i + 2], rgb[i + 1], rgb[i], 255],
                "({x}, {y})"
            );
        }
    }
}

#[test]
fn huge_header_is_an_error_not_an_abort() {
    // A VP8L chunk claiming 16383 × 16383 (14 bits each, minus one) with no pixel data.
    let header = 0x2Fu8;
    let bits: u32 = 0x3FFE | (0x3FFE << 14);
    let mut payload = vec![header];
    payload.extend(bits.to_le_bytes());
    payload.extend([0xAB; 4]);
    let mut bytes = b"RIFF".to_vec();
    bytes.extend(((4 + 8 + payload.len()) as u32).to_le_bytes());
    bytes.extend(b"WEBPVP8L");
    bytes.extend((payload.len() as u32).to_le_bytes());
    bytes.extend(payload);
    assert!(matches!(
        decode(&bytes, None, MAX_TEXTURE),
        Err(DecodeError::Corrupt { .. })
    ));
}

/// libwebp believes the header of a file that ends right after it.
#[test]
fn still_with_an_impossible_size_is_refused_before_decoding() {
    let mut header = vec![0; 4];
    header.extend(le24(16384)); // Width and height, minus one.
    header.extend(le24(999));
    let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
    bytes.extend(chunk(*b"VP8X", &header));
    let riff = bytes.len() as u32 - 8;
    bytes[4..8].copy_from_slice(&riff.to_le_bytes());
    assert_eq!(
        decode(&bytes, None, MAX_TEXTURE).err(),
        Some(DecodeError::Corrupt {
            detail: "image too large".into()
        })
    );
}

/// 64 × 64 of varied colors.
fn varied() -> Vec<u8> {
    let rgba: Vec<u8> = (0..64 * 64u32)
        .flat_map(|i| [(i * 7 % 251) as u8, (i % 64) as u8, (i / 64) as u8, 255])
        .collect();
    encode(&rgba, 64, 64, None, Some(exif(6)))
}

fn with_riff_size(mut bytes: Vec<u8>, change: i32) -> Vec<u8> {
    let size = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    bytes[4..8].copy_from_slice(&size.wrapping_add_signed(change).to_le_bytes());
    bytes
}

#[test]
fn a_wrong_riff_size_still_opens() {
    let want = decode(&varied(), None, MAX_TEXTURE).unwrap().0.pbgra;
    for change in [2, 8, 1000, -2, -20] {
        let bytes = with_riff_size(varied(), change);
        let (pixels, info) = decode(&bytes, None, MAX_TEXTURE).unwrap();
        assert!(pixels.pbgra == want, "{change}");
        assert_eq!(info.full, size(64, 64));
        let (_, _, card) = lightimage_formats::info::read(Format::WebP, &bytes);
        assert_eq!(card, Some(size(64, 64)), "{change}");
    }
}

#[test]
fn cut_metadata_still_opens() {
    let bytes = varied();
    decode(&bytes[..bytes.len() - 10], None, MAX_TEXTURE).unwrap();
}

#[test]
fn a_lost_pad_byte_still_opens() {
    // An odd VP8L chunk is the last thing in the file.
    let bytes = (1..200u32)
        .map(|n| {
            let rgba: Vec<u8> = (0..n * 4).map(|i| (i * 37 % 251) as u8).collect();
            encode(&rgba, n, 1, None, None)
        })
        .find(|bytes| bytes[16] % 2 == 1 && bytes[17] == 0)
        .unwrap();
    let want = decode(&bytes, None, MAX_TEXTURE).unwrap().0.pbgra;
    let cut = &bytes[..bytes.len() - 1];
    assert_eq!(decode(cut, None, MAX_TEXTURE).unwrap().0.pbgra, want);
}

#[test]
fn a_lossy_image_may_miss_its_last_byte_only() {
    // A 1 × 1 lossy image.
    let mut bytes = b"RIFF\x22\0\0\0WEBPVP8 \x16\0\0\0".to_vec();
    bytes.extend([
        0x30, 0x01, 0x00, 0x9D, 0x01, 0x2A, 0x01, 0x00, 0x01, 0x00, 0x0E,
    ]);
    bytes.extend([
        0xC0, 0xFE, 0x25, 0xA4, 0x00, 0x03, 0x70, 0x00, 0x00, 0x00, 0x00,
    ]);
    let want = decode(&bytes, None, MAX_TEXTURE).unwrap().0.pbgra;
    let cut = |by: usize| decode(&bytes[..bytes.len() - by], None, MAX_TEXTURE);
    assert_eq!(cut(1).unwrap().0.pbgra, want);
    assert!(matches!(cut(2), Err(DecodeError::Corrupt { .. })));
}

#[test]
fn exif_counts_without_its_flag() {
    let mut bytes = encode(&[1, 2, 3, 255].repeat(4 * 2), 4, 2, None, Some(exif(6)));
    assert_eq!(&bytes[12..16], b"VP8X");
    bytes[20] &= !0x08;
    let (_, info) = decode(&bytes, None, MAX_TEXTURE).unwrap();
    assert_eq!(info.full, size(2, 4));
}
