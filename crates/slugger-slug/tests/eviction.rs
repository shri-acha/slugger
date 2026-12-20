//! Eviction frees a glyph's slot and curves, and inserts reuse them, so memory
//! stays bounded when glyphs come and go.

mod common;

use common::{key, shapes};
use slugger_core::GlyphCache;
use slugger_slug::SluggerAtlas;

#[test]
fn insert_after_evict_reuses_curve_space() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::circle(8));
    atlas.insert(key(0, 2), shapes::circle(8));
    atlas.insert(key(0, 3), shapes::circle(8));
    atlas.evict(key(0, 2));
    assert_eq!(atlas.free_curve_slots(), 8);
    let h = atlas.insert(key(0, 4), shapes::square(0.0, 0.0, 1.0, 1.0));
    assert_eq!(atlas.entry(h).curve_start, 8);
    assert_eq!(atlas.free_curve_slots(), 4);
    assert_eq!(atlas.curves.len(), 24);
}

#[test]
fn evicting_the_last_glyph_shrinks_the_curve_array() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::circle(8));
    atlas.insert(key(0, 2), shapes::circle(8));
    atlas.evict(key(0, 2));
    assert_eq!(atlas.curves.len(), 8);
    atlas.evict(key(0, 1));
    assert!(atlas.curves.is_empty() && atlas.is_empty());
    assert_eq!(atlas.free_curve_slots(), 0);
}

#[test]
fn reinserting_a_key_frees_its_old_curves() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::circle(8));
    atlas.insert(key(0, 2), shapes::square(0.0, 0.0, 1.0, 1.0));
    atlas.insert(key(0, 1), shapes::square(0.0, 0.0, 1.0, 1.0));
    assert_eq!(atlas.len(), 2);
    let e = atlas.entry(atlas.get(key(0, 1)).unwrap());
    assert_eq!((e.curve_start, e.curve_count), (0, 4));
    assert_eq!(atlas.free_curve_slots(), 4);
}

#[test]
fn surviving_glyphs_keep_their_curves() {
    let mut atlas = SluggerAtlas::new();
    let outlines: Vec<_> = (0..50).map(|g| shapes::wobbly(3 + g as usize % 9, g)).collect();
    for (g, o) in outlines.iter().enumerate() {
        atlas.insert(key(0, g as u32), o.clone());
    }
    for g in (0..50).step_by(3) {
        atlas.evict(key(0, g));
    }
    for g in (0..50).step_by(3) {
        atlas.insert(key(1, g), shapes::star());
    }
    for (g, o) in outlines.iter().enumerate().filter(|(g, _)| g % 3 != 0) {
        let e = atlas.entry(atlas.get(key(0, g as u32)).unwrap());
        let s = e.curve_start as usize;
        assert_eq!(&atlas.curves[s..s + e.curve_count as usize], &o.curves[..], "glyph {g}");
    }
}

/// Regression: eviction used to leave curves behind, so memory grew forever
/// as glyphs came and went.
#[test]
fn churn_keeps_memory_bounded() {
    let mut atlas = SluggerAtlas::new();
    let live = 64;
    let mut keys: Vec<_> = (0..live).map(|g| key(0, g as u32)).collect();
    for (g, &k) in keys.iter().enumerate() {
        atlas.insert(k, shapes::wobbly(3 + g % 30, g as u32));
    }
    let start_curves = atlas.curves.len();
    for round in 1..20_000u32 {
        let i = (round as usize * 37) % live;
        assert!(atlas.evict(keys[i]));
        keys[i] = key(round, i as u32);
        atlas.insert(keys[i], shapes::wobbly(3 + (round as usize * 7) % 30, round));
    }
    assert_eq!(atlas.len(), live);
    assert_eq!(atlas.glyphs.len(), live, "glyph slots grew");
    assert!(atlas.curves.len() <= start_curves * 3, "curves grew from {start_curves} to {}", atlas.curves.len());
}
