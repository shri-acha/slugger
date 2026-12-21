//! `Packer::sync` repacks only what changed and reuses the texture space of
//! evicted glyphs, and the result draws the same as a fresh `pack`.

mod common;

use common::check::{Uploader, check_glyph, check_glyph_grid, coverage_samples, decode_glyph};
use common::{key, shapes};
use slugger_core::{Curve, GlyphCache, GlyphKey, GlyphOutline};
use slugger_slug::{PackError, PackUpdate, Packer, SluggerAtlas, pack};

fn filled(n: u32) -> SluggerAtlas {
    let mut atlas = SluggerAtlas::new();
    for g in 0..n {
        atlas.insert(key(g % 5, g), shapes::wobbly(3 + g as usize % 30, g));
    }
    atlas
}

/// Every live glyph draws the same from `packer` as from a fresh `pack`, and
/// references the same curve and band data with the same metadata, wherever
/// the two packings placed it.
fn assert_matches_fresh_pack(atlas: &SluggerAtlas, packer: &Packer) {
    let fresh = pack(atlas).unwrap();
    let inc = packer.packed();
    assert_eq!(inc.glyphs.len(), fresh.glyphs.len());
    for k in fresh.glyphs.keys() {
        assert!(inc.glyphs.contains_key(k), "{k:?} missing");
        assert_eq!(decode_glyph(inc, *k), decode_glyph(&fresh, *k), "{k:?} data");
        let bounds = atlas.entry(atlas.get(*k).unwrap()).bounds;
        assert_eq!(coverage_samples(inc, *k, bounds), coverage_samples(&fresh, *k, bounds), "{k:?}");
    }
}

/// Syncs, feeds the update to `up`, and checks both the uploaded copy and the
/// packed data against a fresh pack.
fn sync_checked(packer: &mut Packer, atlas: &SluggerAtlas, up: &mut Uploader, label: &str) -> PackUpdate {
    let u = packer.sync(atlas).unwrap();
    up.apply(&u, packer.packed());
    up.assert_matches(packer.packed(), label);
    assert_matches_fresh_pack(atlas, packer);
    u
}

/// More curves in one band than the band texture's 16-bit counts allow.
fn too_large() -> GlyphOutline {
    let curves = (0..5000).map(|i| shapes::line([i as f32 / 5000.0, 0.0], [i as f32 / 5000.0, 1.0])).collect();
    shapes::outline(curves)
}

/// Same keys inserted in the same order, so keys and serials match, but every
/// outline differs.
fn twin(n: u32, seed: u32) -> SluggerAtlas {
    let mut atlas = SluggerAtlas::new();
    for g in 0..n {
        atlas.insert(key(0, g), shapes::wobbly(5 + g as usize % 7, g * 31 + seed));
    }
    atlas
}

fn curves_of(atlas: &SluggerAtlas, k: GlyphKey) -> std::ops::Range<usize> {
    let e = atlas.entry(atlas.get(k).unwrap());
    e.curve_start as usize..(e.curve_start + e.curve_count) as usize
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

/// Regression: sync trusted serials, so editing a public curve in place (same
/// length, same serial) left the old curve in the textures.
#[test]
fn direct_curve_edit_is_repacked() {
    let mut atlas = filled(200);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &atlas, &mut up, "first");
    let r = curves_of(&atlas, key(3, 3));
    atlas.curves[r.start + 1].points[1][0] += 0.125;
    let u = sync_checked(&mut packer, &atlas, &mut up, "curve edit");
    assert!(!u.curve_rows.is_empty());
}

/// 1-ulp edits, below `f16` precision. Band split and sort read the `f32`
/// curves, so the packer compares exact bits; either way the result must match.
#[test]
fn tiny_direct_curve_edit_is_repacked() {
    let mut atlas = filled(50);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &atlas, &mut up, "first");
    for g in 0..50 {
        let r = curves_of(&atlas, key(g % 5, g));
        let p = &mut atlas.curves[r.start].points[0][1];
        *p = f32::from_bits(p.to_bits() + 1);
    }
    sync_checked(&mut packer, &atlas, &mut up, "1-ulp edits");
}

#[test]
fn direct_bounds_edit_is_repacked() {
    let mut atlas = filled(200);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &atlas, &mut up, "first");
    let h = atlas.get(key(1, 6)).unwrap();
    atlas.glyphs[h as usize].bounds[2] += 0.25;
    let u = sync_checked(&mut packer, &atlas, &mut up, "bounds edit");
    assert!(!u.band_rows.is_empty());
}

