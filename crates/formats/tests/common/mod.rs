//! Helpers shared by the integration tests.
#![allow(
    dead_code,
    reason = "each test binary uses a different subset of these helpers"
)]

use std::path::PathBuf;

use lightimage_core::geometry::PixelSize;

/// The texture limit every decode here is given.
pub const MAX_TEXTURE: u32 = 16384;

/// A [`PixelSize`] of `w` × `h`.
#[must_use]
pub const fn size(w: u32, h: u32) -> PixelSize {
    PixelSize { w, h }
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// Reads a committed fixture, given its path relative to `tests/fixtures`.
///
/// # Panics
///
/// If the file is missing.
#[must_use]
pub fn fixture(rel: &str) -> Vec<u8> {
    std::fs::read(fixtures_dir().join(rel)).unwrap_or_else(|e| panic!("fixture {rel}: {e}"))
}

/// Reads a file fetched by `scripts/fetch-fixtures.sh`; `None` when it isn't there.
#[must_use]
pub fn downloaded(name: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(fixtures_dir().join("downloaded").join(name)).ok();
    if bytes.is_none() {
        eprintln!("skipped: run scripts/fetch-fixtures.sh");
    }
    bytes
}

/// The path of `tests/reference/<name>`.
#[must_use]
pub fn reference(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/reference")
        .join(name)
}

/// A RIFF chunk: four-character code, little-endian size, payload, padded to an even length.
#[must_use]
pub fn chunk(fourcc: [u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = fourcc.to_vec();
    out.extend_from_slice(&u32::try_from(payload.len()).expect("small").to_le_bytes());
    out.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        out.push(0);
    }
    out
}

/// The low 24 bits of `v`, little-endian.
#[must_use]
pub fn le24(v: u32) -> [u8; 3] {
    let [a, b, c, _] = v.to_le_bytes();
    [a, b, c]
}
