//! Key types: a glyph is identified by font and glyph id together.

use std::collections::HashSet;

use slugger_core::{FontId, GlyphKey};

#[test]
fn same_glyph_in_different_fonts_is_a_different_key() {
    let a = GlyphKey { font: FontId(0), glyph: 7 };
    let b = GlyphKey { font: FontId(1), glyph: 7 };
    assert_ne!(a, b);
    let set: HashSet<_> = [a, b, a].into_iter().collect();
    assert_eq!(set.len(), 2);
}
