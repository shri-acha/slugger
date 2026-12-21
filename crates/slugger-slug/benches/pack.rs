//! Packing the atlas into texture data: a full `pack`, and `Packer::sync`
//! on a large atlas, unchanged or after small changes. Uses only API that
//! existed before `TrackedAtlas`, so the same file can time older revisions;
//! the opt-in path is in `benches/tracked.rs`.
//! Run with `cargo bench -p slugger-slug --bench pack`.
//!
//! Every timed call gets `black_box`ed inputs (packer and atlas) and its
//! result is consumed. Teardown is kept out of the timing: outputs are
//! dropped after the measurement (`iter_with_large_drop`), and changed syncs
//! use `iter_batched_ref`, so the prepared packer and atlas are dropped
//! outside it too.

#[path = "../tests/common/shapes.rs"]
mod shapes;

use std::hint::black_box;

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use slugger_core::{FontId, GlyphCache, GlyphKey};
use slugger_slug::{PackUpdate, Packer, SluggerAtlas, pack};

fn atlas(glyphs: u32, curves: usize) -> SluggerAtlas {
    let mut atlas = SluggerAtlas::new();
    for g in 0..glyphs {
        atlas.insert(GlyphKey { font: FontId(g % 10), glyph: g }, shapes::wobbly(curves, g));
    }
    atlas
}

/// Seed for a replacement outline. `wobbly` uses its seed modulo 5, so the
/// offset must not be a multiple of 5 or the "new" outline is the old one.
fn replacement_seed(g: u32) -> u32 {
    g + 50_001
}

/// A synced packer and its atlas, then `n` changes: `same_key` re-inserts
/// existing keys with new outlines, otherwise `n` keys are evicted and `n`
/// new keys added.
fn changed(n: u32, same_key: bool) -> (Packer, SluggerAtlas) {
    let mut p = Packer::new();
    let mut a = atlas(10_000, 24);
    p.sync(&a).unwrap();
    for g in 0..n {
        let old = GlyphKey { font: FontId(g % 10), glyph: g };
        if same_key {
            a.insert(old, shapes::wobbly(24, replacement_seed(g)));
        } else {
            a.evict(old);
            a.insert(GlyphKey { font: FontId(99), glyph: g }, shapes::wobbly(24, replacement_seed(g)));
        }
    }
    (p, a)
}

fn packing(c: &mut Criterion) {
    let mut group = c.benchmark_group("pack");
    for (glyphs, curves) in [(100, 24), (1_000, 24), (10_000, 24), (1_000, 96)] {
        let a = atlas(glyphs, curves);
        group.throughput(Throughput::Elements(glyphs as u64));
        group.bench_with_input(BenchmarkId::new(format!("{curves}_curves"), glyphs), &a, |b, a| {
            b.iter_with_large_drop(|| pack(black_box(a)).unwrap())
        });
    }

    // the same atlas after heavy churn: 90% of glyphs evicted
    let mut churned = atlas(10_000, 24);
    for g in 0..9_000 {
        churned.evict(GlyphKey { font: FontId(g % 10), glyph: g });
    }
    group.throughput(Throughput::Elements(1_000));
    group.bench_function("after_90pct_evicted/1000_live", |b| {
        b.iter_with_large_drop(|| pack(black_box(&churned)).unwrap())
    });
    group.finish();

    // incremental, unchanged: warmed once, then the same atlas again
    let mut group = c.benchmark_group("sync_unchanged");
    for glyphs in [100u32, 1_000, 10_000] {
        let a = atlas(glyphs, 24);
        let mut p = Packer::new();
        p.sync(&a).unwrap();
        assert_eq!(p.sync(&a).unwrap(), PackUpdate::default());
        group.throughput(Throughput::Elements(glyphs as u64));
        group.bench_function(BenchmarkId::from_parameter(glyphs), |b| {
            b.iter(|| black_box(black_box(&mut p).sync(black_box(&a)).unwrap()))
        });
    }
    group.finish();

    // incremental: a 10,000-glyph atlas that is already packed
    let mut group = c.benchmark_group("sync_10000");
    {
        let a = atlas(10_000, 24);
        group.throughput(Throughput::Elements(10_000));
        group.bench_function("initial", |b| {
            b.iter_batched_ref(Packer::new, |p| black_box(p).sync(black_box(&a)).unwrap(), BatchSize::LargeInput)
        });
    }
    for g in 0..100 {
        assert_ne!(shapes::wobbly(24, g), shapes::wobbly(24, replacement_seed(g)), "replacement {g} has the old geometry");
    }
    for (label, same_key) in [("evict_add_new_keys", false), ("replace_same_key", true)] {
        for n in [10u32, 100] {
            let (mut p, a) = changed(n, same_key);
            let u = p.sync(&a).unwrap();
            assert!(!u.curve_rows.is_empty() && !u.band_rows.is_empty(), "{label} {n} reported nothing");
            group.throughput(Throughput::Elements(n as u64));
            group.bench_function(format!("{label}_{n}"), |b| {
                b.iter_batched_ref(
                    || changed(n, same_key),
                    |(p, a)| black_box(p).sync(black_box(&*a)).unwrap(),
                    BatchSize::LargeInput,
                )
            });
        }
    }
    group.finish();
}

criterion_group!(benches, packing);
criterion_main!(benches);
