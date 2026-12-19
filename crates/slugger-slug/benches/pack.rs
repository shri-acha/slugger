//! Packing the atlas into texture data. `pack` rebuilds everything, so its cost
//! is paid on every change to the set of cached glyphs.
//! Run with `cargo bench -p slugger-slug --bench pack`.

#[path = "../tests/common/shapes.rs"]
mod shapes;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use slugger_core::{FontId, GlyphCache, GlyphKey};
use slugger_slug::{SluggerAtlas, pack};

fn atlas(glyphs: u32, curves: usize) -> SluggerAtlas {
    let mut atlas = SluggerAtlas::new();
    for g in 0..glyphs {
        atlas.insert(GlyphKey { font: FontId(g % 10), glyph: g }, shapes::wobbly(curves, g));
    }
    atlas
}

fn packing(c: &mut Criterion) {
    let mut group = c.benchmark_group("pack");
    for (glyphs, curves) in [(100, 24), (1_000, 24), (10_000, 24), (1_000, 96)] {
        let a = atlas(glyphs, curves);
        group.throughput(Throughput::Elements(glyphs as u64));
        group.bench_with_input(BenchmarkId::new(format!("{curves}_curves"), glyphs), &a, |b, a| {
            b.iter(|| pack(a).unwrap())
        });
    }

    // the same atlas after heavy churn: 90% of glyphs evicted
    let mut churned = atlas(10_000, 24);
    for g in 0..9_000 {
        churned.evict(GlyphKey { font: FontId(g % 10), glyph: g });
    }
    group.throughput(Throughput::Elements(1_000));
    group.bench_function("after_90pct_evicted/1000_live", |b| b.iter(|| pack(&churned).unwrap()));
    group.finish();
}

criterion_group!(benches, packing);
criterion_main!(benches);
