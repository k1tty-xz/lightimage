//! Decoded pixels in system memory, and the CPU steps every decoder shares.

use lightimage_core::geometry::PixelSize;
use lightimage_core::orientation::Orientation;

/// A decoded image in system memory: 32bpp premultiplied BGRA rows of `4 * size.w` bytes.
#[derive(Clone)]
pub struct CpuImage {
    /// Size in pixels.
    pub size: PixelSize,
    /// The pixels, `4 * size.w * size.h` bytes.
    pub pbgra: Vec<u8>,
    /// Whether any pixel is not fully opaque.
    pub has_alpha: bool,
}

impl CpuImage {
    /// A tightly packed image of `size` from its premultiplied BGRA pixels, with
    /// `has_alpha` found by scanning them.
    #[must_use]
    pub fn packed(size: PixelSize, pbgra: Vec<u8>) -> Self {
        let has_alpha = !opaque(&pbgra);
        Self {
            size,
            pbgra,
            has_alpha,
        }
    }

    /// The premultiplied BGRA bytes of the pixel at `(x, y)`.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = 4 * (y as usize * self.size.w as usize + x as usize);
        [
            self.pbgra[i],
            self.pbgra[i + 1],
            self.pbgra[i + 2],
            self.pbgra[i + 3],
        ]
    }
}

/// Checks that `pixels` holds exactly `size.h` rows of `size.w` pixels.
///
/// # Panics
///
/// If `pbgra` isn't `4 * size.w * size.h` bytes.
pub fn check_layout(pixels: &CpuImage) {
    let needed = 4 * u64::from(pixels.size.w) * u64::from(pixels.size.h);
    assert!(
        pixels.pbgra.len() as u64 == needed,
        "pixel buffer does not match its size"
    );
}

/// Whether every 4-byte pixel has full alpha. Reads all of them, which lets the compiler
/// vectorize it.
fn opaque(pixels: &[u8]) -> bool {
    let pixels = pixels.as_chunks::<4>().0;
    pixels.iter().fold(u8::MAX, |alpha, p| alpha & p[3]) == u8::MAX
}

/// A `w` × `h` image from tightly packed straight-alpha RGBA8 bytes.
#[must_use]
pub fn from_straight_rgba8(w: u32, h: u32, mut rgba: Vec<u8>) -> CpuImage {
    let size = PixelSize { w, h };
    if opaque(&rgba) {
        for p in rgba.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        return CpuImage {
            size,
            pbgra: rgba,
            has_alpha: false,
        };
    }
    for p in rgba.as_chunks_mut::<4>().0 {
        let [red, green, blue, alpha] = *p;
        // `c * alpha / 255`, rounded.
        #[expect(clippy::cast_possible_truncation, reason = "never more than 255")]
        let pre = |c: u8| ((u16::from(c) * u16::from(alpha) + 127) / 255) as u8;
        *p = [pre(blue), pre(green), pre(red), alpha];
    }
    CpuImage {
        size,
        pbgra: rgba,
        has_alpha: true,
    }
}

/// Turns premultiplied BGRA pixels into straight (unpremultiplied) BGRA, in place.
/// Fully transparent pixels stay all zero.
pub fn unpremultiply(pbgra: &mut [u8]) {
    for p in pbgra.as_chunks_mut::<4>().0 {
        let alpha = u16::from(p[3]);
        if alpha == 0 {
            continue;
        }
        for c in &mut p[..3] {
            // `c * 255 / alpha`, rounded, at most 255 (a codec may round `c` above
            // `alpha`).
            let straight = ((u16::from(*c) * 255 + alpha / 2) / alpha).min(255) as u8;
            *c = straight;
        }
    }
}

/// For each of `dst` output pixels along an axis of `src` pixels, the source pixels it
/// covers and how much of each. Output pixel `d` spans source units `[d * src, (d + 1) *
/// src)`, where source pixel `s` spans `[s * dst, (s + 1) * dst)`, so the weights of
/// one output pixel add up to `src`.
fn spans(src: u32, dst: u32) -> Vec<Vec<(u32, u64)>> {
    let (src, dst) = (u64::from(src), u64::from(dst));
    (0..dst)
        .map(|d| {
            let (start, end) = (d * src, (d + 1) * src);
            (start / dst..end.div_ceil(dst))
                .map(|s| {
                    let weight = end.min((s + 1) * dst) - start.max(s * dst);
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "`s` is below `src`, a u32"
                    )]
                    (s as u32, weight)
                })
                .collect()
        })
        .collect()
}

