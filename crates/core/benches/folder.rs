//! Building the list of a folder's images, which the viewer does on its window thread.
//!
//! The app compares names with Explorer's `StrCmpLogicalW`, which only Windows has, so the
//! comparison here is a plain one. What the numbers show is the rest of the work, and how it
//! grows with the folder.

use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::Duration;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use lightimage_core::folder::{FolderList, filter_images};

/// `count` camera-like names in the order a folder may return them.
fn names(count: u32) -> Vec<PathBuf> {
    (0..count)
        .map(|i| {
            let n = i.wrapping_mul(7919) % count;
            let ext = ["jpg", "heic", "txt", "png"][n as usize % 4];
            Path::new("C:/Users/someone/Pictures/2026").join(format!("IMG_{n:05}.{ext}"))
        })
        .collect()
}

fn folder(c: &mut Criterion) {
    let mut group = c.benchmark_group("folder");
    for count in [10, 1_000, 50_000] {
        let names = names(count);
        let current = filter_images(names.clone())[0].clone();
        group.bench_function(format!("filter-{count}"), |b| {
            b.iter_batched(|| names.clone(), filter_images, BatchSize::LargeInput);
        });
        let images = filter_images(names);
        group.bench_function(format!("sort-{count}"), |b| {
            b.iter_batched(
                || images.clone(),
                |files| black_box(FolderList::new(files, &current, str::cmp)),
                BatchSize::LargeInput,
            );
        });
    }
    group.finish();
}

criterion_group! {
    name = benches;
    config = Criterion::default()
        .sample_size(15)
        .warm_up_time(Duration::from_millis(300))
        .measurement_time(Duration::from_secs(1));
    targets = folder
}
criterion_main!(benches);
