//! `TrackedAtlas` + `Packer::sync_tracked`: the opt-in path that can prove a
//! source is unchanged and skip the scan. Everything here must give exactly
//! what a fresh `pack` gives, whatever mix of calls led to it.

mod common;

use std::panic::{AssertUnwindSafe, RefUnwindSafe, UnwindSafe, catch_unwind};

use common::check::{Uploader, coverage_samples, decode_glyph};
use common::{key, shapes};
use slugger_core::GlyphCache;
use slugger_slug::{PackError, PackUpdate, Packer, SluggerAtlas, TrackedAtlas, pack};

fn filled(n: u32) -> TrackedAtlas {
    let mut atlas = TrackedAtlas::new();
    for g in 0..n {
        atlas.insert(key(g % 5, g), shapes::wobbly(3 + g as usize % 30, g));
    }
    atlas
}

/// Same keys and serials for the same `n`, different outlines per `seed`.
fn twin(n: u32, seed: u32) -> TrackedAtlas {
    let mut atlas = TrackedAtlas::new();
    for g in 0..n {
        atlas.insert(key(0, g), shapes::wobbly(5 + g as usize % 7, g * 31 + seed));
    }
    atlas
}

fn too_large() -> slugger_core::GlyphOutline {
    let curves = (0..5000).map(|i| shapes::line([i as f32 / 5000.0, 0.0], [i as f32 / 5000.0, 1.0])).collect();
    shapes::outline(curves)
}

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

fn tracked_checked(packer: &mut Packer, atlas: &TrackedAtlas, up: &mut Uploader, label: &str) -> PackUpdate {
    let u = packer.sync_tracked(atlas).unwrap();
    up.apply(&u, packer.packed());
    up.assert_matches(packer.packed(), label);
    assert_matches_fresh_pack(atlas, packer);
    u
}

fn raw_checked(packer: &mut Packer, atlas: &SluggerAtlas, up: &mut Uploader, label: &str) -> PackUpdate {
    let u = packer.sync(atlas).unwrap();
    up.apply(&u, packer.packed());
    up.assert_matches(packer.packed(), label);
    assert_matches_fresh_pack(atlas, packer);
    u
}

/// Asserts that a sync reported nothing and changed nothing.
fn assert_hit(packer: &mut Packer, atlas: &TrackedAtlas) {
    let before = (packer.packed().curve_texels.clone(), packer.packed().band_texels.clone());
    assert_eq!(packer.sync_tracked(atlas).unwrap(), PackUpdate::default());
    assert_eq!((packer.packed().curve_texels.clone(), packer.packed().band_texels.clone()), before);
    assert_matches_fresh_pack(atlas, packer);
}

#[test]
fn unchanged_sync_is_empty() {
    let atlas = filled(300);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    assert!(tracked_checked(&mut packer, &atlas, &mut up, "first").grew);
    assert_hit(&mut packer, &atlas);
    assert_hit(&mut packer, &atlas);
}

#[test]
fn tracked_insert_replace_and_evict() {
    let mut atlas = filled(300);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &atlas, &mut up, "first");
    atlas.insert(key(9, 9), shapes::star());
    assert!(!tracked_checked(&mut packer, &atlas, &mut up, "insert").is_empty());
    atlas.insert(key(9, 9), shapes::donut());
    assert!(!tracked_checked(&mut packer, &atlas, &mut up, "replace").is_empty());
    atlas.insert(key(9, 9), shapes::donut());
    assert!(!tracked_checked(&mut packer, &atlas, &mut up, "identical replace").is_empty());
    assert!(atlas.evict(key(9, 9)));
    let u = tracked_checked(&mut packer, &atlas, &mut up, "evict alone");
    assert!(u.is_empty() && !u.grew);
    assert!(!atlas.evict(key(9, 9)));
    assert_hit(&mut packer, &atlas);
    // slot and curve reuse
    let h = atlas.get(key(0, 0)).unwrap();
    atlas.evict(key(0, 0));
    assert_eq!(atlas.insert(key(0, 1000), shapes::wobbly(3, 77)), h);
    tracked_checked(&mut packer, &atlas, &mut up, "slot reuse");
    assert!(atlas.get_or_load(key(0, 1000), &shapes::SynthSource::default()).is_some());
    assert_hit(&mut packer, &atlas);
}

