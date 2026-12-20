//! GlyphCache behaviour of SluggerAtlas: insert, get, get_or_load, evict.

mod common;

use common::{key, shapes};
use slugger_core::GlyphCache;
use slugger_slug::SluggerAtlas;

#[test]
fn insert_then_get_returns_same_handle() {
    let mut atlas = SluggerAtlas::new();
    let h = atlas.insert(key(0, 1), shapes::circle(8));
    assert_eq!(atlas.get(key(0, 1)), Some(h));
    assert_eq!(atlas.get(key(0, 2)), None);
}

#[test]
fn entry_records_curve_range_bounds_and_advance() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::square(0.0, 0.0, 1.0, 1.0));
    let outline = shapes::circle(8);
    let h = atlas.insert(key(0, 2), outline.clone());
    let e = atlas.entry(h);
    assert_eq!((e.curve_start, e.curve_count), (4, 8));
    assert_eq!(e.bounds, outline.bounds);
    assert_eq!(e.advance_width, outline.advance);
    assert_eq!(&atlas.curves[4..12], &outline.curves[..]);
}

#[test]
fn get_or_load_loads_once() {
    let mut atlas = SluggerAtlas::new();
    let src = shapes::SynthSource { curves_per_glyph: 6, ..Default::default() };
    let a = atlas.get_or_load(key(0, 7), &src).unwrap();
    let b = atlas.get_or_load(key(0, 7), &src).unwrap();
    assert_eq!(a, b);
    assert_eq!(src.loads.get(), 1);
    assert_eq!(atlas.glyphs.len(), 1);
}

#[test]
fn missing_outline_is_not_cached() {
    let mut atlas = SluggerAtlas::new();
    let src = shapes::SynthSource::default();
    assert_eq!(atlas.get_or_load(key(0, u32::MAX), &src), None);
    assert!(atlas.glyphs.is_empty() && atlas.curves.is_empty());
}

#[test]
fn evict_removes_key_and_reports_whether_it_was_cached() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::circle(8));
    assert!(atlas.evict(key(0, 1)));
    assert!(!atlas.evict(key(0, 1)));
    assert_eq!(atlas.get(key(0, 1)), None);
}

#[test]
fn reload_after_evict_reuses_the_slot_with_a_new_serial() {
    let mut atlas = SluggerAtlas::new();
    let src = shapes::SynthSource { curves_per_glyph: 6, ..Default::default() };
    let first = atlas.get_or_load(key(0, 1), &src).unwrap();
    let serial = atlas.entry(first).serial;
    atlas.evict(key(0, 1));
    let second = atlas.get_or_load(key(0, 1), &src).unwrap();
    assert_eq!(first, second);
    assert_ne!(atlas.entry(second).serial, serial);
    assert_eq!(src.loads.get(), 2);
}

#[test]
fn insert_over_existing_key_points_to_new_outline() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::circle(8));
    let h = atlas.insert(key(0, 1), shapes::square(0.0, 0.0, 1.0, 1.0));
    assert_eq!(atlas.get(key(0, 1)), Some(h));
    assert_eq!(atlas.entry(h).curve_count, 4);
}
