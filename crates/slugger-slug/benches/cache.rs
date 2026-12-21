//! Cache operations over many glyphs in many fonts.
//! Run with `cargo bench -p slugger-slug --bench cache`.
//!
//! Inputs are `black_box`ed on every call. Batched cases build their input
//! outside the timing and hand the result back, so Criterion drops it after
//! the measurement.

#[path = "../tests/common/shapes.rs"]
mod shapes;

use std::hint::black_box;

use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use slugger_core::{FontId, GlyphCache, GlyphKey, GlyphOutline};
use slugger_slug::SluggerAtlas;

const FONTS: u32 = 10;
const GLYPHS_PER_FONT: u32 = 1000;
const CURVES: usize = 24;

fn keys() -> Vec<GlyphKey> {
    (0..FONTS)
        .flat_map(|f| (0..GLYPHS_PER_FONT).map(move |g| GlyphKey { font: FontId(f), glyph: g }))
        .collect()
}

fn filled(keys: &[GlyphKey], outline: &GlyphOutline) -> SluggerAtlas {
    let mut atlas = SluggerAtlas::new();
    for &k in keys {
        atlas.insert(k, outline.clone());
    }
    atlas
}

fn cache(c: &mut Criterion) {
    let keys = keys();
    let outline = shapes::wobbly(CURVES, 1);
    let mut group = c.benchmark_group("cache_10k_glyphs_10_fonts");
    group.throughput(Throughput::Elements(keys.len() as u64));

    group.bench_function("insert", |b| {
        b.iter_batched(
            || keys.iter().map(|&k| (k, outline.clone())).collect::<Vec<_>>(),
            |items| {
                let mut atlas = SluggerAtlas::new();
                for (k, o) in items {
                    black_box(atlas.insert(black_box(k), o));
                }
                atlas
            },
            BatchSize::LargeInput,
        )
    });

    let atlas = filled(&keys, &outline);
    group.bench_function("get_hit", |b| {
        b.iter(|| {
            let atlas = black_box(&atlas);
            keys.iter().filter_map(|&k| atlas.get(black_box(k))).count()
        })
    });

    group.bench_function("get_or_load_hit", |b| {
        let src = shapes::SynthSource { curves_per_glyph: CURVES, ..Default::default() };
        let mut atlas = filled(&keys, &outline);
        b.iter(|| {
            let atlas = black_box(&mut atlas);
            keys.iter().filter_map(|&k| atlas.get_or_load(black_box(k), &src)).count()
        })
    });

    group.bench_function("get_or_load_miss", |b| {
        let src = shapes::SynthSource { curves_per_glyph: CURVES, ..Default::default() };
        b.iter_batched(
            SluggerAtlas::new,
            |mut atlas| {
                for &k in &keys {
                    black_box(atlas.get_or_load(black_box(k), &src));
                }
                atlas
            },
            BatchSize::LargeInput,
        )
    });

    group.bench_function("evict", |b| {
        b.iter_batched(
            || filled(&keys, &outline),
            |mut atlas| {
                for &k in &keys {
                    black_box(atlas.evict(black_box(k)));
                }
                atlas
            },
            BatchSize::LargeInput,
        )
    });
    group.finish();
}

criterion_group!(benches, cache);
criterion_main!(benches);