/// Raw edits through `atlas_mut`, same lengths and same serials.
#[test]
fn edits_through_atlas_mut_are_seen() {
    let mut atlas = filled(200);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &atlas, &mut up, "first");
    let h = atlas.get(key(3, 3)).unwrap() as usize;
    let s = atlas.glyphs[h].curve_start as usize;
    atlas.atlas_mut().curves[s + 1].points[1][0] += 0.125;
    assert!(!tracked_checked(&mut packer, &atlas, &mut up, "curve").is_empty());
    atlas.atlas_mut().glyphs[h].bounds[3] += 0.25;
    assert!(!tracked_checked(&mut packer, &atlas, &mut up, "bounds").is_empty());
    atlas.atlas_mut().glyphs[h].serial += 99;
    tracked_checked(&mut packer, &atlas, &mut up, "serial");
    // lending without writing is not a change, but cannot be proven
    // unchanged: documented to repack (and report) every glyph
    let _ = atlas.atlas_mut();
    let u = tracked_checked(&mut packer, &atlas, &mut up, "no write");
    assert!(!u.is_empty() && !u.grew, "{u:?}");
    assert_hit(&mut packer, &atlas);
}

#[test]
fn a_panic_while_lent_still_invalidates() {
    let mut atlas = filled(100);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &atlas, &mut up, "first");
    let h = atlas.get(key(1, 1)).unwrap() as usize;
    let s = atlas.glyphs[h].curve_start as usize;
    let r = catch_unwind(AssertUnwindSafe(|| {
        let raw = atlas.atlas_mut();
        raw.curves[s].points[1] = [0.9, 0.1];
        panic!("caller panics mid-edit");
    }));
    assert!(r.is_err());
    assert!(!tracked_checked(&mut packer, &atlas, &mut up, "after unwind").is_empty());
}

#[test]
fn moves_keep_the_proof() {
    let atlas = filled(200);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &atlas, &mut up, "first");
    let boxed = Box::new(atlas);
    assert_hit(&mut packer, &boxed);
    let mut v = vec![TrackedAtlas::new(), *boxed];
    v.swap(0, 1);
    assert_hit(&mut packer, &v[0]);
    let moved = v.remove(0);
    assert_hit(&mut packer, &moved);
}

/// Equal keys and serials, different geometry, at the same address.
#[test]
fn swap_and_replace_at_the_same_address() {
    let mut a = twin(80, 1);
    let mut b = twin(80, 2);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &a, &mut up, "a");
    std::mem::swap(&mut a, &mut b);
    tracked_checked(&mut packer, &a, &mut up, "swap");
    a = twin(80, 1);
    tracked_checked(&mut packer, &a, &mut up, "replace");
    *a.atlas_mut() = b.into_inner();
    tracked_checked(&mut packer, &a, &mut up, "contents replaced through atlas_mut");
    let mut c = twin(80, 1);
    std::mem::swap(a.atlas_mut(), c.atlas_mut());
    tracked_checked(&mut packer, &a, &mut up, "contents swapped through atlas_mut");
    let inner = std::mem::take(a.atlas_mut());
    tracked_checked(&mut packer, &a, &mut up, "taken");
    a = TrackedAtlas::from(inner);
    tracked_checked(&mut packer, &a, &mut up, "rewrapped");
    assert_hit(&mut packer, &a);
}

#[test]
fn a_to_b_to_a_with_equal_keys_and_serials() {
    let (a, b) = (twin(120, 3), twin(120, 4));
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &a, &mut up, "A");
    tracked_checked(&mut packer, &b, &mut up, "B");
    tracked_checked(&mut packer, &a, &mut up, "A again");
    assert_hit(&mut packer, &a);
}

