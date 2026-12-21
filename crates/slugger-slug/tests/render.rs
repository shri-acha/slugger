//! End-to-end check of the Slug algorithm on our data: pack glyphs, run a CPU
//! port of the fragment shader over a grid of pixels, and compare its coverage
//! with the winding number computed straight from the curves.

mod common;

use common::check::{check_glyph, check_glyph_counts};
use common::{key, shapes};
use slugger_core::{GlyphCache, GlyphOutline};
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

/// ASCII samples tried in every font. A font that maps fewer than all of
/// them (a script font) is topped up by [`font_samples`].
const ASCII_SAMPLES: &str = "AaBgQ@&%8#";

/// Up to `ASCII_SAMPLES.len()` distinct glyphs with outlines: every ASCII
/// sample the font maps, then other mapped characters, alphabetic non-ASCII
/// ones (the font's own script) first, each group in codepoint order. Those
/// extra glyphs must span at least a quarter em each way, which skips marks
/// and punctuation too small for a meaningful pixel check.
fn font_samples(src: &slugger_ttf::TtfSource) -> Vec<(char, u32, GlyphOutline)> {
    let want = ASCII_SAMPLES.chars().count();
    let mut mapped = std::collections::BTreeSet::new();
    for sub in src.face.tables().cmap.into_iter().flat_map(|c| c.subtables).filter(|s| s.is_unicode()) {
        sub.codepoints(|cp| {
            if let Some(ch) = char::from_u32(cp) {
                mapped.insert(ch);
            }
        });
    }
    let script = mapped.iter().filter(|c| !c.is_ascii() && c.is_alphabetic());
    let rest = mapped.iter().filter(|c| c.is_ascii() || !c.is_alphabetic());
    let samples = ASCII_SAMPLES.chars().map(|c| (c, true));
    let candidates = samples.chain(script.chain(rest).map(|&c| (c, false)));

    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (ch, sample) in candidates {
        let Some(id) = src.face.glyph_index(ch).map(|g| g.0 as u32) else { continue };
        let Some(outline) = slugger_core::OutlineSource::outline(src, id) else { continue };
        let [x0, y0, x1, y1] = outline.bounds;
        let substantial = x1 - x0 >= 0.25 && y1 - y0 >= 0.25;
        if outline.curves.is_empty() || !(sample || substantial) || !seen.insert(id) {
            continue;
        }
        out.push((ch, id, outline));
        if out.len() == want {
            break;
        }
    }
    out
}

/// Runs over every font from `common::fonts::test_fonts()` and passes with a
/// note when there is none. Each font must give ten distinct drawn glyphs and
/// a meaningful number of checked pixels, inside and outside.
#[test]
fn real_font_glyphs_render_correctly() {
    for path in common::fonts::test_fonts() {
        let data = std::fs::read(&path).unwrap();
        let src = slugger_ttf::TtfSource::new(slugger_ttf::ttf_parser::Face::parse(&data, 0).unwrap());
        let name = path.display();
        let glyphs = font_samples(&src);
        let chars: String = glyphs.iter().map(|g| g.0).collect();
        assert_eq!(glyphs.len(), ASCII_SAMPLES.chars().count(), "{name}: too few drawable glyphs ({chars})");
        let mut atlas = SluggerAtlas::new();
        for (_, id, outline) in &glyphs {
            atlas.insert(key(0, *id), outline.clone());
        }
        let p = pack(&atlas).unwrap();
        let (mut checked, mut inside) = (0, 0);
        for (ch, id, outline) in &glyphs {
            let (c, i) = check_glyph_counts(&p, key(0, *id), outline, &format!("{name} {ch:?} (glyph {id})"), 32);
            assert!(c >= 200 && i >= 1, "{name} {ch:?}: only {c} pixels checked, {i} inside");
            checked += c;
            inside += i;
        }
        eprintln!("{name}: {chars} -> {checked} pixels checked, {inside} inside");
        assert!(checked >= 5000 && inside >= 200, "{name}: {checked} checked, {inside} inside");
    }
}