/// `src` shrunk to `to` by averaging the premultiplied pixels each output pixel covers,
/// weighted by area; `src` itself when it is already `to`. `to` must be no larger than
/// `src` on either axis.
#[must_use]
pub fn downscale(src: CpuImage, to: PixelSize) -> CpuImage {
    if to == src.size {
        return src;
    }
    let (xs, ys) = (spans(src.size.w, to.w), spans(src.size.h, to.h));
    let total = u64::from(src.size.w) * u64::from(src.size.h);
    let mut pbgra = Vec::with_capacity(4 * to.w as usize * to.h as usize);
    for row in &ys {
        for column in &xs {
            let mut sum = [0u64; 4];
            for &(y, wy) in row {
                for &(x, wx) in column {
                    for (s, c) in sum.iter_mut().zip(src.pixel(x, y)) {
                        *s += u64::from(c) * wx * wy;
                    }
                }
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a weighted mean of bytes is a byte"
            )]
            pbgra.extend(sum.map(|s| ((s + total / 2) / total) as u8));
        }
    }
    CpuImage::packed(to, pbgra)
}

/// The side of the blocks [`orient`] works in, so that turning stays within the CPU cache.
const BLOCK: usize = 32;

/// `src` with its pixels moved to show it in orientation `o`.
#[must_use]
pub fn orient(src: CpuImage, o: Orientation) -> CpuImage {
    if o == Orientation::Normal {
        return src;
    }
    let (w, h) = (src.size.w as usize, src.size.h as usize);
    let size = o.oriented(src.size);
    let pixels = src.pbgra.as_chunks::<4>().0;
    let mut pbgra = vec![0; src.pbgra.len()];
    if pixels.is_empty() {
        return CpuImage { size, pbgra, ..src };
    }
    let (right, down) = (w - 1, w * (h - 1));
    // The index of the source pixel shown at the top left, and the steps (some of them
    // backwards) to the one shown right of and below a pixel.
    let back = usize::wrapping_neg;
    let (start, dx, dy) = match o {
        Orientation::Normal => (0, 1, w),
        Orientation::MirrorH => (right, back(1), w),
        Orientation::Rotate180 => (right + down, back(1), back(w)),
        Orientation::MirrorV => (down, 1, back(w)),
        Orientation::Transpose => (0, w, 1),
        Orientation::Rotate90 => (down, back(w), 1),
        Orientation::Transverse => (right + down, back(w), back(1)),
        Orientation::Rotate270 => (right, w, back(1)),
    };
    let out_w = size.w as usize;
    let out = pbgra.as_chunks_mut::<4>().0;
    for (band, rows) in out.chunks_mut(BLOCK * out_w).enumerate() {
        for left in (0..out_w).step_by(BLOCK) {
            for (y, row) in rows.chunks_mut(out_w).enumerate() {
                let steps = dy.wrapping_mul(band * BLOCK + y);
                let mut from = start
                    .wrapping_add(steps)
                    .wrapping_add(dx.wrapping_mul(left));
                for pixel in row.iter_mut().skip(left).take(BLOCK) {
                    *pixel = pixels[from];
                    from = from.wrapping_add(dx);
                }
            }
        }
    }
    CpuImage { size, pbgra, ..src }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(w: u32, h: u32, len: usize) -> CpuImage {
        CpuImage {
            size: PixelSize { w, h },
            pbgra: vec![0; len],
            has_alpha: false,
        }
    }

    #[test]
    fn unpremultiply_restores_straight_alpha() {
        // Opaque, half-transparent, nearly transparent, fully transparent.
        let mut pbgra = vec![10, 20, 30, 255, 64, 32, 0, 128, 1, 2, 3, 3, 0, 0, 0, 0];
        unpremultiply(&mut pbgra);
        assert_eq!(
            pbgra,
            [
                10, 20, 30, 255, 128, 64, 0, 128, 85, 170, 255, 3, 0, 0, 0, 0
            ]
        );
    }

    #[test]
    fn exact_buffer_passes() {
        check_layout(&image(3, 2, 24));
    }

    #[test]
    #[should_panic(expected = "pixel buffer does not match")]
    fn short_buffer_panics() {
        check_layout(&image(3, 2, 23));
    }

    #[test]
    #[should_panic(expected = "pixel buffer does not match")]
    fn long_buffer_panics() {
        check_layout(&image(3, 2, 25));
    }
}
