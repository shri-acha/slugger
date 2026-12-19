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

use ttf_parser::{Face, GlyphId};

use crate::builder::Bob;


/// Main runtime representation of the what will be sent to the GPU 
pub struct Slugger {
    slugger_atlas: SluggerAtlas,
}

/// A quadratic Bézier curve: [p1, p2 (control), p3], in em units
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    pub points: [[f32; 2]; 3],
}

/// A glyph entry stores the glyph data loaded from the ttf_parser
pub struct GlyphEntry {
    /// bounding box
    /// [x_min, y_min, x_max, y_max] in normalized em units
    pub bounds: [f32; 4],

    /// index that identifies the start of the band 
    pub band_start: u32,
    /// total number of bands
    pub band_count: u16,
    /// unique identifier to glyph 
    pub glyph_id: u16,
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

pub struct SluggerAtlas {
    /// all glyphs
    pub glyphs: Vec<GlyphEntry>,
    /// band array
    pub bands: Vec<Band>,
    ///curves
    pub curves: Vec<Curve>,
}

impl SluggerAtlas {
    pub fn new() -> Self {
        Self { glyphs: Vec::new(), bands: Vec::new(), curves: Vec::new() }
    }

    /// Reads a glyph's outline from `face` and appends its curves and a
    /// `GlyphEntry` to the atlas. Returns the index of the new entry, or `None`
    /// if the glyph has no outline (e.g. a space). Bands are left empty.
    pub fn add_glyph(&mut self, face: &Face, glyph_id: GlyphId) -> Option<usize> {
        let upem = face.units_per_em();
        let mut bob = Bob::new(upem);
        let rect = face.outline_glyph(glyph_id, &mut bob)?;
        let scale = 1.0 / upem as f32;

        let curve_start = self.curves.len() as u32;
        let curve_count = bob.curves.len() as u32;
        self.curves.extend(bob.curves);

        self.glyphs.push(GlyphEntry {
            bounds: [
                rect.x_min as f32 * scale,
                rect.y_min as f32 * scale,
                rect.x_max as f32 * scale,
                rect.y_max as f32 * scale,
            ],
            band_start: 0,
            band_count: 0,
            glyph_id: glyph_id.0,
            advance_width: face.glyph_hor_advance(glyph_id).unwrap_or(0) as f32 * scale,
            curve_start,
            curve_count,
        });
        Some(self.glyphs.len() - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run with `SLUGGER_TEST_FONT=/path/to/font.ttf cargo test -- --ignored`
    #[test]
    #[ignore]
    fn adds_glyph_from_font_file() {
        let path = std::env::var("SLUGGER_TEST_FONT").expect("set SLUGGER_TEST_FONT");
        let data = std::fs::read(path).unwrap();
        let face = Face::parse(&data, 0).unwrap();
        let mut atlas = SluggerAtlas::new();

        let o = face.glyph_index('O').unwrap();
        let space = face.glyph_index(' ').unwrap();
        let idx = atlas.add_glyph(&face, o).unwrap();
        assert!(atlas.add_glyph(&face, space).is_none());

        let g = &atlas.glyphs[idx];
        assert!(g.curve_count > 0);
        assert_eq!(atlas.curves.len(), g.curve_count as usize);
        // every curve point lies inside the glyph's bounds (with a little slack)
        let [x0, y0, x1, y1] = g.bounds;
        for c in &atlas.curves {
            for [x, y] in c.points {
                assert!(x >= x0 - 0.01 && x <= x1 + 0.01 && y >= y0 - 0.01 && y <= y1 + 0.01);
            }
        }
    }
}
