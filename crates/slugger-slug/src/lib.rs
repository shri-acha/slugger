//! A [`slugger_core::GlyphCache`] that keeps outlines in a Slug-style atlas.
//!
//! [`SluggerAtlas`] holds the outlines and [`Packer`] turns them into texture
//! data, repacking only glyphs whose key or serial changed.
//!
//! [`Packer::sync`] does not see in-place edits of the public fields that keep
//! a glyph's serial, nor a switch to another atlas with the same keys and
//! serials; re-insert such glyphs or start a new packer (see
//! [`Packer`](Packer#what-sync-can-see)). It also looks at every glyph even
//! when nothing changed. [`TrackedAtlas`] is an opt-in wrapper that records
//! changes: [`Packer::sync_tracked`] returns at once for an unchanged atlas
//! and repacks conservatively after untracked access. Crossing between the
//! two on one packer, in either direction, repacks everything once.

mod alloc;
mod atlas;
mod gpu;

pub use atlas::{Band, GlyphEntry, Slugger, SluggerAtlas, TrackedAtlas};
pub use gpu::{PackError, PackUpdate, PackedAtlas, PackedGlyph, Packer, TEXTURE_WIDTH, pack};
