//! A [`slugger_core::GlyphCache`] that keeps outlines in a Slug-style atlas.

mod alloc;
mod atlas;
mod gpu;

pub use atlas::{Band, GlyphEntry, Slugger, SluggerAtlas};
pub use gpu::{PackError, PackUpdate, PackedAtlas, PackedGlyph, Packer, TEXTURE_WIDTH, pack};
