//! End-to-end check of the Slug algorithm on our data: pack glyphs, run a CPU
//! port of the fragment shader over a grid of pixels, and compare its coverage
//! with the winding number computed straight from the curves.

mod common;

use common::{key, shapes, slug_cpu, winding};
use slugger_core::{GlyphCache, GlyphOutline};
use slugger_slug::{PackedAtlas, SluggerAtlas, pack};

const PPEM: f32 = 64.0;

/// Checks pixels at least 2 px from any edge: full coverage inside, none outside.
/// Returns how many pixels were checked.
fn check_glyph(p: &PackedAtlas, k: slugger_core::GlyphKey, outline: &GlyphOutline, label: &str) -> usize {
    let g = p.glyphs[&k];
    let [x0, y0, x1, y1] = outline.bounds;
    let pad = 0.1;
    let steps = 32;
    let mut checked = 0;
    for j in 0..steps {
        for i in 0..steps {
            // odd offsets keep samples off vertices and band edges
            let x = x0 - pad + (x1 - x0 + 2.0 * pad) * (i as f32 + 0.37) / steps as f32;
            let y = y0 - pad + (y1 - y0 + 2.0 * pad) * (j as f32 + 0.61) / steps as f32;
            if winding::distance(&outline.curves, [x, y]) < 2.0 / PPEM {
                continue;
            }
            let inside = winding::winding(&outline.curves, [x, y]) != 0;
            let c = slug_cpu::coverage(p, &g, [x, y], PPEM);
            let want = if inside { 1.0 } else { 0.0 };
            assert!((c - want).abs() < 0.02, "{label}: coverage {c} at ({x}, {y}), inside = {inside}");
            checked += 1;
        }
    }
    checked
}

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
