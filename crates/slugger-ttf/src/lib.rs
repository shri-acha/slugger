//! [`OutlineSource`] for TrueType and OpenType fonts, backed by ttf-parser.

mod builder;

use slugger_core::{GlyphOutline, OutlineSource};
use ttf_parser::{Face, GlyphId};

use crate::builder::Bob;

pub use ttf_parser;

/// Wraps a parsed font face so Slugger can read its glyph outlines.
pub struct TtfSource<'a> {
    pub face: Face<'a>,
}

impl<'a> TtfSource<'a> {
    pub fn new(face: Face<'a>) -> Self {
        Self { face }
    }
}

impl OutlineSource for TtfSource<'_> {
    fn outline(&self, glyph: u32) -> Option<GlyphOutline> {
        let id = GlyphId(u16::try_from(glyph).ok()?);
        let upem = self.face.units_per_em();
        let mut bob = Bob::new(upem);
        let rect = self.face.outline_glyph(id, &mut bob)?;
        let scale = 1.0 / upem as f32;

        Some(GlyphOutline {
            curves: bob.curves,
            bounds: [
                rect.x_min as f32 * scale,
                rect.y_min as f32 * scale,
                rect.x_max as f32 * scale,
                rect.y_max as f32 * scale,
            ],
            advance: self.face.glyph_hor_advance(id).unwrap_or(0) as f32 * scale,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run with `SLUGGER_TEST_FONT=/path/to/font.ttf cargo test -- --ignored`
    #[test]
    #[ignore]
    fn reads_outline_from_font_file() {
        let path = std::env::var("SLUGGER_TEST_FONT").expect("set SLUGGER_TEST_FONT");
        let data = std::fs::read(path).unwrap();
        let src = TtfSource::new(Face::parse(&data, 0).unwrap());

        let o = src.face.glyph_index('O').unwrap().0 as u32;
        let space = src.face.glyph_index(' ').unwrap().0 as u32;
        assert!(src.outline(space).is_none());

        let g = src.outline(o).unwrap();
        assert!(!g.curves.is_empty());
        // every curve point lies inside the glyph's bounds (with a little slack)
        let [x0, y0, x1, y1] = g.bounds;
        for c in &g.curves {
            for [x, y] in c.points {
                assert!(x >= x0 - 0.01 && x <= x1 + 0.01 && y >= y0 - 0.01 && y <= y1 + 0.01);
            }
        }
    }
}
