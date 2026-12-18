mod common;

use common::downloaded;
use image_webp::{ColorType, WebPEncoder};
use lightimage_core::format::Format;
use lightimage_core::geometry::PixelSize;
use lightimage_formats::info::{camera, read};

#[test]
fn iphone_heic_has_camera_and_date() {
    let Some(bytes) = downloaded("classic-car.heic") else {
        return;
    };
    let (taken, camera, _) = read(Format::Heif, &bytes);
    assert!(camera.unwrap().contains("iPhone 12 Pro"));
    let taken = taken.unwrap();
    let b = taken.as_bytes();
    assert_eq!(b.len(), 19, "{taken}");
    for (i, c) in b.iter().enumerate() {
        match i {
            4 | 7 | 13 | 16 => assert_eq!(*c, b':', "{taken}"),
            10 => assert_eq!(*c, b' ', "{taken}"),
            _ => assert!(c.is_ascii_digit(), "{taken}"),
        }
    }
}

#[test]
fn heic_size_is_oriented() {
    let Some(bytes) = downloaded("classic-car.heic") else {
        return;
    };
    assert_eq!(
        read(Format::Heif, &bytes).2,
        Some(PixelSize { w: 3024, h: 4032 })
    );
}

#[test]
fn info_reads_all_three_in_one_parse() {
    let Some(bytes) = downloaded("classic-car.heic") else {
        return;
    };
    let (taken, camera, size) = read(Format::Heif, &bytes);
    assert!(camera.unwrap().contains("iPhone 12 Pro"));
    assert_eq!(taken.unwrap().len(), 19);
    assert_eq!(size, Some(PixelSize { w: 3024, h: 4032 }));
}

/// A TIFF block with Make, Model, Orientation and `DateTime` (IFD0 only).
fn exif_with_camera(orientation: u8) -> Vec<u8> {
    let make = b"samsung\0";
    let model = b"SM-A325F\0";
    let date = b"2024:05:06 07:08:09\0";
    let mut t = vec![b'M', b'M', 0, 42, 0, 0, 0, 8, 0, 4];
    let data_at = 8 + 2 + 4 * 12 + 4;
    let entry = |tag: u16, ty: u16, n: u32, v: u32| {
        let mut e = tag.to_be_bytes().to_vec();
        e.extend(ty.to_be_bytes());
        e.extend(n.to_be_bytes());
        e.extend(v.to_be_bytes());
        e
    };
    let off = |k: usize| u32::try_from(data_at + k).unwrap();
    t.extend(entry(0x010F, 2, 8, off(0)));
    t.extend(entry(0x0110, 2, 9, off(8)));
    t.extend(entry(0x0112, 3, 1, u32::from(orientation) << 16));
    t.extend(entry(0x0132, 2, 20, off(17)));
    t.extend([0; 4]);
    t.extend(make);
    t.extend(model);
    t.extend(date);
    t
}

fn webp(exif: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = WebPEncoder::new(&mut out);
    encoder.set_exif_metadata(exif.to_vec());
    encoder.encode(&[0; 4 * 6], 3, 2, ColorType::Rgba8).unwrap();
    out
}

#[test]
fn webp_exif_prefixed() {
    let mut prefixed = b"Exif\0\0".to_vec();
    prefixed.extend(exif_with_camera(6));
    for block in [exif_with_camera(6), prefixed] {
        let bytes = webp(&block);
        assert_eq!(
            read(Format::WebP, &bytes),
            (
                Some("2024:05:06 07:08:09".into()),
                Some("samsung SM-A325F".into()),
                // Orientation 6 swaps the axes of the 3 × 2 image.
                Some(PixelSize { w: 2, h: 3 })
            )
        );
    }
}

#[test]
fn camera_drops_a_repeated_make() {
    assert_eq!(
        camera(Some("Apple"), Some("iPhone 12 Pro")).as_deref(),
        Some("Apple iPhone 12 Pro")
    );
    assert_eq!(
        camera(Some("NIKON CORPORATION"), Some("NIKON D850")).as_deref(),
        Some("NIKON CORPORATION NIKON D850")
    );
    assert_eq!(
        camera(Some(" Canon\0"), Some("canon EOS R5 \0")).as_deref(),
        Some("canon EOS R5")
    );
    assert_eq!(camera(None, Some("X100")).as_deref(), Some("X100"));
    assert_eq!(camera(Some("Sony"), None).as_deref(), Some("Sony"));
    assert_eq!(camera(None, None), None);
}
