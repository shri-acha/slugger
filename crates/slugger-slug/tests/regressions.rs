//! One test per bug fixed so far, so each stays fixed. Tests for bugs that live
//! in another area point there by name.
//!
//! - Same glyph id in two fonts collided: `keying::same_glyph_id_in_two_fonts_gets_two_entries`.
//! - Curves or band lists crossing a row end: `packing_layout::large_atlas_keeps_every_run_inside_one_row`
//!   and the `no_curve_straddles_a_row` unit test in `src/gpu.rs`.
//! - Cubic split, lines as quadratics, closing edges: unit tests in
//!   `slugger-ttf/src/builder.rs` and `slugger-ttf/tests/outlines.rs`.

mod common;

use common::{key, shapes};
use slugger_core::GlyphCache;
use slugger_slug::{SluggerAtlas, pack};

/// Eviction only unlinks the key, so old curves stay in the arrays. Packing must
/// still skip them rather than pack every entry ever inserted.
#[test]
fn pack_skips_stale_entries_left_by_evict() {
    let mut atlas = SluggerAtlas::new();
    for g in 0..100 {
        atlas.insert(key(0, g), shapes::circle(8));
    }
    for g in 0..99 {
        atlas.evict(key(0, g));
    }
    let p = pack(&atlas).unwrap();
    assert_eq!(p.glyphs.len(), 1);
    // one circle: 9 shared texels in a single row
    assert_eq!(p.curve_height(), 1);
    assert!(p.curve_texels[9..].iter().all(|t| *t == [0; 4]));
}

/// A glyph with zero width or height would divide by zero in the band transform.
#[test]
fn flat_glyph_packs_with_zero_band_scale() {
    let mut atlas = SluggerAtlas::new();
    let mut o = shapes::outline(vec![shapes::line([0.0, 0.5], [1.0, 0.5]), shapes::line([1.0, 0.5], [0.0, 0.5])]);
    o.bounds[3] = o.bounds[1];
    atlas.insert(key(0, 1), o);
    let g = pack(&atlas).unwrap().glyphs[&key(0, 1)];
    assert!(g.band_transform.iter().all(|v| v.is_finite()));
    assert_eq!(g.band_transform[1], 0.0);
}

/// Packing twice must give the same bytes: handles are packed in insertion order,
/// not in hash-map order.
#[test]
fn pack_is_deterministic() {
    let mut atlas = SluggerAtlas::new();
    for g in 0..200 {
        atlas.insert(key(g % 3, g), shapes::wobbly(5 + g as usize % 7, g));
    }
    let a = pack(&atlas).unwrap();
    let b = pack(&atlas).unwrap();
    assert_eq!(a.curve_bytes(), b.curve_bytes());
    assert_eq!(a.band_bytes(), b.band_bytes());
    assert_eq!(a.glyphs, b.glyphs);
}
