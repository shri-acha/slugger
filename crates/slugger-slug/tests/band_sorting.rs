//! Band contents: which curves go in each band and in what order. The shader
//! stops at the first curve that lies wholly behind the pixel, so a wrong order
//! silently drops curves.

mod common;

use common::{key, shapes};
use half::f16;
use slugger_core::GlyphCache;
use slugger_slug::{PackedAtlas, PackedGlyph, SluggerAtlas, TEXTURE_WIDTH, pack};

/// Curves of band `b` as read back from the textures, in packed order.
fn band(p: &PackedAtlas, g: &PackedGlyph, b: usize) -> Vec<[[f32; 2]; 3]> {
    let s = g.location[1] as usize * TEXTURE_WIDTH + g.location[0] as usize;
    let [count, off] = p.band_texels[s + b];
    let f = |v: u16| f16::from_bits(v).to_f32();
    (0..count as usize)
        .map(|i| {
            let [x, y] = p.band_texels[s + off as usize + i];
            let t = y as usize * TEXTURE_WIDTH + x as usize;
            let [a, c] = [p.curve_texels[t], p.curve_texels[t + 1]];
            [[f(a[0]), f(a[1])], [f(a[2]), f(a[3])], [f(c[0]), f(c[1])]]
        })
        .collect()
}

fn max(c: &[[f32; 2]; 3], axis: usize) -> f32 {
    c.iter().map(|p| p[axis]).fold(f32::NEG_INFINITY, f32::max)
}

fn packed(outline: slugger_core::GlyphOutline) -> (PackedAtlas, PackedGlyph) {
    let mut atlas = SluggerAtlas::new();
    atlas.insert(key(0, 1), outline);
    let p = pack(&atlas).unwrap();
    let g = p.glyphs[&key(0, 1)];
    (p, g)
}

#[test]
fn horizontal_bands_sort_by_descending_max_x() {
    for (name, outline) in shapes::all() {
        let (p, g) = packed(outline);
        for b in 0..=g.band_max[1] as usize {
            let list = band(&p, &g, b);
            assert!(list.windows(2).all(|w| max(&w[0], 0) >= max(&w[1], 0)), "{name} band {b}");
        }
    }
}

#[test]
fn vertical_bands_sort_by_descending_max_y() {
    for (name, outline) in shapes::all() {
        let (p, g) = packed(outline);
        let h = g.band_max[1] as usize + 1;
        for b in 0..=g.band_max[0] as usize {
            let list = band(&p, &g, h + b);
            assert!(list.windows(2).all(|w| max(&w[0], 1) >= max(&w[1], 1)), "{name} band {b}");
        }
    }
}

#[test]
fn bands_skip_straight_lines_parallel_to_them() {
    let (p, g) = packed(shapes::square(0.0, 0.0, 1.0, 1.0));
    let h = g.band_max[1] as usize + 1;
    for b in 0..h {
        // horizontal bands: only the two vertical edges, right edge first
        let list = band(&p, &g, b);
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|c| c[0][0] == c[2][0]));
        assert_eq!(list[0][0][0], 1.0);
    }
    for b in 0..=g.band_max[0] as usize {
        // vertical bands: only the two horizontal edges, top edge first
        let list = band(&p, &g, h + b);
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|c| c[0][1] == c[2][1]));
        assert_eq!(list[0][0][1], 1.0);
    }
}

#[test]
fn every_crossing_curve_is_in_its_band() {
    for (name, outline) in shapes::all() {
        let (p, g) = packed(outline.clone());
        let [_, y0, _, y1] = outline.bounds;
        let n = g.band_max[1] as usize + 1;
        for b in 0..n {
            let lo = y0 + (y1 - y0) * b as f32 / n as f32;
            let hi = y0 + (y1 - y0) * (b + 1) as f32 / n as f32;
            let want = outline
                .curves
                .iter()
                .filter(|c| {
                    let ys = c.points.map(|q| q[1]);
                    let (mn, mx) = (ys.iter().cloned().fold(f32::INFINITY, f32::min), ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max));
                    !(ys[0] == ys[1] && ys[1] == ys[2]) && mx >= lo && mn <= hi
                })
                .count();
            assert!(band(&p, &g, b).len() >= want, "{name} band {b} is missing curves");
        }
    }
}
