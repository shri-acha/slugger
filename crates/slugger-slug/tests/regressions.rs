//! One test per bug fixed so far, so each stays fixed. Tests for bugs that live
//! in another area point there by name.
//!
//! - Same glyph id in two fonts collided: `keying::same_glyph_id_in_two_fonts_gets_two_entries`.
//! - Curves or band lists crossing a row end: `packing_layout::large_atlas_keeps_every_run_inside_one_row`
//!   and the `no_curve_straddles_a_row` unit test in `src/gpu.rs`.
//! - Empty glyphs left past the end of `curves` after eviction shrank it:
//!   `empty_glyph_after_tail_shrink_*` and `empty_glyph_in_hole_after_shrink_to_zero_*`.
//! - Cubic split, lines as quadratics, closing edges: unit tests in
//!   `slugger-ttf/src/builder.rs` and `slugger-ttf/tests/outlines.rs`.

mod common;

use std::collections::HashSet;

use common::check::{check_glyph, coverage_samples, decode_glyph};
use common::{key, shapes};
use slugger_core::{GlyphCache, GlyphKey, GlyphOutline};
use slugger_slug::{PackedAtlas, Packer, SluggerAtlas, TrackedAtlas, pack};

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

/// How a scenario's atlas reaches the textures. Each runs as its own test so
/// one path failing cannot hide another.
#[derive(Clone, Copy, Debug)]
enum Path {
    /// `pack` of the atlas as it stands
    Pack,
    /// one `Packer` synced after every step (warm), checked against a fresh `Packer`
    Sync,
    /// one `Packer` with `sync_tracked` after every step
    Tracked,
}

fn empty(advance: f32) -> GlyphOutline {
    GlyphOutline { curves: Vec::new(), bounds: [0.0; 4], advance }
}

/// A `TrackedAtlas` and the packer that follows it along one `Path`.
struct Run {
    path: Path,
    t: TrackedAtlas,
    warm: Packer,
}

impl Run {
    fn new(path: Path) -> Self {
        Self { path, t: TrackedAtlas::new(), warm: Packer::new() }
    }

    /// Changes the atlas, then syncs the warm packer (if the path has one).
    fn step(&mut self, f: impl FnOnce(&mut TrackedAtlas)) {
        f(&mut self.t);
        match self.path {
            Path::Pack => {}
            Path::Sync => drop(self.warm.sync(&self.t).unwrap()),
            Path::Tracked => drop(self.warm.sync_tracked(&self.t).unwrap()),
        }
    }

    /// Checks the atlas and this path's textures (see `assert_live`).
    fn check(&self, live: &[(GlyphKey, GlyphOutline)], gone: &[GlyphKey], label: &str) {
        let label = format!("{:?} {label}", self.path);
        match self.path {
            Path::Pack => assert_live(&self.t, &pack(&self.t).unwrap(), live, gone, &label),
            Path::Sync => {
                let mut fresh = Packer::new();
                fresh.sync(&self.t).unwrap();
                assert_same_glyphs(self.warm.packed(), fresh.packed(), &format!("{label}: warm vs fresh sync"));
                assert_live(&self.t, self.warm.packed(), live, gone, &label);
            }
            Path::Tracked => assert_live(&self.t, self.warm.packed(), live, gone, &label),
        }
    }
}

/// Same live keys, and each glyph decodes and renders the same.
fn assert_same_glyphs(a: &PackedAtlas, b: &PackedAtlas, label: &str) {
    let keys = |p: &PackedAtlas| p.glyphs.keys().copied().collect::<HashSet<_>>();
    assert_eq!(keys(a), keys(b), "{label}: live keys");
    for &k in a.glyphs.keys() {
        assert_eq!(decode_glyph(a, k), decode_glyph(b, k), "{label}: {k:?} data");
        let bounds = [-0.1, -0.1, 1.1, 1.1];
        assert_eq!(coverage_samples(a, k, bounds), coverage_samples(b, k, bounds), "{label}: {k:?} coverage");
    }
}

/// Every live entry's curve range lies inside `curves`, the packed glyphs
/// are exactly `live`, drawn ones render correctly, empty ones keep their
/// advance and draw nothing, and the result matches a fresh `pack`.
fn assert_live(t: &TrackedAtlas, p: &PackedAtlas, live: &[(GlyphKey, GlyphOutline)], gone: &[GlyphKey], label: &str) {
    for (k, o) in live {
        let e = t.entry(t.get(*k).unwrap_or_else(|| panic!("{label}: {k:?} not cached")));
        let end = e.curve_start as usize + e.curve_count as usize;
        assert!(end <= t.curves.len(), "{label}: {k:?} curves {}..{end} outside 0..{}", e.curve_start, t.curves.len());
        assert_eq!(e.advance_width, o.advance, "{label}: {k:?} advance");
        if o.curves.is_empty() {
            assert_eq!(e.curve_count, 0, "{label}: {k:?}");
            let c = coverage_samples(p, *k, [-0.5, -0.5, 1.5, 1.5]);
            assert!(c.iter().all(|&v| v == 0.0), "{label}: empty {k:?} draws {c:?}");
        } else {
            assert!(check_glyph(p, *k, o, label) > 300, "{label}: {k:?} too few pixels checked");
        }
    }
    for k in gone {
        assert!(t.get(*k).is_none() && !p.glyphs.contains_key(k), "{label}: evicted {k:?} still there");
    }
    assert_eq!(p.glyphs.len(), live.len(), "{label}: packed glyphs");
    assert_same_glyphs(p, &pack(t).unwrap(), &format!("{label} vs fresh pack"));
}