#[test]
fn two_packers_remember_their_own_sync() {
    let mut atlas = filled(200);
    let (mut p1, mut p2) = (Packer::new(), Packer::new());
    let (mut u1, mut u2) = (Uploader::default(), Uploader::default());
    tracked_checked(&mut p1, &atlas, &mut u1, "p1");
    atlas.insert(key(8, 8), shapes::ring());
    tracked_checked(&mut p2, &atlas, &mut u2, "p2");
    assert_hit(&mut p2, &atlas);
    assert!(!tracked_checked(&mut p1, &atlas, &mut u1, "p1 catches up").is_empty());
    assert_hit(&mut p1, &atlas);
}

/// Raw syncs in between: the packer forgets its proof whenever it syncs
/// anything without one, and the next tracked sync repacks everything.
/// Raw-to-raw switches use sources with other keys, as `sync` documents;
/// tracked sources share keys and serials with each other.
#[test]
fn mixed_raw_and_tracked_calls() {
    let mut a = filled(150);
    let b = twin(150, 9);
    let raw_b = {
        let mut r = SluggerAtlas::new();
        for g in 0..150 {
            r.insert(key(40 + g % 3, g), shapes::wobbly(5 + g as usize % 7, g));
        }
        r
    };
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &a, &mut up, "tracked A");
    raw_checked(&mut packer, &raw_b, &mut up, "raw B");
    tracked_checked(&mut packer, &a, &mut up, "tracked A after raw B");
    raw_checked(&mut packer, &a, &mut up, "raw A");
    let u = tracked_checked(&mut packer, &a, &mut up, "tracked A after raw A");
    assert!(!u.is_empty(), "crossing raw -> tracked repacks: {u:?}");
    assert_hit(&mut packer, &a);
    a.insert(key(6, 6), shapes::star());
    raw_checked(&mut packer, a.atlas(), &mut up, "raw A changed");
    tracked_checked(&mut packer, &a, &mut up, "tracked A changed");
    assert_hit(&mut packer, &a);
    // tracked syncs of other sources between raw ones
    let plain = {
        let mut r = SluggerAtlas::new();
        for g in 0..150 {
            r.insert(key(50, g), shapes::wobbly(6, g + 7));
        }
        r
    };
    raw_checked(&mut packer, &plain, &mut up, "raw plain");
    tracked_checked(&mut packer, &b, &mut up, "tracked B");
    raw_checked(&mut packer, &plain, &mut up, "raw plain again");
}

#[test]
fn error_retry_and_repair() {
    let mut atlas = filled(50);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &atlas, &mut up, "first");
    for g in 0..400 {
        atlas.insert(key(8, g), shapes::wobbly(24, g));
    }
    atlas.insert(key(9, 0), too_large());
    assert_eq!(packer.sync_tracked(&atlas), Err(PackError::TooLarge));
    assert!(packer.packed().glyphs.contains_key(&key(8, 0)), "no partial progress to test");
    assert_eq!(packer.sync_tracked(&atlas), Err(PackError::TooLarge), "retry of unchanged invalid input");
    assert_eq!(packer.sync(&atlas), Err(PackError::TooLarge), "raw retry");
    atlas.evict(key(9, 0));
    let u = tracked_checked(&mut packer, &atlas, &mut up, "repaired");
    assert!(u.grew, "{u:?}");
    assert_hit(&mut packer, &atlas);
}

#[test]
fn error_then_return_to_previous_source() {
    let a = twin(100, 5);
    let mut b = twin(100, 6);
    for g in 0..300 {
        b.insert(key(2, g), shapes::wobbly(20, g));
    }
    b.insert(key(1, 0), too_large());
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &a, &mut up, "A");
    assert_eq!(packer.sync_tracked(&b), Err(PackError::TooLarge));
    tracked_checked(&mut packer, &a, &mut up, "back to A");
    assert_hit(&mut packer, &a);
}

#[test]
fn empty_transitions() {
    let mut atlas = TrackedAtlas::default();
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    assert_eq!(tracked_checked(&mut packer, &atlas, &mut up, "empty"), PackUpdate::default());
    assert_hit(&mut packer, &atlas);
    atlas.insert(key(0, 1), shapes::donut());
    assert!(tracked_checked(&mut packer, &atlas, &mut up, "one").grew);
    atlas.evict(key(0, 1));
    assert!(tracked_checked(&mut packer, &atlas, &mut up, "empty again").is_empty());
    assert_hit(&mut packer, &atlas);
    tracked_checked(&mut packer, &TrackedAtlas::new(), &mut up, "another empty source");
}

