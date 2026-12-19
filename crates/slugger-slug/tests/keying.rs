//! Glyphs are keyed by font and glyph id together.

mod common;

use common::{key, shapes};
use slugger_core::GlyphCache;
use slugger_slug::{SluggerAtlas, pack};

/// Regression: the first atlas keyed glyphs by glyph id alone, so the same id
/// in two fonts collided.
#[test]
fn same_glyph_id_in_two_fonts_gets_two_entries() {
    let mut atlas = SluggerAtlas::new();
    let a = atlas.insert(key(0, 1), shapes::circle(8));
    let b = atlas.insert(key(1, 1), shapes::square(0.0, 0.0, 1.0, 1.0));
    assert_ne!(a, b);
    assert_eq!(atlas.entry(a).key, key(0, 1));
    assert_eq!(atlas.entry(b).key, key(1, 1));
    assert_eq!(atlas.entry(b).curve_count, 4);
}

#[test]
fn evicting_one_font_leaves_the_other() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::circle(8));
    atlas.insert(key(1, 1), shapes::circle(8));
    atlas.evict(key(0, 1));
    assert!(atlas.get(key(1, 1)).is_some());
    let packed = pack(&atlas).unwrap();
    assert!(packed.glyphs.contains_key(&key(1, 1)));
    assert!(!packed.glyphs.contains_key(&key(0, 1)));
}

#[test]
fn many_fonts_and_glyphs_stay_distinct() {
    let mut atlas = SluggerAtlas::new();
    for f in 0..16 {
        for g in 0..64 {
            atlas.insert(key(f, g), shapes::wobbly(4 + (g as usize % 5), g));
        }
    }
    for f in 0..16 {
        for g in 0..64 {
            let h = atlas.get(key(f, g)).unwrap();
            assert_eq!(atlas.entry(h).key, key(f, g));
            assert_eq!(atlas.entry(h).curve_count as usize, 4 + (g as usize % 5));
        }
    }
}
