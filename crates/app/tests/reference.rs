//! The WIC decode (through `decode_file`) of a small JPEG with EXIF orientation 6,
//! pinned by a 64-bit FNV-1a hash of its premultiplied BGRA. It matched its reference
//! decoder exactly, so the hash is that of the reference decode, premultiplied.
#![cfg(windows)]

mod common;

use common::{MAX_TEXTURE, com, reference};
use lightimage::decode_file;

/// The [`fnv1a`] hash of our full-size decode of `tests/reference/<name>`.
fn decoded_hash(name: &str) -> u64 {
    com();
    let image = decode_file(&reference(name), None, MAX_TEXTURE)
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
fn jpeg_exif_orientation_6() {
    // djpeg -dct int (libjpeg-turbo 2.1.5), then pamflip: max 0, mean 0.000 (tolerance
    // max 3, mean 0.5).
    assert_eq!(decoded_hash("orient6.jpg"), 0x1420_1335_09d8_436e);
}
