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

#[cfg(test)]
mod tests {
    use super::*;
    use slugger_core::{FontId, OutlineSource};

    fn line(a: [f32; 2], b: [f32; 2]) -> Curve {
        Curve { points: [a, b, b] }
    }

    struct Triangle;
    impl OutlineSource for Triangle {
        fn outline(&self, glyph: u32) -> Option<GlyphOutline> {
            (glyph == 1).then(|| GlyphOutline {
                curves: vec![
                    line([0.0, 0.0], [1.0, 0.0]),
                    line([1.0, 0.0], [0.5, 1.0]),
                    line([0.5, 1.0], [0.0, 0.0]),
                ],
                bounds: [0.0, 0.0, 1.0, 1.0],
                advance: 1.0,
            })
        }
    }

    const A: GlyphKey = GlyphKey { font: FontId(0), glyph: 1 };
    const B: GlyphKey = GlyphKey { font: FontId(1), glyph: 1 };

    #[test]
    fn same_glyph_id_in_two_fonts_gets_two_entries() {
        let mut atlas = SluggerAtlas::new();
        let a = atlas.get_or_load(A, &Triangle).unwrap();
        let b = atlas.get_or_load(B, &Triangle).unwrap();
        assert_ne!(a, b);
        assert_eq!(atlas.curves.len(), 6);
        assert_eq!(atlas.entry(b).curve_start, 3);
        assert_eq!(atlas.entry(b).key, B);
    }

    #[test]
    fn get_or_load_reuses_cached_glyph() {
        let mut atlas = SluggerAtlas::new();
        let first = atlas.get_or_load(A, &Triangle).unwrap();
        let second = atlas.get_or_load(A, &Triangle).unwrap();
        assert_eq!(first, second);
        assert_eq!(atlas.glyphs.len(), 1);
    }

    #[test]
    fn evict_unlinks_key() {
        let mut atlas = SluggerAtlas::new();
        atlas.get_or_load(A, &Triangle);
        assert!(atlas.evict(A));
        assert!(!atlas.evict(A));
        assert_eq!(atlas.get(A), None);
    }

    #[test]
    fn missing_outline_is_not_cached() {
        let mut atlas = SluggerAtlas::new();
        let key = GlyphKey { font: FontId(0), glyph: 2 };
        assert_eq!(atlas.get_or_load(key, &Triangle), None);
        assert!(atlas.glyphs.is_empty());
    }
}
