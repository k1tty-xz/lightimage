mod common;

use common::{MAX_TEXTURE, fixture};
use lightimage_core::event::DecodeError;
use lightimage_core::format::Format;
use lightimage_formats::decode;

#[test]
fn routes_heif_and_avif() {
    for (format, rel) in [
        (Format::Heif, "heic/iphone_hdr.heic"),
        (Format::Avif, "avif/paris_icc_exif_xmp.avif"),
    ] {
        let decoded = decode(format, &fixture(rel), None, MAX_TEXTURE).unwrap();
        assert_eq!(decoded.pixels.size, decoded.info.decoded, "{rel}");
    }
}

#[test]
fn webp_garbage_is_corrupt() {
    let result = decode(Format::WebP, b"RIFF\0\0\0\0WEBPjunk", None, MAX_TEXTURE);
    assert!(
        matches!(result, Err(DecodeError::Corrupt { .. })),
        "{:?}",
        result.map(|decoded| decoded.info)
    );
}

#[test]
fn unsupported_avif_is_unsupported_feature() {
    // The primary item's type `av01` renamed to one heifer doesn't know.
    let mut bytes = fixture("avif/paris_icc_exif_xmp.avif");
    let at = bytes.windows(4).position(|w| w == b"av01").unwrap();
    bytes[at..at + 4].copy_from_slice(b"zzzz");
    let result = decode(Format::Avif, &bytes, None, MAX_TEXTURE);
    assert_eq!(
        result.map(|decoded| decoded.info),
        Err(DecodeError::UnsupportedFeature { ext: "avif".into() })
    );
}