/// A serial edit changes no packing input: the result must stay correct
/// whether or not the glyph is repacked.
#[test]
fn direct_serial_edit_stays_correct() {
    let mut atlas = filled(100);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &atlas, &mut up, "first");
    let h = atlas.get(key(2, 7)).unwrap();
    atlas.glyphs[h as usize].serial += 1_000_000;
    sync_checked(&mut packer, &atlas, &mut up, "serial edit");
    // and a serial swap between two live glyphs
    let (a, b) = (atlas.get(key(0, 0)).unwrap() as usize, atlas.get(key(1, 1)).unwrap() as usize);
    let (sa, sb) = (atlas.glyphs[a].serial, atlas.glyphs[b].serial);
    atlas.glyphs[a].serial = sb;
    atlas.glyphs[b].serial = sa;
    sync_checked(&mut packer, &atlas, &mut up, "serial swap");
}

/// Re-inserting an identical outline under the same key still reports it, as
/// before: an insert is a replacement.
#[test]
fn same_key_identical_replacement_is_reported() {
    let mut atlas = filled(100);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &atlas, &mut up, "first");
    atlas.insert(key(4, 9), shapes::wobbly(3 + 9, 9));
    let u = sync_checked(&mut packer, &atlas, &mut up, "same outline");
    assert!(!u.is_empty());
}

#[test]
fn evicting_a_missing_key_changes_nothing() {
    let mut atlas = filled(100);
    let mut packer = Packer::new();
    packer.sync(&atlas).unwrap();
    assert!(!atlas.evict(key(42, 42)));
    assert_eq!(packer.sync(&atlas).unwrap(), PackUpdate::default());
}

#[test]
fn reused_slot_and_curves_are_repacked() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::circle(8));
    atlas.insert(key(0, 2), shapes::circle(8));
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &atlas, &mut up, "first");
    let old = atlas.get(key(0, 1)).unwrap();
    atlas.evict(key(0, 1));
    // same slot, same curve range, same length, other geometry and key
    let h = atlas.insert(key(0, 3), shapes::wobbly(8, 5));
    assert_eq!(h, old);
    sync_checked(&mut packer, &atlas, &mut up, "slot reuse, new key");
    atlas.evict(key(0, 3));
    let h = atlas.insert(key(0, 1), shapes::wobbly(8, 6));
    assert_eq!(h, old);
    sync_checked(&mut packer, &atlas, &mut up, "slot reuse, old key");
}

#[test]
fn empty_transitions() {
    let mut atlas = SluggerAtlas::new();
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    assert_eq!(sync_checked(&mut packer, &atlas, &mut up, "empty"), PackUpdate::default());
    atlas.insert(key(0, 1), shapes::donut());
    assert!(sync_checked(&mut packer, &atlas, &mut up, "one").grew);
    atlas.evict(key(0, 1));
    let u = sync_checked(&mut packer, &atlas, &mut up, "empty again");
    assert!(u.is_empty() && !u.grew);
    assert!(packer.packed().glyphs.is_empty());
    assert_eq!(packer.sync(&atlas).unwrap(), PackUpdate::default());
    atlas.insert(key(0, 1), shapes::ring());
    let u = sync_checked(&mut packer, &atlas, &mut up, "refill");
    assert!(!u.is_empty() && !u.grew, "freed rows are reused: {u:?}");
    // an empty atlas in place of a full one
    let full = filled(300);
    sync_checked(&mut packer, &full, &mut up, "full");
    sync_checked(&mut packer, &SluggerAtlas::new(), &mut up, "other empty atlas");
}

/// Regression: serials count per atlas, so two atlases built the same way have
/// the same keys and serials. Switching sources kept the first one's glyphs.
#[test]
fn switching_between_atlases_with_equal_keys_and_serials() {
    let (a, b) = (twin(150, 1), twin(150, 2));
    for k in 0..150 {
        let (ha, hb) = (a.get(key(0, k)).unwrap(), b.get(key(0, k)).unwrap());
        assert_eq!(a.entry(ha).serial, b.entry(hb).serial);
    }
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &a, &mut up, "A");
    sync_checked(&mut packer, &b, &mut up, "A->B");
    sync_checked(&mut packer, &a, &mut up, "A->B->A");
}

