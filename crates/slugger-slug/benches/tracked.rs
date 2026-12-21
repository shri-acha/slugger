//! The opt-in `TrackedAtlas` + `Packer::sync_tracked` path, next to the same
//! work through the original API, so the cost of tracking is visible.
//! Run with `cargo bench -p slugger-slug --bench tracked`.
//! Same rules as `benches/pack.rs`: black-boxed inputs, consumed results,
//! teardown outside the timing.

#[path = "../tests/common/shapes.rs"]
mod shapes;

use std::hint::black_box;

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use slugger_core::{FontId, GlyphCache, GlyphKey, GlyphOutline};
use slugger_slug::{PackUpdate, Packer, SluggerAtlas, TrackedAtlas};

fn key(g: u32) -> GlyphKey {
    GlyphKey { font: FontId(g % 10), glyph: g }
}

fn tracked(glyphs: u32, curves: usize) -> TrackedAtlas {
    let mut atlas = TrackedAtlas::new();
    for g in 0..glyphs {
        atlas.insert(key(g), shapes::wobbly(curves, g));
    }
    atlas
}

/// See `replacement_seed` in benches/pack.rs: not a multiple of 5 apart.
fn replacement_seed(g: u32) -> u32 {
    g + 50_001
}

/// As `changed` in benches/pack.rs, through the tracked API.
fn changed(n: u32, same_key: bool) -> (Packer, TrackedAtlas) {
    let mut p = Packer::new();
    let mut a = tracked(10_000, 24);
    p.sync_tracked(&a).unwrap();
    for g in 0..n {
        if same_key {
            a.insert(key(g), shapes::wobbly(24, replacement_seed(g)));
        } else {
            a.evict(key(g));
            a.insert(GlyphKey { font: FontId(99), glyph: g }, shapes::wobbly(24, replacement_seed(g)));
        }
    }
    (p, a)
}

fn sync(c: &mut Criterion) {
    let mut group = c.benchmark_group("tracked_unchanged");
    for glyphs in [100u32, 1_000, 10_000] {
        let a = tracked(glyphs, 24);
        let mut p = Packer::new();
        p.sync_tracked(&a).unwrap();
        assert_eq!(p.sync_tracked(&a).unwrap(), PackUpdate::default());
        group.throughput(Throughput::Elements(glyphs as u64));
        group.bench_function(BenchmarkId::from_parameter(glyphs), |b| {
            b.iter(|| black_box(black_box(&mut p).sync_tracked(black_box(&a)).unwrap()))
        });
    }
    group.finish();

    let mut group = c.benchmark_group("tracked_10000");
    {
        let a = tracked(10_000, 24);
        group.throughput(Throughput::Elements(10_000));
        group.bench_function("initial", |b| {
            b.iter_batched_ref(Packer::new, |p| black_box(p).sync_tracked(black_box(&a)).unwrap(), BatchSize::LargeInput)
        });
    }
    // conservative invalidation: after atlas_mut with no write, everything is
    // repacked and reported
    group.bench_function("after_atlas_mut_unchanged", |b| {
        b.iter_batched_ref(
            || {
                let a = tracked(10_000, 24);
                let mut p = Packer::new();
                p.sync_tracked(&a).unwrap();
                (p, a)
            },
            |(p, a)| {
                let _ = a.atlas_mut();
                black_box(p).sync_tracked(black_box(&*a)).unwrap()
            },
            BatchSize::LargeInput,
        )
    });
    // conservative invalidation: a raw sync in between, then a tracked one
    group.bench_function("after_raw_sync_unchanged", |b| {
        b.iter_batched_ref(
            || {
                let a = tracked(10_000, 24);
                let mut p = Packer::new();
                p.sync_tracked(&a).unwrap();
                p.sync(&a).unwrap();
                (p, a)
            },
            |(p, a)| black_box(p).sync_tracked(black_box(&*a)).unwrap(),
            BatchSize::LargeInput,
        )
    });
    // crossing cost: the first raw sync after tracked work repacks everything
    group.bench_function("raw_after_tracked_unchanged", |b| {
        b.iter_batched_ref(
            || {
                let a = tracked(10_000, 24);
                let mut p = Packer::new();
                p.sync_tracked(&a).unwrap();
                (p, a)
            },
            |(p, a)| black_box(p).sync(black_box(a.atlas())).unwrap(),
            BatchSize::LargeInput,
        )
    });
    for g in 0..100 {
        assert_ne!(shapes::wobbly(24, g), shapes::wobbly(24, replacement_seed(g)), "replacement {g} has the old geometry");
    }
    for (label, same_key) in [("evict_add_new_keys", false), ("replace_same_key", true)] {
        for n in [10u32, 100] {
            let (mut p, a) = changed(n, same_key);
            let u = p.sync_tracked(&a).unwrap();
            assert!(!u.is_empty() && u.curve_rows.len() < 50, "{label} {n}: not incremental: {}", u.curve_rows.len());
            group.throughput(Throughput::Elements(n as u64));
            group.bench_function(format!("{label}_{n}"), |b| {
                b.iter_batched_ref(
                    || changed(n, same_key),
                    |(p, a)| black_box(p).sync_tracked(black_box(&*a)).unwrap(),
                    BatchSize::LargeInput,
                )
            });
        }
    }
    group.finish();
}

/// Tracked mutations against the same calls on a plain atlas.
fn mutations(c: &mut Criterion) {
    let keys: Vec<GlyphKey> = (0..10_000).map(key).collect();
    let outline = shapes::wobbly(24, 1);
    let items = || keys.iter().map(|&k| (k, outline.clone())).collect::<Vec<(GlyphKey, GlyphOutline)>>();
    let mut group = c.benchmark_group("mutate_10k");
    group.throughput(Throughput::Elements(keys.len() as u64));

    fn fill<A: GlyphCache>(mut a: A, items: Vec<(GlyphKey, GlyphOutline)>) -> A {
        for (k, o) in items {
            black_box(a.insert(black_box(k), o));
        }
        a
    }
    fn drain<A: GlyphCache>(mut a: A, keys: &[GlyphKey]) -> A {
        for &k in keys {
            black_box(a.evict(black_box(k)));
        }
        a
    }
    group.bench_function("insert/plain", |b| {
        b.iter_batched(items, |i| fill(SluggerAtlas::new(), i), BatchSize::LargeInput)
    });
    group.bench_function("insert/tracked", |b| {
        b.iter_batched(items, |i| fill(TrackedAtlas::new(), i), BatchSize::LargeInput)
    });
    group.bench_function("evict/plain", |b| {
        b.iter_batched(|| fill(SluggerAtlas::new(), items()), |a| drain(a, &keys), BatchSize::LargeInput)
    });
    group.bench_function("evict/tracked", |b| {
        b.iter_batched(|| fill(TrackedAtlas::new(), items()), |a| drain(a, &keys), BatchSize::LargeInput)
    });
    let plain = fill(SluggerAtlas::new(), items());
    let tracked = fill(TrackedAtlas::new(), items());
    group.bench_function("get_hit/plain", |b| {
        b.iter(|| {
            let a = black_box(&plain);
            keys.iter().filter_map(|&k| a.get(black_box(k))).count()
        })
    });
    group.bench_function("get_hit/tracked", |b| {
        b.iter(|| {
            let a = black_box(&tracked);
            keys.iter().filter_map(|&k| a.get(black_box(k))).count()
        })
    });
    group.finish();
}

criterion_group!(benches, sync, mutations);
criterion_main!(benches);