/// Regression: an empty glyph inserted at the end of `curves` kept
/// `curve_start` there (8..8). Evicting the rectangle before it shrank
/// `curves` to 4, and packing then sliced `curves[8..8]` and panicked.
fn empty_glyph_after_tail_shrink(path: Path) {
    let (a, b, e, c) = (key(0, 1), key(0, 2), key(0, 3), key(0, 4));
    let ra = shapes::square(0.1, 0.1, 0.9, 0.9);
    let rb = shapes::square(0.2, 0.0, 0.6, 1.0);
    let rc = shapes::square(0.0, 0.3, 1.0, 0.7);
    let mut r = Run::new(path);
    r.step(|t| { t.insert(a, ra.clone()); });
    r.step(|t| { t.insert(b, rb.clone()); });
    r.step(|t| { t.insert(e, empty(0.25)); });
    r.check(&[(a, ra.clone()), (b, rb), (e, empty(0.25))], &[], "before eviction");
    r.step(|t| assert!(t.evict(b)));
    assert_eq!(r.t.curves.len(), 4, "{path:?}: storage shrank to one rectangle");
    r.check(&[(a, ra.clone()), (e, empty(0.25))], &[b], "after eviction");
    // the freed curves and texture space are reused, not grown past
    let height = r.warm.packed().curve_height();
    r.step(|t| { t.insert(c, rc.clone()); });
    assert_eq!(r.t.curves.len(), 8, "{path:?}: reinsert reuses freed curves");
    assert_eq!(r.warm.packed().curve_height(), height, "{path:?}: reinsert reuses texture rows");
    r.check(&[(a, ra), (e, empty(0.25)), (c, rc)], &[b], "after reuse");
}

/// Regression: an empty glyph inserted into an interior hole took the hole's
/// start (4..4). Evicting the tail coalesced the hole into it, and evicting
/// the first rectangle shrank `curves` to zero, leaving the empty glyph past
/// the end.
fn empty_glyph_in_hole_after_shrink_to_zero(path: Path) {
    let (a, b, c, e, d) = (key(0, 1), key(0, 2), key(0, 3), key(1, 1), key(1, 2));
    let rd = shapes::ring();
    let mut r = Run::new(path);
    r.step(|t| { t.insert(a, shapes::square(0.1, 0.1, 0.9, 0.9)); });
    r.step(|t| { t.insert(b, shapes::square(0.2, 0.0, 0.6, 1.0)); });
    r.step(|t| { t.insert(c, shapes::square(0.0, 0.3, 1.0, 0.7)); });
    r.step(|t| assert!(t.evict(b)));
    r.step(|t| { t.insert(e, empty(0.5)); });
    r.step(|t| assert!(t.evict(c)));
    r.step(|t| assert!(t.evict(a)));
    assert!(r.t.curves.is_empty(), "{path:?}: storage shrank to zero");
    assert_eq!(r.t.free_curve_slots(), 0);
    r.check(&[(e, empty(0.5))], &[a, b, c], "at zero");
    // the slot and curves freed by eviction are reused
    let slots = r.t.glyphs.len();
    r.step(|t| { t.insert(d, rd.clone()); });
    assert_eq!((r.t.glyphs.len(), r.t.curves.len()), (slots, rd.curves.len()), "{path:?}: reuse");
    r.check(&[(e, empty(0.5)), (d, rd)], &[a, b, c], "after reuse");
}

#[test]
fn empty_glyph_after_tail_shrink_pack() {
    empty_glyph_after_tail_shrink(Path::Pack);
}

#[test]
fn empty_glyph_after_tail_shrink_sync() {
    empty_glyph_after_tail_shrink(Path::Sync);
}

#[test]
fn empty_glyph_after_tail_shrink_tracked() {
    empty_glyph_after_tail_shrink(Path::Tracked);
}

#[test]
fn empty_glyph_in_hole_after_shrink_to_zero_pack() {
    empty_glyph_in_hole_after_shrink_to_zero(Path::Pack);
}

#[test]
fn empty_glyph_in_hole_after_shrink_to_zero_sync() {
    empty_glyph_in_hole_after_shrink_to_zero(Path::Sync);
}

#[test]
fn empty_glyph_in_hole_after_shrink_to_zero_tracked() {
    empty_glyph_in_hole_after_shrink_to_zero(Path::Tracked);
}
