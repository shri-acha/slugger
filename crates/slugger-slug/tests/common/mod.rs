//! Fixtures shared by the slugger-slug integration tests.
#![allow(dead_code)]

pub mod check;
pub mod fonts;
pub mod shapes;
pub mod slug_cpu;
pub mod winding;

use slugger_core::{FontId, GlyphKey};

pub fn key(font: u32, glyph: u32) -> GlyphKey {
    GlyphKey { font: FontId(font), glyph }
}