#[test]
fn auto_traits_are_unchanged() {
    fn all<T: Send + Sync + Unpin + UnwindSafe + RefUnwindSafe>() {}
    all::<SluggerAtlas>();
    all::<Packer>();
    all::<PackUpdate>();
    all::<TrackedAtlas>();
    // fields can still be moved out of a plain atlas
    let SluggerAtlas { glyphs, curves, .. } = SluggerAtlas::default();
    assert!(glyphs.is_empty() && curves.is_empty());
    let atlas = SluggerAtlas::new();
    let moved_out = atlas.curves;
    assert!(moved_out.is_empty());
}

/// The serial the next insert into `t` will get, read from the live entries
/// (no glyph evicted or re-serialed yet, so it is the count of inserts + 1).
fn next_serial_after(inserts: u64) -> u64 {
    inserts + 1
}

/// Regression (80fab93): a public serial set through `atlas_mut` to the value
/// the next insert gets, a sync, then that key replaced: equal serials, new
/// geometry, and the trusted path kept the old glyph.
#[test]
fn serial_collision_from_a_loan_is_repacked() {
    let mut t = TrackedAtlas::new();
    for g in 0..10 {
        t.insert(key(0, g), shapes::wobbly(8, g));
    }
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &t, &mut up, "first");
    let h = t.get(key(0, 3)).unwrap() as usize;
    t.atlas_mut().glyphs[h].serial = next_serial_after(10);
    tracked_checked(&mut packer, &t, &mut up, "after serial loan");
    t.insert(key(0, 3), shapes::star());
    assert_eq!(t.entry(t.get(key(0, 3)).unwrap()).serial, 11, "probe no longer collides");
    let u = tracked_checked(&mut packer, &t, &mut up, "replaced under the colliding serial");
    assert!(!u.curve_rows.is_empty() && !u.band_rows.is_empty(), "{u:?}");
    assert_hit(&mut packer, &t);
}

/// The collision n inserts later, with trusted syncs in between.
#[test]
fn delayed_serial_collision_is_repacked() {
    let mut t = TrackedAtlas::new();
    for g in 0..10 {
        t.insert(key(0, g), shapes::wobbly(8, g));
    }
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &t, &mut up, "first");
    let h = t.get(key(0, 3)).unwrap() as usize;
    t.atlas_mut().glyphs[h].serial = next_serial_after(10) + 3; // 14
    tracked_checked(&mut packer, &t, &mut up, "loan");
    for g in 20..23 {
        t.insert(key(1, g), shapes::circle(8)); // 11, 12, 13
        tracked_checked(&mut packer, &t, &mut up, "intervening insert");
        assert_hit(&mut packer, &t);
    }
    t.insert(key(0, 3), shapes::ring()); // 14
    assert_eq!(t.entry(t.get(key(0, 3)).unwrap()).serial, 14);
    assert!(!tracked_checked(&mut packer, &t, &mut up, "delayed collision").is_empty());
    assert_hit(&mut packer, &t);
    // identical geometry under the same key is still a reported replacement
    t.insert(key(0, 3), shapes::ring());
    assert!(!tracked_checked(&mut packer, &t, &mut up, "identical replacement").is_empty());
}

/// Future serials imported through `From`.
#[test]
fn serial_collision_imported_through_from_is_repacked() {
    let mut raw = SluggerAtlas::new();
    for g in 0..10 {
        raw.insert(key(0, g), shapes::wobbly(8, g));
    }
    let h = raw.get(key(0, 3)).unwrap() as usize;
    raw.glyphs[h].serial = 11;
    let h4 = raw.get(key(0, 4)).unwrap() as usize;
    raw.glyphs[h4].serial = 13;
    let mut t = TrackedAtlas::from(raw);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &t, &mut up, "imported");
    t.insert(key(0, 3), shapes::star()); // 11
    assert!(!tracked_checked(&mut packer, &t, &mut up, "first collision").is_empty());
    t.insert(key(2, 0), shapes::circle(8)); // 12
    tracked_checked(&mut packer, &t, &mut up, "between");
    t.insert(key(0, 4), shapes::donut()); // 13
    assert!(!tracked_checked(&mut packer, &t, &mut up, "second collision").is_empty());
    assert_hit(&mut packer, &t);
}

