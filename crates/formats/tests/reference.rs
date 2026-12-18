//! Our decode of a small HEIC, pinned by a 64-bit FNV-1a hash of its premultiplied
//! BGRA. The hash was recorded when the decode matched a reference decoder within the
//! tolerance noted beside it. It holds on Linux and Windows, and catches a heifer
//! update that changes colors or orientation.

mod common;

use common::{MAX_TEXTURE, reference};
use lightimage_core::format::Format;

/// The [`fnv1a`] hash of our full-size decode of `tests/reference/<name>`.
fn decoded_hash(format: Format, name: &str) -> u64 {
    let bytes = std::fs::read(reference(name)).expect("source");
    let image = lightimage_formats::decode(format, &bytes, None, MAX_TEXTURE)
        .expect("decode")
        .pixels;
    fnv1a(&image.pbgra)
}

/// The 64-bit FNV-1a hash of `bytes`.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
fn heic_irot() {
    // heif-dec (libheif 1.21.2, libde265 1.0.16): max 0, mean 0.000 (tolerance max 2,
    // mean 0.5).
    assert_eq!(
        decoded_hash(Format::Heif, "orient6.heic"),
        0x21df_8285_9ed2_953a
    );
}
