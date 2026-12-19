//! The default `GlyphCache::get_or_load`, checked with a minimal cache so it
//! doesn't depend on any implementation crate.

use std::cell::Cell;
use std::collections::HashMap;

use slugger_core::{FontId, GlyphCache, GlyphKey, GlyphOutline, OutlineSource};

#[derive(Default)]
struct MapCache(HashMap<GlyphKey, usize>, usize);

impl GlyphCache for MapCache {
    type Handle = usize;
    fn get(&self, key: GlyphKey) -> Option<usize> {
        self.0.get(&key).copied()
    }
    fn insert(&mut self, key: GlyphKey, _: GlyphOutline) -> usize {
        self.1 += 1;
        self.0.insert(key, self.1);
        self.1
    }
    fn evict(&mut self, key: GlyphKey) -> bool {
        self.0.remove(&key).is_some()
    }
}

/// Serves an empty outline for even glyph ids and nothing for odd ones.
#[derive(Default)]
struct EvenSource(Cell<u32>);

impl OutlineSource for EvenSource {
    fn outline(&self, glyph: u32) -> Option<GlyphOutline> {
        self.0.set(self.0.get() + 1);
        glyph.is_multiple_of(2).then(|| GlyphOutline { curves: vec![], bounds: [0.0; 4], advance: 0.0 })
    }
}

fn key(glyph: u32) -> GlyphKey {
    GlyphKey { font: FontId(0), glyph }
}

#[test]
fn hit_does_not_call_the_source() {
    let mut cache = MapCache::default();
    let src = EvenSource::default();
    let first = cache.get_or_load(key(2), &src);
    let second = cache.get_or_load(key(2), &src);
    assert_eq!(first, second);
    assert_eq!(src.0.get(), 1);
}

#[test]
fn miss_with_no_outline_inserts_nothing() {
    let mut cache = MapCache::default();
    let src = EvenSource::default();
    assert_eq!(cache.get_or_load(key(3), &src), None);
    assert!(cache.0.is_empty());
    // a missing outline is not remembered, so it is asked for again
    cache.get_or_load(key(3), &src);
    assert_eq!(src.0.get(), 2);
}

#[test]
fn works_through_a_trait_object_source() {
    let mut cache = MapCache::default();
    let src: Box<dyn OutlineSource> = Box::new(EvenSource::default());
    assert!(cache.get_or_load(key(4), src.as_ref()).is_some());
}