/// Two readers whose last syncs straddle the loan and the collision.
#[test]
fn readers_at_different_revisions_see_the_collision() {
    let mut t = TrackedAtlas::new();
    for g in 0..10 {
        t.insert(key(0, g), shapes::wobbly(8, g));
    }
    let (mut p1, mut p2) = (Packer::new(), Packer::new());
    let (mut u1, mut u2) = (Uploader::default(), Uploader::default());
    tracked_checked(&mut p1, &t, &mut u1, "p1 before loan");
    let h = t.get(key(0, 3)).unwrap() as usize;
    t.atlas_mut().glyphs[h].serial = 12;
    tracked_checked(&mut p2, &t, &mut u2, "p2 after loan");
    t.insert(key(5, 5), shapes::circle(8)); // 11
    tracked_checked(&mut p2, &t, &mut u2, "p2 trusted step");
    t.insert(key(0, 3), shapes::star()); // 12
    tracked_checked(&mut p2, &t, &mut u2, "p2 after collision");
    tracked_checked(&mut p1, &t, &mut u1, "p1 after collision");
    assert_hit(&mut p1, &t);
    assert_hit(&mut p2, &t);
}

/// Conservative invalidation must not grow textures: a glyph needing several
/// rows, lent out and resynced again and again.
#[test]
fn repeated_invalidation_with_a_multi_row_glyph_stays_flat() {
    let mut t = filled(50);
    t.insert(key(7, 7), shapes::outline(shapes::circle_curves([0.5, 0.5], 0.4, 5000, false)));
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &t, &mut up, "first");
    let start = (packer.packed().curve_height(), packer.packed().band_height());
    for i in 0..6 {
        let _ = t.atlas_mut();
        let u = tracked_checked(&mut packer, &t, &mut up, &format!("loan {i}"));
        assert!(!u.grew, "loan {i}: {u:?}");
        // and crossing raw/tracked
        tracked_checked(&mut packer, &twin(30, i as u32), &mut up, "other source");
        tracked_checked(&mut packer, &t, &mut up, "back");
    }
    assert_eq!((packer.packed().curve_height(), packer.packed().band_height()), start);
}

/// Repeated failures on the tracked path, then repair.
#[test]
fn repeated_partial_errors_then_repair() {
    let mut t = filled(40);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &t, &mut up, "first");
    let start = (packer.packed().curve_height(), packer.packed().band_height());
    for g in 0..30 {
        t.insert(key(8, g), shapes::wobbly(10, g));
    }
    t.insert(key(9, 0), too_large());
    for _ in 0..5 {
        assert_eq!(packer.sync_tracked(&t), Err(PackError::TooLarge));
    }
    t.evict(key(9, 0));
    let u = tracked_checked(&mut packer, &t, &mut up, "repaired");
    assert!(!u.is_empty());
    let end = (packer.packed().curve_height(), packer.packed().band_height());
    assert!(end.0 <= start.0 + 1 && end.1 <= start.1 + 1, "{start:?} -> {end:?}");
    assert_hit(&mut packer, &t);
}

/// The twins really differ: `wobbly` only uses its seed modulo 5, so check.
fn assert_twins_differ(a: &TrackedAtlas, b: &TrackedAtlas) {
    for k in a.atlas().glyphs.iter().map(|e| e.key) {
        let (ha, hb) = (a.get(k).unwrap(), b.get(k).unwrap());
        let (ea, eb) = (a.entry(ha), b.entry(hb));
        assert_eq!(ea.serial, eb.serial, "{k:?} serials should collide");
        let (ra, rb) = (ea.curve_start as usize, eb.curve_start as usize);
        assert_ne!(
            &a.curves[ra..ra + ea.curve_count as usize],
            &b.curves[rb..rb + eb.curve_count as usize],
            "{k:?}: fixture geometry is identical"
        );
    }
}

