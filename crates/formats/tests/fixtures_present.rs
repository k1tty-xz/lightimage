//! Proves that the committed fixtures and the test helpers line up.

mod common;

use lightimage_core::format::{Format, sniff};

#[test]
fn committed_fixtures_have_the_expected_magic() {
    let cases = [
        ("avif/abc_color_irot_alpha_irot.avif", Format::Avif),
        ("avif/sofa_grid1x5_420.avif", Format::Avif),
        ("avif/paris_icc_exif_xmp.avif", Format::Avif),
        ("avif/cosmos1650_yuv444_10bpc_p3pq.avif", Format::Avif),
        ("jpeg/paris_exif_xmp_icc.jpg", Format::Jpeg),
        ("heic/iphone_hdr.heic", Format::Heif),
        ("heic/libheif_example.heic", Format::Heif),
    ];
    for (rel, want) in cases {
        let bytes = common::fixture(rel);
        assert_eq!(sniff(&bytes[..32]), Some(want), "{rel}");
    }
}
