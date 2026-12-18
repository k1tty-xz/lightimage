//! Helpers shared by the integration tests.
#![allow(
    dead_code,
    reason = "each test binary uses a different subset of these helpers"
)]

use std::path::PathBuf;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

/// The texture limit every decode here is given.
pub const MAX_TEXTURE: u32 = 16384;

/// Joins this thread to the MTA, as the decode workers are.
pub fn com() {
    // SAFETY: joins this test thread to the MTA; repeated calls on a thread just
    // return S_FALSE.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .expect("CoInitializeEx");
}

/// The path of `rel` under the formats crate's `tests/fixtures`.
#[must_use]
pub fn formats_fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../formats/tests/fixtures")
        .join(rel)
}

/// The path of `tests/reference/<name>`.
#[must_use]
pub fn reference(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/reference")
        .join(name)
}
