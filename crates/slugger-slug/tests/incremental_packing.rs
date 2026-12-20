//! `Packer::sync` repacks only what changed and reuses the texture space of
//! evicted glyphs, and the result draws the same as a fresh `pack`.

mod common;

use common::check::{check_glyph, check_glyph_grid, coverage_samples};
use common::{key, shapes};
use slugger_core::{GlyphCache, GlyphKey};
use slugger_slug::{PackUpdate, Packer, SluggerAtlas, pack};

fn filled(n: u32) -> SluggerAtlas {
    let mut atlas = SluggerAtlas::new();
    for g in 0..n {
        atlas.insert(key(g % 5, g), shapes::wobbly(3 + g as usize % 30, g));
    }
    atlas
}

/// Every live glyph draws the same from `packer` as from a fresh `pack`.
fn assert_matches_fresh_pack(atlas: &SluggerAtlas, packer: &Packer) {
    let fresh = pack(atlas).unwrap();
    let inc = packer.packed();
    assert_eq!(inc.glyphs.len(), fresh.glyphs.len());
    for k in fresh.glyphs.keys() {
        let bounds = atlas.entry(atlas.get(*k).unwrap()).bounds;
        assert_eq!(coverage_samples(inc, *k, bounds), coverage_samples(&fresh, *k, bounds), "{k:?}");
    }
}

#[test]
fn sync_with_no_changes_does_nothing() {
    let atlas = filled(100);
    let mut packer = Packer::new();
    assert!(packer.sync(&atlas).unwrap().grew);
    assert_eq!(packer.sync(&atlas).unwrap(), PackUpdate::default());
}

#[test]
fn adding_one_glyph_touches_one_row_of_each_texture() {
    let mut atlas = filled(3000);
    let mut packer = Packer::new();
    packer.sync(&atlas).unwrap();
    atlas.insert(key(9, 1), shapes::donut());
    let u = packer.sync(&atlas).unwrap();
    assert_eq!((u.curve_rows.len(), u.band_rows.len()), (1, 1), "{u:?}");
    assert!(packer.packed().glyphs.contains_key(&key(9, 1)));
}

#[test]
fn evicting_only_frees_space_and_needs_no_upload() {
    let mut atlas = filled(500);
    let mut packer = Packer::new();
    packer.sync(&atlas).unwrap();
    atlas.evict(key(0, 0));
    let u = packer.sync(&atlas).unwrap();
    assert!(u.is_empty() && !u.grew);
    assert!(!packer.packed().glyphs.contains_key(&key(0, 0)));
}

#[test]
fn replacing_a_glyph_under_the_same_key_repacks_it() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::circle(8));
    let mut packer = Packer::new();
    packer.sync(&atlas).unwrap();
    let before = packer.packed().glyphs[&key(0, 1)];
    atlas.insert(key(0, 1), shapes::star());
    assert!(!packer.sync(&atlas).unwrap().is_empty());
    assert_ne!(packer.packed().glyphs[&key(0, 1)], before);
    check_glyph(packer.packed(), key(0, 1), &shapes::star(), "replaced star");
}

/// Regression: before slots were reused, every replacement made the textures
/// taller. Now they settle within a little fragmentation and stop growing.
#[test]
fn texture_height_stays_flat_under_churn() {
    let mut atlas = filled(1000);
    let mut packer = Packer::new();
    packer.sync(&atlas).unwrap();
    let start = (packer.packed().curve_height(), packer.packed().band_height());
    let mut keys: Vec<GlyphKey> = (0..1000).map(|g| key(g % 5, g)).collect();
    let mut churn = |rounds: std::ops::Range<u32>, atlas: &mut SluggerAtlas, packer: &mut Packer| {
        for round in rounds {
            // replace 10% of the glyphs with new ones of other sizes
            for i in 0..100 {
                let slot = ((round * 101 + i * 7) % 1000) as usize;
                atlas.evict(keys[slot]);
                keys[slot] = key(100 + round, slot as u32);
                atlas.insert(keys[slot], shapes::wobbly(3 + (slot + round as usize) % 30, round * 1000 + i));
            }
            packer.sync(atlas).unwrap();
        }
        (packer.packed().curve_height(), packer.packed().band_height())
    };
    let settled = churn(1..30, &mut atlas, &mut packer);
    assert!(settled.0 * 4 <= start.0 * 5 + 4 && settled.1 * 4 <= start.1 * 5 + 4, "{start:?} -> {settled:?}");
    assert_eq!(churn(30..120, &mut atlas, &mut packer), settled, "kept growing");
    assert_matches_fresh_pack(&atlas, &packer);
}

#[test]
fn many_small_syncs_match_one_fresh_pack() {
    let mut atlas = SluggerAtlas::new();
    let mut packer = Packer::new();
    for g in 0..300u32 {
        atlas.insert(key(0, g), shapes::wobbly(3 + g as usize % 25, g));
        if g % 4 == 3 {
            atlas.evict(key(0, g - 2));
        }
        packer.sync(&atlas).unwrap();
    }
    assert_matches_fresh_pack(&atlas, &packer);
}

/// A glyph whose curve and band data each need more than one texture row.
#[test]
fn glyph_larger_than_a_row_packs_renders_and_frees_its_rows() {
    let big = shapes::outline(shapes::circle_curves([0.5, 0.5], 0.4, 5000, false));
    let mut atlas = filled(20);
    atlas.insert(key(7, 7), big.clone());
    let mut packer = Packer::new();
    let u = packer.sync(&atlas).unwrap();
    assert!(u.curve_rows.len() >= 2 && u.band_rows.len() >= 2, "{u:?}");
    check_glyph_grid(packer.packed(), key(7, 7), &big, "big circle", 8);

    let height = packer.packed().curve_height();
    atlas.evict(key(7, 7));
    for g in 100..400 {
        atlas.insert(key(8, g), shapes::circle(8));
    }
    packer.sync(&atlas).unwrap();
    assert_eq!(packer.packed().curve_height(), height, "freed rows were not reused");
    assert_matches_fresh_pack(&atlas, &packer);
}
