//! Core interfaces for Slugger. No font format and no renderer lives here:
//! a font crate implements [`OutlineSource`], a cache crate implements
//! [`GlyphCache`], and the two meet through [`GlyphOutline`].

/// A quadratic Bézier curve: `[p1, p2 (control), p3]`, in em units.
/// Straight lines are encoded as `[p1, p2, p2]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    pub points: [[f32; 2]; 3],
}

/// Identifies one loaded font. Callers pick the ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FontId(pub u32);

/// Identifies one glyph of one font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    pub font: FontId,
    pub glyph: u32,
}

/// A glyph's outline in em units, ready to go into a cache.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphOutline {
    pub curves: Vec<Curve>,
    /// `[x_min, y_min, x_max, y_max]`
    pub bounds: [f32; 4],
    pub advance: f32,
}

/// Anything that can produce glyph outlines (a TTF parser, a vector icon set, ...).
pub trait OutlineSource {
    /// Returns `None` when the glyph has no outline (e.g. a space) or doesn't exist.
    fn outline(&self, glyph: u32) -> Option<GlyphOutline>;
}

/// Stores outlines and hands back handles a renderer can use.
pub trait GlyphCache {
    /// What a renderer needs to find the glyph's data (e.g. an index into an atlas).
    type Handle: Copy;

    fn get(&self, key: GlyphKey) -> Option<Self::Handle>;
    /// Adds an outline, or replaces the one already stored under `key`.
    fn insert(&mut self, key: GlyphKey, outline: GlyphOutline) -> Self::Handle;
    /// Removes the glyph. Returns `false` if it wasn't cached.
    fn evict(&mut self, key: GlyphKey) -> bool;

    /// Returns the cached handle, or loads the outline from `source` and caches it.
    fn get_or_load<S: OutlineSource + ?Sized>(
        &mut self,
        key: GlyphKey,
        source: &S,
    ) -> Option<Self::Handle> {
        if let Some(h) = self.get(key) {
            return Some(h);
        }
        let outline = source.outline(key.glyph)?;
        Some(self.insert(key, outline))
    }
}