/// Regression (453b83a): a raw sync right after tracked work trusted serials
/// that came from another source.
#[test]
fn raw_sync_after_tracked_success_with_colliding_serials() {
    let (a, b) = (twin(10, 5), twin(10, 901));
    assert_twins_differ(&a, &b);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &b, &mut up, "tracked B");
    let u = raw_checked(&mut packer, a.atlas(), &mut up, "raw A after tracked B");
    assert!(!u.is_empty());
    // ordinary raw from here on: nothing to do
    assert_eq!(raw_checked(&mut packer, a.atlas(), &mut up, "raw A again"), PackUpdate::default());
    tracked_checked(&mut packer, &a, &mut up, "back to tracked");
    assert_hit(&mut packer, &a);
}

#[test]
fn raw_sync_after_tracked_failure_with_colliding_serials() {
    let a = twin(10, 5);
    let mut b = twin(10, 901);
    assert_twins_differ(&a, &b);
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    raw_checked(&mut packer, a.atlas(), &mut up, "raw A");
    b.insert(key(9, 0), too_large());
    assert_eq!(packer.sync_tracked(&b), Err(PackError::TooLarge));
    assert!(packer.packed().glyphs.len() == 10, "partial progress expected");
    raw_checked(&mut packer, a.atlas(), &mut up, "raw A after failed tracked B");
    assert_eq!(raw_checked(&mut packer, a.atlas(), &mut up, "raw A again"), PackUpdate::default());
}

/// The first raw attempt after tracked work fails; the crossing stays
/// pending until a raw sync succeeds.
#[test]
fn failed_first_raw_attempt_keeps_the_crossing_pending() {
    let a = twin(10, 5);
    let b = twin(10, 901);
    let mut a_bad = twin(10, 5).into_inner();
    a_bad.insert(key(9, 0), too_large());
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &b, &mut up, "tracked B");
    assert_eq!(packer.sync(&a_bad), Err(PackError::TooLarge));
    assert_eq!(packer.sync(&a_bad), Err(PackError::TooLarge), "retry");
    raw_checked(&mut packer, a.atlas(), &mut up, "raw A after failed raw attempts");
    assert_eq!(raw_checked(&mut packer, a.atlas(), &mut up, "raw A again"), PackUpdate::default());
    // fail straight after tracked work again, then succeed on the bad atlas repaired
    tracked_checked(&mut packer, &b, &mut up, "tracked B again");
    assert_eq!(packer.sync(&a_bad), Err(PackError::TooLarge));
    a_bad.evict(key(9, 0));
    raw_checked(&mut packer, &a_bad, &mut up, "repaired raw atlas");
}

/// Crossing back and forth with a glyph that needs several rows: correct each
/// time, and the textures stop growing.
#[test]
fn repeated_raw_tracked_crossings_with_a_multi_row_glyph() {
    let big = || shapes::outline(shapes::circle_curves([0.5, 0.5], 0.4, 5000, false));
    let mut t = twin(20, 5);
    t.insert(key(7, 7), big());
    let mut r = twin(20, 901).into_inner();
    let mut other = shapes::outline(shapes::circle_curves([0.5, 0.5], 0.3, 5000, false));
    other.bounds[2] += 0.01;
    r.insert(key(7, 7), other); // same key and serial as in t
    let mut packer = Packer::new();
    let mut up = Uploader::default();
    tracked_checked(&mut packer, &t, &mut up, "tracked");
    raw_checked(&mut packer, &r, &mut up, "raw");
    let settled = (packer.packed().curve_height(), packer.packed().band_height());
    for i in 0..5 {
        tracked_checked(&mut packer, &t, &mut up, &format!("tracked {i}"));
        assert_hit(&mut packer, &t);
        raw_checked(&mut packer, &r, &mut up, &format!("raw {i}"));
        assert_eq!(packer.sync(&r).unwrap(), PackUpdate::default());
    }
    assert_eq!((packer.packed().curve_height(), packer.packed().band_height()), settled, "kept growing");
}
