use lightimage_core::format::{
    Format, KNOWN_EXTENSIONS, from_extension, is_image_extension, sniff,
};

fn ftyp(major: [u8; 4], compatible: &[[u8; 4]]) -> Vec<u8> {
    let size = 16 + 4 * compatible.len();
    let mut bytes = u32::try_from(size).unwrap().to_be_bytes().to_vec();
    bytes.extend_from_slice(b"ftyp");
    bytes.extend_from_slice(&major);
    bytes.extend_from_slice(&[0; 4]);
    for brand in compatible {
        bytes.extend_from_slice(brand);
    }
    bytes
}

#[test]
fn sniffs_magic_bytes() {
    assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(Format::Jpeg));
    assert_eq!(
        sniff(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
        Some(Format::Png)
    );
    assert_eq!(sniff(b"GIF89a"), Some(Format::Gif));
    assert_eq!(sniff(b"BM"), Some(Format::Bmp));
    assert_eq!(sniff(b"II*\0"), Some(Format::Tiff));
    assert_eq!(sniff(b"MM\0*"), Some(Format::Tiff));
    assert_eq!(sniff(&[0, 0, 1, 0]), Some(Format::Ico));
    assert_eq!(sniff(b"RIFF\x01\x02\x03\x04WEBP"), Some(Format::WebP));
    assert_eq!(sniff(&ftyp(*b"heic", &[])), Some(Format::Heif));
    assert_eq!(sniff(&ftyp(*b"mif1", &[*b"heic"])), Some(Format::Heif));
    assert_eq!(sniff(&ftyp(*b"avif", &[])), Some(Format::Avif));
}

#[test]
fn ftyp_brand_lists() {
    assert_eq!(
        sniff(&ftyp(*b"mif1", &[*b"miaf", *b"avif"])),
        Some(Format::Avif)
    );
    assert_eq!(
        sniff(&ftyp(*b"mif1", &[*b"miaf", *b"heic"])),
        Some(Format::Heif)
    );
    assert_eq!(sniff(&ftyp(*b"miaf", &[*b"iso8"])), None);
}

#[test]
fn generic_heif_brands_alone_are_heif() {
    for brand in [*b"mif1", *b"msf1", *b"heif", *b"unif"] {
        assert_eq!(sniff(&ftyp(brand, &[])), Some(Format::Heif));
        assert_eq!(sniff(&ftyp(*b"miaf", &[brand])), Some(Format::Heif));
    }
}

#[test]
fn specific_brands_beat_generic_ones() {
    let (mif1, avif, heic) = (*b"mif1", *b"avif", *b"heic");
    assert_eq!(sniff(&ftyp(mif1, &[avif])), Some(Format::Avif));
    assert_eq!(sniff(&ftyp(mif1, &[heic])), Some(Format::Heif));
    assert_eq!(sniff(&ftyp(mif1, &[heic, avif])), Some(Format::Avif));
}

#[test]
fn unknown_is_none() {
    assert_eq!(sniff(b"hello world"), None);
    assert_eq!(sniff(&[]), None);
}

#[test]
fn extension_case_insensitive() {
    assert_eq!(from_extension("JPG"), Some(Format::Jpeg));
    assert_eq!(from_extension("HeIc"), Some(Format::Heif));
    assert_eq!(from_extension("txt"), None);
}

#[test]
fn image_extensions_are_the_known_ones() {
    assert!(is_image_extension("JPG"));
    assert!(!is_image_extension("jxl"));
}

#[test]
fn ftyp_box_of_256_is_not_ico() {
    // A 256-byte box starts 00 00 01 00, the ICO magic.
    let head = ftyp(*b"heic", &[*b"mif1"; 60]);
    assert_eq!(head[..4], [0, 0, 1, 0]);
    assert_eq!(sniff(&head), Some(Format::Heif));
}

#[test]
fn every_known_extension_maps_to_a_format() {
    for ext in KNOWN_EXTENSIONS {
        assert!(from_extension(ext).is_some(), "{ext}");
    }
}
