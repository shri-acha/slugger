//! End-to-end check of the Slug algorithm on our data: pack glyphs, run a CPU
//! port of the fragment shader over a grid of pixels, and compare its coverage
//! with the winding number computed straight from the curves.

mod common;

use common::{check::check_glyph, key, shapes};
use slugger_core::GlyphCache;
use slugger_slug::{SluggerAtlas, pack};

#[test]
fn synthetic_shapes_render_correctly() {
    for (name, outline) in shapes::all() {
        let mut atlas = SluggerAtlas::new();
        atlas.insert(key(0, 1), outline.clone());
        assert!(check_glyph(&pack(&atlas).unwrap(), key(0, 1), &outline, name) > 300, "{name}: too few pixels checked");
    }
}

#[test]
fn glyphs_deep_in_a_large_atlas_render_correctly() {
    // data for later glyphs sits several rows in, after row-end padding
    let mut atlas = SluggerAtlas::new();
    let outlines: Vec<_> = (0..2500).map(|g| shapes::wobbly(3 + (g as usize % 30), g)).collect();
    for (g, o) in outlines.iter().enumerate() {
        atlas.insert(key(0, g as u32), o.clone());
    }
    let p = pack(&atlas).unwrap();
    for g in [0usize, 1234, 2499] {
        check_glyph(&p, key(0, g as u32), &outlines[g], &format!("glyph {g}"));
    }
}

#[test]
fn evicted_neighbours_do_not_disturb_rendering() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::star());
    atlas.insert(key(0, 2), shapes::donut());
    atlas.insert(key(0, 3), shapes::ring());
    atlas.evict(key(0, 1));
    atlas.evict(key(0, 3));
    check_glyph(&pack(&atlas).unwrap(), key(0, 2), &shapes::donut(), "donut");
}

#[test]
fn real_font_glyphs_render_correctly() {
    for path in common::fonts::test_fonts() {
        let data = std::fs::read(&path).unwrap();
        let src = slugger_ttf::TtfSource::new(slugger_ttf::ttf_parser::Face::parse(&data, 0).unwrap());
        let mut atlas = SluggerAtlas::new();
        let mut glyphs = Vec::new();
        for ch in "AaBgQ@&%8#".chars() {
            let id = src.face.glyph_index(ch).unwrap().0 as u32;
            let outline = slugger_core::OutlineSource::outline(&src, id).unwrap();
            atlas.insert(key(0, id), outline.clone());
            glyphs.push((ch, id, outline));
        }
        let p = pack(&atlas).unwrap();
        for (ch, id, outline) in &glyphs {
            check_glyph(&p, key(0, *id), outline, &format!("{} '{ch}'", path.display()));
        }
    }
}
