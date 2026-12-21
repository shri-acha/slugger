// this provides the slugger atlas i.e. the data for rendering the fonts +
// additional meta data that needs for obtaining the final matrix that needs
// to be passed to the shaders.
//
// INPUT:
// 1. glyph -> curves and glyph id
// 2. curves -> bands for curves, i.e. h/v bands (later will optimize for best performance)
// 3. band for curves -> fractional intersection for each ray from pixel
//
// OUTPUT:
// the shader expects a packed structure which can be represented as list of bytes

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use slugger_core::{Curve, GlyphCache, GlyphKey, GlyphOutline};

use crate::alloc::FreeList;

/// Main runtime representation of the what will be sent to the GPU 
pub struct Slugger {
    pub slugger_atlas: SluggerAtlas,
}

/// A glyph entry stores the glyph data loaded from an `OutlineSource`
pub struct GlyphEntry {
    /// bounding box
    /// [x_min, y_min, x_max, y_max] in normalized em units
    pub bounds: [f32; 4],

    /// index that identifies the start of the band 
    pub band_start: u32,
    /// total number of bands
    pub band_count: u16,
    /// unique identifier to glyph (font + glyph)
    pub key: GlyphKey,
    /// width to advance to another glyph 
    pub advance_width: f32,

    /// index of the glyph's first `Curve` in `SluggerAtlas::curves`
    pub curve_start: u32,
    /// number of curves in the glyph's outline
    pub curve_count: u32,

    /// unique per insert, so a reused slot never looks like the glyph it replaced
    pub serial: u64,
}


pub struct Band {
    /// starting terminal of the band
    pub max: f32,
    /// ending terminal of the band
    pub min: f32,

    /// index to identify the start of the `Curve` for the `Band` in `SluggerAtlas`
    pub curve_start: u32,
    /// count to identify the number of `curves` associated with the `Band` 
    pub curve_count: u16,
}

#[derive(Default)]
pub struct SluggerAtlas {
    /// all glyphs
    pub glyphs: Vec<GlyphEntry>,
    /// band array
    pub bands: Vec<Band>,
    ///curves
    pub curves: Vec<Curve>,
    /// live glyphs: key -> index into `glyphs`
    pub(crate) index: HashMap<GlyphKey, u32>,
    /// `glyphs` slots freed by eviction
    free_entries: Vec<u32>,
    /// `curves` ranges freed by eviction
    free_curves: FreeList,
    /// last serial handed out by `insert`
    pub(crate) next_serial: u64,
}

impl SluggerAtlas {
    pub fn new() -> Self {
        Self::default()
    }

    /// The entry behind a handle returned by `get` or `insert`.
    pub fn entry(&self, handle: u32) -> &GlyphEntry {
        &self.glyphs[handle as usize]
    }

    /// Number of cached glyphs.
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Curve slots that are free for reuse (inside `curves`, not at its end).
    pub fn free_curve_slots(&self) -> usize {
        self.free_curves.free_total()
    }

    /// Reserves `n` curve slots, reusing freed ones where they fit.
    fn alloc_curves(&mut self, n: usize) -> usize {
        // An empty range at 0 is inside `curves` at any length. Taking it
        // from the free list or the end would tie it to a position that a
        // later eviction can shrink `curves` below.
        if n == 0 {
            return 0;
        }
        if let Some(start) = self.free_curves.take(n) {
            return start;
        }
        let start = self.curves.len();
        self.curves.resize(start + n, Curve { points: [[0.0; 2]; 3] });
        start
    }

    fn free_curves(&mut self, start: usize, n: usize) {
        self.free_curves.give(start, n);
        // shrink instead of keeping free space at the end
        if let Some((s, _)) = self.free_curves.pop_tail(self.curves.len()) {
            self.curves.truncate(s);
        }
    }
}

/// Handles are indexes into `glyphs`. Evicting frees the glyph's slot and its
/// curves, and later inserts reuse them, so a handle is only valid while its
/// key stays cached. Bands are left to the packer.
impl GlyphCache for SluggerAtlas {
    type Handle = u32;

    fn get(&self, key: GlyphKey) -> Option<u32> {
        self.index.get(&key).copied()
    }

