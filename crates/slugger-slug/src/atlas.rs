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
    next_serial: u64,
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

        self.next_serial += 1;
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
