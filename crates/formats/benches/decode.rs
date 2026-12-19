//! How long the bundled decoders take on 12 MP photos, to a window's size and to full size,
//! and the pixel work around them. `scripts/bench.py` makes the files first.

use std::hint::black_box;
use std::path::PathBuf;
use std::time::Duration;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use lightimage_core::format::{Format, sniff};
use lightimage_core::geometry::{PixelSize, fit_within};
use lightimage_core::orientation::Orientation;
use lightimage_formats::pixels::{CpuImage, downscale, from_straight_rgba8, orient};
use lightimage_formats::{decode, info};

/// The texture limit of a Direct3D 11 device.
const MAX_TEXTURE: u32 = 16384;
/// The drawing area of a maximized window on a 2560x1440 and on a 3840x2160 screen.
const BOXES: [(&str, PixelSize); 2] = [
    ("fit-1440p", PixelSize { w: 2560, h: 1360 }),
    ("fit-4k", PixelSize { w: 3840, h: 2040 }),
];

fn corpus(name: &str) -> (Format, Vec<u8>) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/bench/corpus");
    let bytes = std::fs::read(dir.join(name))
        .unwrap_or_else(|e| panic!("{name}: {e}; run scripts/bench.py, which makes it"));
    (sniff(&bytes).expect("a known format"), bytes)
}

/// Every still, to a window and to full size.
fn stills(c: &mut Criterion) {
    for name in [
        "photo.heic",
        "photo-8bit.avif",
        "photo-10bit-tiled.avif",
        "photo-lossy.webp",
        "photo-lossless.webp",
    ] {
        let (format, bytes) = corpus(name);
        let mut group = c.benchmark_group(name);
        for (label, max) in BOXES
            .map(|(l, s)| (l, Some(s)))
            .into_iter()
            .chain([("full", None)])
        {
            group.bench_function(label, |b| {
                b.iter(|| black_box(decode(format, &bytes, max, MAX_TEXTURE).expect("decode")));
            });
        }
        // What the information card reads, on top of the decode.
        group.bench_function("info", |b| b.iter(|| black_box(info::read(format, &bytes))));
        group.finish();
    }
}

/// One frame of an animation, averaged over a whole loop.
fn animations(c: &mut Criterion) {
    for name in ["anim-1080.webp", "anim-800.gif"] {
        let (format, bytes) = corpus(name);
        let mut group = c.benchmark_group(name);
        group.bench_function("first-frame", |b| {
            b.iter(|| black_box(decode(format, &bytes, None, MAX_TEXTURE).expect("decode")));
        });
        let (mut animation, _) = decode(format, &bytes, None, MAX_TEXTURE)
            .expect("decode")
            .animation
            .expect("an animation");
        group.bench_function("next-frame", |b| {
            b.iter(|| {
                if animation.next_frame().expect("a frame").is_none() {
                    animation.rewind();
                }
            });
        });
        group.finish();
    }
}

/// A 12 MP image with every byte value, and alpha.
fn image() -> CpuImage {
    let size = PixelSize { w: 4032, h: 3024 };
    let pixels = (0..size.w * size.h).flat_map(|i| {
        let v = (i.wrapping_mul(2_654_435_761) >> 24) as u8;
        [v, v ^ 0x55, v / 2, 255]
    });
    CpuImage::packed(size, pixels.collect())
}

fn pixel_work(c: &mut Criterion) {
    let image = image();
    let mut group = c.benchmark_group("pixels-12mp");
    for (label, max) in BOXES {
        let to = fit_within(image.size, max);
        group.bench_function(format!("downscale-{label}"), |b| {
            b.iter_batched(
                || image.clone(),
                |i| downscale(i, to),
                BatchSize::LargeInput,
            );
        });
    }
    let PixelSize { w, h } = image.size;
    group.bench_function("rgba-to-pbgra", |b| {
        b.iter_batched(
            || image.pbgra.clone(),
            |rgba| from_straight_rgba8(w, h, rgba),
            BatchSize::LargeInput,
        );
    });
    group.bench_function("rotate-90", |b| {
        b.iter_batched(
            || image.clone(),
            |i| orient(i, Orientation::from_exif(6)),
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

criterion_group! {
    name = benches;
    config = Criterion::default()
        .sample_size(15)
        .warm_up_time(Duration::from_millis(500))
        .measurement_time(Duration::from_secs(2));
    targets = stills, animations, pixel_work
}
criterion_main!(benches);