    fn insert(&mut self, key: GlyphKey, outline: GlyphOutline) -> u32 {
        self.evict(key);

        let curve_count = outline.curves.len();
        let curve_start = self.alloc_curves(curve_count);
        self.curves[curve_start..curve_start + curve_count].copy_from_slice(&outline.curves);

        // never wrap: a reused serial could look like the glyph it replaced
        self.next_serial = self.next_serial.checked_add(1).expect("SluggerAtlas serials exhausted");
        let entry = GlyphEntry {
            bounds: outline.bounds,
            band_start: 0,
            band_count: 0,
            key,
            advance_width: outline.advance,
            curve_start: curve_start as u32,
            curve_count: curve_count as u32,
            serial: self.next_serial,
        };
        let handle = match self.free_entries.pop() {
            Some(h) => {
                self.glyphs[h as usize] = entry;
                h
            }
            None => {
                self.glyphs.push(entry);
                self.glyphs.len() as u32 - 1
            }
        };
        self.index.insert(key, handle);
        handle
    }

    fn evict(&mut self, key: GlyphKey) -> bool {
        let Some(handle) = self.index.remove(&key) else {
            return false;
        };
        let e = &self.glyphs[handle as usize];
        let (start, n) = (e.curve_start as usize, e.curve_count as usize);
        self.free_curves(start, n);
        self.free_entries.push(handle);
        true
    }
}

/// Next source id. Ids are never reused, so a packer's memory of one source
/// can never match another, wherever either lives. Touched once per new
/// `TrackedAtlas` or revision rollover, never per change. Targets without
/// 64-bit atomics count with `usize` and panic rather than reuse an id.
#[cfg(target_has_atomic = "64")]
static NEXT_SOURCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
#[cfg(not(target_has_atomic = "64"))]
static NEXT_SOURCE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

// the cast is needed where the counter is a `usize`
#[allow(clippy::unnecessary_cast)]
fn new_source() -> u64 {
    NEXT_SOURCE
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
        .map(|v| v as u64)
        .expect("TrackedAtlas source ids exhausted")
}

/// A [`SluggerAtlas`] that records every change, so [`Packer::sync_tracked`]
/// can tell an unchanged atlas in constant time instead of scanning it.
///
/// Reads go through `Deref` (or [`atlas`](Self::atlas)). Changes go through
/// [`GlyphCache`], or through [`atlas_mut`](Self::atlas_mut), which counts as
/// a change before it lends the atlas out, whatever is then done with it.
///
/// Each `TrackedAtlas` has an id that moves with it and is never reused, and
/// a revision that advances on insert, replacement, successful eviction and
/// every `atlas_mut`. A packer remembers the id and revision of its last
/// successful sync; when both still match, nothing can have changed.
///
/// Changes through `atlas_mut` (and atlases brought in with `From`) may do
/// anything the public fields allow, including editing serials, as long as
/// the atlas stays well formed: every index entry points at a slot in
/// `glyphs` whose `curve_start..curve_start + curve_count` lies inside
/// `curves`, and live glyphs' curve ranges do not overlap each other or the
/// atlas's free space. A malformed atlas makes syncs panic, as it does for a
/// plain `SluggerAtlas`.
///
/// [`Packer::sync_tracked`]: crate::Packer::sync_tracked
pub struct TrackedAtlas {
    pub(crate) atlas: SluggerAtlas,
    pub(crate) source: u64,
    pub(crate) revision: u64,
    /// revision of the last `atlas_mut`: edits made then were not seen one by one
    pub(crate) raw_at: u64,
}

impl Default for TrackedAtlas {
    fn default() -> Self {
        Self::from(SluggerAtlas::default())
    }
}

impl From<SluggerAtlas> for TrackedAtlas {
    fn from(atlas: SluggerAtlas) -> Self {
        Self { atlas, source: new_source(), revision: 0, raw_at: 0 }
    }
}

impl std::ops::Deref for TrackedAtlas {
    type Target = SluggerAtlas;

    fn deref(&self) -> &SluggerAtlas {
        &self.atlas
    }
}

impl TrackedAtlas {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn atlas(&self) -> &SluggerAtlas {
        &self.atlas
    }

    /// Lends the atlas out for arbitrary changes. The next
    /// [`Packer::sync_tracked`](crate::Packer::sync_tracked) of every packer
    /// then repacks the whole atlas, even if nothing was written.
    pub fn atlas_mut(&mut self) -> &mut SluggerAtlas {
        // before lending, so a panic or early return while lent is covered
        self.advance();
        self.raw_at = self.revision;
        &mut self.atlas
    }

    pub fn into_inner(self) -> SluggerAtlas {
        self.atlas
    }

