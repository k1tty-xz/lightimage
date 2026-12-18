use lightimage_core::geometry::PixelSize;
use lightimage_core::orientation::Orientation::{
    self, MirrorH, MirrorV, Normal, Rotate90, Rotate180, Rotate270, Transpose, Transverse,
};

const ALL: [Orientation; 8] = [
    Normal, MirrorH, Rotate180, MirrorV, Transpose, Rotate90, Transverse, Rotate270,
];

#[test]
fn orientation_from_exif_all_tags() {
    for (tag, o) in (1..=8).zip(ALL) {
        assert_eq!(Orientation::from_exif(tag), o, "tag {tag}");
    }
    assert_eq!(Orientation::from_exif(0), Normal);
    assert_eq!(Orientation::from_exif(9), Normal);
}

#[test]
fn orientation_swaps() {
    for (tag, o) in (1..=8).zip(ALL) {
        assert_eq!(o.swaps_axes(), tag >= 5, "tag {tag}");
        let s = PixelSize { w: 3, h: 2 };
        let swapped = PixelSize { w: 2, h: 3 };
        assert_eq!(o.oriented(s), if tag >= 5 { swapped } else { s });
    }
}
