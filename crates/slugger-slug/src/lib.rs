//! A [`slugger_core::GlyphCache`] that keeps outlines in a Slug-style atlas.
//!
//! [`SluggerAtlas`] holds the outlines and [`Packer`] turns them into texture
//! data. [`TrackedAtlas`] is an opt-in wrapper that records changes, so
//! [`Packer::sync_tracked`] can skip an unchanged atlas in constant time;
//! [`Packer::sync`] works on any atlas but has to look at every glyph.

mod alloc;
mod atlas;
mod gpu;

pub use atlas::{Band, GlyphEntry, Slugger, SluggerAtlas, TrackedAtlas};
pub use gpu::{PackError, PackUpdate, PackedAtlas, PackedGlyph, Packer, TEXTURE_WIDTH, pack};
