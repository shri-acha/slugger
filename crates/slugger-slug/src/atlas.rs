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
}

impl SluggerAtlas {
    pub fn new() -> Self {
        Self::default()
    }

    /// The entry behind a handle returned by `get` or `insert`.
    pub fn entry(&self, handle: u32) -> &GlyphEntry {
        &self.glyphs[handle as usize]
    }
}

/// Handles are indexes into `glyphs`. Evicting only unlinks the key: the old
/// entry and its curves stay in the arrays until compaction exists. Bands are
/// left empty.
impl GlyphCache for SluggerAtlas {
    type Handle = u32;

    fn get(&self, key: GlyphKey) -> Option<u32> {
        self.index.get(&key).copied()
    }

    fn insert(&mut self, key: GlyphKey, outline: GlyphOutline) -> u32 {
        let curve_start = self.curves.len() as u32;
        let curve_count = outline.curves.len() as u32;
        self.curves.extend(outline.curves);

        let handle = self.glyphs.len() as u32;
        self.glyphs.push(GlyphEntry {
            bounds: outline.bounds,
            band_start: 0,
            band_count: 0,
            key,
            advance_width: outline.advance,
            curve_start,
            curve_count,
        });
        self.index.insert(key, handle);
        handle
    }

    fn evict(&mut self, key: GlyphKey) -> bool {
        self.index.remove(&key).is_some()
    }
}
