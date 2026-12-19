//! The texel layout `pack` produces, checked against what the shaders assume.

mod common;

use common::{key, shapes};
use half::f16;
use slugger_core::GlyphCache;
use slugger_slug::{PackedAtlas, PackedGlyph, SluggerAtlas, TEXTURE_WIDTH, pack};

fn curve_at(p: &PackedAtlas, loc: [u16; 2]) -> [[f32; 2]; 3] {
    let i = loc[1] as usize * TEXTURE_WIDTH + loc[0] as usize;
    let f = |b: u16| f16::from_bits(b).to_f32();
    let [a, b] = [p.curve_texels[i], p.curve_texels[i + 1]];
    [[f(a[0]), f(a[1])], [f(a[2]), f(a[3])], [f(b[0]), f(b[1])]]
}

fn start(g: &PackedGlyph) -> usize {
    g.location[1] as usize * TEXTURE_WIDTH + g.location[0] as usize
}

/// Every header and curve list sits inside one row and points inside the textures.
fn assert_in_bounds(p: &PackedAtlas) {
    for g in p.glyphs.values() {
        let s = start(g);
        let bands = g.band_max[0] as usize + g.band_max[1] as usize + 2;
        assert!(s % TEXTURE_WIDTH + bands <= TEXTURE_WIDTH, "header crosses a row");
        for b in 0..bands {
            let [count, off] = p.band_texels[s + b];
            let list = s + off as usize;
            if count > 0 {
                assert!(list % TEXTURE_WIDTH + count as usize <= TEXTURE_WIDTH, "list crosses a row");
            }
            for i in 0..count as usize {
                let [x, y] = p.band_texels[list + i];
                assert!((x as usize) < TEXTURE_WIDTH - 1, "curve's second texel is off the row");
                assert!((y as usize) < p.curve_height());
            }
        }
    }
}

#[test]
fn empty_atlas_packs_to_empty_textures() {
    let p = pack(&SluggerAtlas::new()).unwrap();
    assert!(p.curve_texels.is_empty() && p.band_texels.is_empty() && p.glyphs.is_empty());
}

#[test]
fn connected_curves_share_endpoint_texels() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::square(0.0, 0.0, 1.0, 1.0));
    let p = pack(&atlas).unwrap();
    assert_eq!(p.curve_height(), 1);
    // 4 connected curves take 5 texels
    assert!(p.curve_texels[5..].iter().all(|t| *t == [0; 4]));
    assert_eq!(curve_at(&p, [3, 0]), [[0.0, 1.0], [0.0, 0.0], [0.0, 0.0]]);
}

#[test]
fn separate_contours_do_not_share_texels() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::ring());
    let p = pack(&atlas).unwrap();
    // two closed contours of 4 lines: 5 texels each
    assert!(p.curve_texels[10..].iter().all(|t| *t == [0; 4]));
    assert_ne!(p.curve_texels[9], [0; 4]);
}

#[test]
fn curve_data_round_trips_through_f16() {
    let mut atlas = SluggerAtlas::new();
    let outline = shapes::donut();
    atlas.insert(key(0, 1), outline.clone());
    let p = pack(&atlas).unwrap();
    let g = &p.glyphs[&key(0, 1)];
    let s = start(g);
    let mut seen = 0;
    for b in 0..(g.band_max[0] as usize + g.band_max[1] as usize + 2) {
        let [count, off] = p.band_texels[s + b];
        for i in 0..count as usize {
            let got = curve_at(&p, p.band_texels[s + off as usize + i]);
            let near = outline.curves.iter().any(|c| {
                c.points.iter().zip(got).all(|(a, b)| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3)
            });
            assert!(near, "packed curve {got:?} matches no source curve");
            seen += 1;
        }
    }
    assert!(seen > 0);
}

#[test]
fn band_transform_maps_bounds_to_band_indexes() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::square(0.0, -0.25, 1.0, 0.75));
    let g = pack(&atlas).unwrap().glyphs[&key(0, 1)];
    let [sx, sy, ox, oy] = g.band_transform;
    let n = g.band_max[1] as f32 + 1.0;
    assert_eq!((0.0 * sx + ox, 1.0 * sx + ox), (0.0, n));
    assert_eq!((-0.25 * sy + oy, 0.75 * sy + oy), (0.0, n));
}

#[test]
fn band_count_follows_curve_count_up_to_eight() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::square(0.0, 0.0, 1.0, 1.0));
    atlas.insert(key(0, 2), shapes::circle(32));
    let p = pack(&atlas).unwrap();
    assert_eq!(p.glyphs[&key(0, 1)].band_max, [3, 3]);
    assert_eq!(p.glyphs[&key(0, 2)].band_max, [7, 7]);
}

#[test]
fn tex_zw_bits_match_vertex_shader_layout() {
    let g = PackedGlyph { location: [5, 2], band_max: [7, 3], band_transform: [0.0; 4] };
    assert_eq!(g.tex_zw_bits(), [5 | 2 << 16, 7 | 3 << 16]);
}

#[test]
fn byte_output_is_whole_little_endian_rows() {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), shapes::square(0.0, 0.0, 1.0, 1.0));
    let p = pack(&atlas).unwrap();
    let bytes = p.curve_bytes();
    assert_eq!(bytes.len(), TEXTURE_WIDTH * 8);
    assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), p.curve_texels[0][1]);
    assert_eq!(p.band_bytes().len(), TEXTURE_WIDTH * 4);
}

/// Regression: curves and band data must never cross a row end, because the
/// shaders add to x without wrapping. Thousands of glyphs force many rows.
#[test]
fn large_atlas_keeps_every_run_inside_one_row() {
    let mut atlas = SluggerAtlas::new();
    for g in 0..3000 {
        atlas.insert(key(g % 7, g), shapes::wobbly(3 + (g as usize % 20), g));
    }
    let p = pack(&atlas).unwrap();
    assert!(p.curve_height() > 2 && p.band_height() > 2);
    assert_eq!(p.glyphs.len(), 3000);
    assert_in_bounds(&p);
}

#[test]
fn real_fonts_pack_in_bounds() {
    for path in common::fonts::test_fonts() {
        let data = std::fs::read(&path).unwrap();
        let src = slugger_ttf::TtfSource::new(slugger_ttf::ttf_parser::Face::parse(&data, 0).unwrap());
        let mut atlas = SluggerAtlas::new();
        for g in 0..src.face.number_of_glyphs() as u32 {
            atlas.get_or_load(key(0, g), &src);
        }
        let p = pack(&atlas).unwrap();
        assert_eq!(p.glyphs.len(), atlas.glyphs.len(), "{}", path.display());
        assert_in_bounds(&p);
    }
}
