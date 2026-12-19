//! A [`slugger_core::GlyphCache`] that keeps outlines in a Slug-style atlas.

mod atlas;
mod gpu;

pub use atlas::{Band, GlyphEntry, Slugger, SluggerAtlas};
pub use gpu::{PackError, PackedAtlas, PackedGlyph, TEXTURE_WIDTH, pack};