    fn advance(&mut self) {
        if self.revision == u64::MAX {
            // a fresh id, so no packer's (id, revision) can match again
            self.source = new_source();
            self.revision = 0;
            self.raw_at = 0;
        }
        self.revision += 1;
    }
}

impl GlyphCache for TrackedAtlas {
    type Handle = u32;

    fn get(&self, key: GlyphKey) -> Option<u32> {
        self.atlas.get(key)
    }

    fn insert(&mut self, key: GlyphKey, outline: GlyphOutline) -> u32 {
        self.advance();
        self.atlas.insert(key, outline)
    }

    fn evict(&mut self, key: GlyphKey) -> bool {
        let gone = self.atlas.evict(key);
        if gone {
            self.advance();
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slugger_core::FontId;

    fn outline() -> GlyphOutline {
        let c = Curve { points: [[0.0, 0.0], [0.5, 1.0], [1.0, 0.0]] };
        GlyphOutline { curves: vec![c, c], bounds: [0.0, 0.0, 1.0, 1.0], advance: 1.0 }
    }

    /// Every live range must stay inside `curves`, whatever shrinks it.
    fn assert_in_curves(a: &SluggerAtlas) {
        for &h in a.index.values() {
            let e = a.entry(h);
            assert!(e.curve_start as usize + e.curve_count as usize <= a.curves.len());
        }
    }

    #[test]
    fn empty_outlines_take_no_curves_and_stay_valid() {
        let k = |g| GlyphKey { font: FontId(0), glyph: g };
        let empty = || GlyphOutline { curves: Vec::new(), bounds: [0.0; 4], advance: 0.5 };
        let mut a = SluggerAtlas::new();
        a.insert(k(1), outline());
        a.insert(k(2), outline());
        a.insert(k(3), outline());
        a.evict(k(2)); // hole at 2..4
        let h = a.insert(k(4), empty());
        assert_eq!((a.entry(h).curve_start, a.entry(h).curve_count), (0, 0));
        assert_eq!(a.free_curve_slots(), 2, "the hole is untouched");
        let h = a.insert(k(5), empty());
        assert_eq!(a.entry(h).curve_start, 0, "at the end too");
        a.evict(k(3));
        a.evict(k(1));
        assert!(a.curves.is_empty());
        assert_in_curves(&a);
        assert!(a.evict(k(4)) && a.evict(k(5)));
        assert_eq!((a.curves.len(), a.free_curve_slots()), (0, 0));
    }

    #[test]
    fn revision_advances_only_on_changes() {
        let k = GlyphKey { font: FontId(0), glyph: 1 };
        let mut t = TrackedAtlas::new();
        let r0 = (t.source, t.revision);
        assert!(!t.evict(k));
        assert_eq!((t.source, t.revision), r0, "missing eviction");
        let _ = t.get(k);
        let _ = t.atlas().len();
        assert_eq!((t.source, t.revision), r0, "reads");
        t.insert(k, outline());
        assert_eq!(t.revision, r0.1 + 1);
        t.insert(k, outline());
        assert_eq!(t.revision, r0.1 + 2, "replacement");
        assert!(t.evict(k));
        assert_eq!(t.revision, r0.1 + 3);
        let _ = t.atlas_mut();
        assert_eq!((t.revision, t.raw_at), (r0.1 + 4, r0.1 + 4));
        assert_eq!(t.source, r0.0);
    }

    #[test]
    fn revision_rollover_takes_a_new_source() {
        let mut t = TrackedAtlas::new();
        let other = TrackedAtlas::new();
        let s = t.source;
        t.revision = u64::MAX - 1;
        t.raw_at = u64::MAX - 1;
        t.insert(GlyphKey { font: FontId(0), glyph: 1 }, outline());
        assert_eq!((t.source, t.revision), (s, u64::MAX));
        t.evict(GlyphKey { font: FontId(0), glyph: 1 });
        assert_ne!(t.source, s);
        assert!(t.source > other.source, "ids are never reused");
        assert_eq!((t.revision, t.raw_at), (1, 0));
    }

    #[test]
    fn sources_are_unique_and_move_with_the_atlas() {
        let a = TrackedAtlas::new();
        let b = TrackedAtlas::default();
        let c = TrackedAtlas::from(SluggerAtlas::new());
        assert!(a.source != b.source && b.source != c.source && a.source != c.source);
        let s = a.source;
        let moved = Box::new(a);
        assert_eq!(moved.source, s);
    }
}