/// The same address holding other contents: a swap, then a replacement.
#[test]
fn swap_and_replace_at_the_same_address() {
    let mut a = twin(80, 3);
    let mut b = twin(80, 4);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &a, &mut up, "a");
    std::mem::swap(&mut a, &mut b);
    sync_checked(&mut packer, &a, &mut up, "after swap");
    a = twin(80, 3);
    sync_checked(&mut packer, &a, &mut up, "after replace");
    drop(b);
}

#[test]
fn two_packers_track_one_atlas_independently() {
    let mut atlas = filled(300);
    let (mut p1, mut p2) = (Packer::new(), Packer::new());
    let (mut u1, mut u2) = (Uploader::default(), Uploader::default());
    sync_checked(&mut p1, &atlas, &mut u1, "p1 first");
    atlas.insert(key(7, 1), shapes::star());
    sync_checked(&mut p1, &atlas, &mut u1, "p1 second");
    sync_checked(&mut p2, &atlas, &mut u2, "p2 first");
    let r = curves_of(&atlas, key(7, 1));
    atlas.curves[r.start].points[1][1] -= 0.05;
    atlas.evict(key(0, 0));
    sync_checked(&mut p2, &atlas, &mut u2, "p2 second");
    sync_checked(&mut p1, &atlas, &mut u1, "p1 third");
    assert_eq!(p1.sync(&atlas).unwrap(), PackUpdate::default());
    assert_eq!(p2.sync(&atlas).unwrap(), PackUpdate::default());
}

/// Regression: an error after some glyphs were packed lost their rows, and the
/// growth, so an uploader that applies only reported rows fell behind.
#[test]
fn error_after_partial_progress_then_retry_then_repair() {
    let mut atlas = filled(50);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &atlas, &mut up, "first");
    let before = (packer.packed().curve_height(), packer.packed().band_height());
    // packed in serial order: these go in before the bad glyph fails
    for g in 0..400 {
        atlas.insert(key(8, g), shapes::wobbly(24, g));
    }
    atlas.insert(key(9, 0), too_large());
    atlas.insert(key(9, 1), shapes::donut());
    assert_eq!(packer.sync(&atlas), Err(PackError::TooLarge));
    assert!(packer.packed().glyphs.contains_key(&key(8, 0)), "no partial progress to test");
    // unchanged invalid input fails the same way
    assert_eq!(packer.sync(&atlas), Err(PackError::TooLarge));
    atlas.evict(key(9, 0));
    let u = sync_checked(&mut packer, &atlas, &mut up, "repaired");
    assert!(u.grew, "growth during the failed syncs must be reported: {before:?} {u:?}");
    assert_eq!(packer.sync(&atlas).unwrap(), PackUpdate::default());
}

#[test]
fn error_then_return_to_previous_source() {
    let a = twin(100, 5);
    let mut b = twin(100, 6);
    // packed before the bad glyph fails, and not part of A
    for g in 0..300 {
        b.insert(key(2, g), shapes::wobbly(20, g));
    }
    b.insert(key(1, 0), too_large());
    b.insert(key(1, 1), shapes::star());
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &a, &mut up, "A");
    assert_eq!(packer.sync(&b), Err(PackError::TooLarge));
    assert!(packer.packed().glyphs.contains_key(&key(2, 0)), "no partial progress to test");
    sync_checked(&mut packer, &a, &mut up, "back to A");
    assert_eq!(packer.sync(&a).unwrap(), PackUpdate::default());
}

/// A long mixed run, checked after every sync from the uploader's side.
#[test]
fn uploader_applying_only_reported_rows_stays_in_step() {
    let mut atlas = filled(500);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    sync_checked(&mut packer, &atlas, &mut up, "first");
    for round in 0..12u32 {
        for i in 0..40 {
            let g = (round * 41 + i * 13) % 500;
            if i % 3 == 0 {
                atlas.evict(key(g % 5, g));
            } else {
                atlas.insert(key(g % 5, g), shapes::wobbly(3 + (g + round) as usize % 40, g + round));
            }
        }
        if round % 4 == 1 {
            let r = curves_of(&atlas, *atlas.glyphs.iter().map(|e| &e.key).find(|k| atlas.get(**k).is_some()).unwrap());
            atlas.curves[r.start].points[2] = [0.3, 0.3];
        }
        if round == 6 {
            atlas.insert(key(77, 0), shapes::outline(shapes::circle_curves([0.5, 0.5], 0.4, 6000, false)));
        }
        sync_checked(&mut packer, &atlas, &mut up, &format!("round {round}"));
    }
    let _ = Curve { points: [[0.0; 2]; 3] };
}
