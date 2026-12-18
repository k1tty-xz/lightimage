mod common;

use common::size;
use lightimage_core::orientation::Orientation;
use lightimage_formats::pixels::{CpuImage, downscale, from_straight_rgba8, orient};

type Grid = Vec<Vec<[u8; 4]>>;

/// An opaque `w` × `h` image whose pixel at `(x, y)` is `f(x, y)` as BGRA.
fn image(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> CpuImage {
    let f = &f;
    let pbgra = (0..h)
        .flat_map(|y| (0..w).flat_map(move |x| f(x, y)))
        .collect();
    CpuImage {
        size: size(w, h),
        pbgra,
        has_alpha: false,
    }
}

/// The rows of `img` as pixels.
fn grid(img: &CpuImage) -> Grid {
    (0..img.size.h)
        .map(|y| {
            (0..img.size.w)
                .map(|x| {
                    let i = (y * img.size.w + x) as usize * 4;
                    img.pbgra[i..i + 4].try_into().unwrap()
                })
                .collect()
        })
        .collect()
}

/// A 2 × 3 image whose pixels all differ: pixel `(x, y)` is `[x, y, 0, 255]`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the coordinates are below 3"
)]
fn two_by_three() -> CpuImage {
    image(2, 3, |x, y| [x as u8, y as u8, 0, 255])
}

#[test]
fn straight_to_premultiplied_bgra() {
    let img = from_straight_rgba8(1, 1, vec![200, 100, 50, 128]);
    assert_eq!(img.size, size(1, 1));
    let expected = [25, 50, 100, 128];
    assert!(
        img.pbgra
            .iter()
            .zip(expected)
            .all(|(&a, e)| a.abs_diff(e) <= 1),
        "{:?}",
        img.pbgra
    );
    assert!(img.has_alpha);

    let opaque = from_straight_rgba8(1, 1, vec![200, 100, 50, 255]);
    assert_eq!(opaque.pbgra, [50, 100, 200, 255]);
    assert!(!opaque.has_alpha);
}

#[test]
fn downscale_box_average() {
    let halves = image(4, 2, |x, _| if x < 2 { [255; 4] } else { [0, 0, 0, 255] });
    let small = downscale(halves, size(2, 1));
    assert_eq!(small.size, size(2, 1));
    assert_eq!(small.pbgra, [255, 255, 255, 255, 0, 0, 0, 255]);

    #[expect(clippy::cast_possible_truncation, reason = "at most 80")]
    let ramp = image(3, 3, |x, y| [(10 * (3 * y + x)) as u8, 0, 0, 255]);
    assert_eq!(downscale(ramp.clone(), size(1, 1)).pbgra, [40, 0, 0, 255]);

    let same = downscale(ramp.clone(), ramp.size);
    assert_eq!((same.size, same.pbgra), (ramp.size, ramp.pbgra));
}

#[test]
fn downscale_non_integer_ratio_weights_by_area() {
    // Three columns 0, 90, 180 into two: each output pixel covers 1.5 source pixels.
    let cols = image(3, 1, |x, _| [[0, 90, 180][x as usize], 0, 0, 255]);
    assert_eq!(
        downscale(cols, size(2, 1)).pbgra,
        [30, 0, 0, 255, 150, 0, 0, 255]
    );
}

#[test]
fn orient_matches_wic_semantics() {
    let src = two_by_three();
    let g = grid(&src);
    let (tl, tr, bl, br) = (g[0][0], g[0][1], g[2][0], g[2][1]);
    // As in tests/wic.rs, the source corners as shown: top-left, top-right, bottom-left,
    // bottom-right.
    let cases = [
        (1, [tl, tr, bl, br]),
        (2, [tr, tl, br, bl]),
        (3, [br, bl, tr, tl]),
        (4, [bl, br, tl, tr]),
        (5, [tl, bl, tr, br]),
        (6, [bl, tl, br, tr]),
        (7, [br, tr, bl, tl]),
        (8, [tr, br, tl, bl]),
    ];
    for (tag, expected) in cases {
        let out = orient(src.clone(), Orientation::from_exif(tag));
        let shown = if tag >= 5 { size(3, 2) } else { size(2, 3) };
        assert_eq!(out.size, shown, "tag {tag}");
        let g = grid(&out);
        let (top, bottom) = (&g[0], &g[g.len() - 1]);
        let corners = [
            top[0],
            top[top.len() - 1],
            bottom[0],
            bottom[bottom.len() - 1],
        ];
        assert_eq!(corners, expected, "tag {tag}");
    }
}
