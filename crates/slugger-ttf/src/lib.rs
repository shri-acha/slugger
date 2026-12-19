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
