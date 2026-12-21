//! Coverage checks shared by the render and incremental-packing tests.

use slugger_core::{GlyphKey, GlyphOutline};
use slugger_slug::{PackUpdate, PackedAtlas, TEXTURE_WIDTH};

use super::{slug_cpu, winding};

pub const PPEM: f32 = 64.0;

/// Checks a `steps` x `steps` grid of pixels over the glyph, skipping any within
/// 2 px of an edge: full coverage inside, none outside. Returns how many pixels
/// were checked.
pub fn check_glyph_grid(p: &PackedAtlas, k: GlyphKey, outline: &GlyphOutline, label: &str, steps: usize) -> usize {
    check_glyph_counts(p, k, outline, label, steps).0
}

/// Like [`check_glyph_grid`], but returns `(checked, inside)`: how many
/// pixels were checked and how many of those had to be fully covered.
pub fn check_glyph_counts(p: &PackedAtlas, k: GlyphKey, outline: &GlyphOutline, label: &str, steps: usize) -> (usize, usize) {
    let g = p.glyphs[&k];
    let [x0, y0, x1, y1] = outline.bounds;
    let pad = 0.1;
    let (mut checked, mut filled) = (0, 0);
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
            filled += inside as usize;
        }
    }
    (checked, filled)
}

pub fn check_glyph(p: &PackedAtlas, k: GlyphKey, outline: &GlyphOutline, label: &str) -> usize {
    check_glyph_grid(p, k, outline, label, 32)
}

/// The shader's coverage for `k` at a fixed set of points, including points
/// near edges. Two packings of the same glyph should give the same values.
pub fn coverage_samples(p: &PackedAtlas, k: GlyphKey, bounds: [f32; 4]) -> Vec<f32> {
    let g = p.glyphs[&k];
    let [x0, y0, x1, y1] = bounds;
    (0..12)
        .flat_map(|j| (0..12).map(move |i| (i, j)))
        .map(|(i, j)| {
            let x = x0 + (x1 - x0) * (i as f32 + 0.5) / 12.0;
            let y = y0 + (y1 - y0) * (j as f32 + 0.5) / 12.0;
            slug_cpu::coverage(p, &g, [x, y], PPEM)
        })
        .collect()
}

/// One packed glyph read back the way the shader reads it, but independent of
/// where it sits: band metadata, then for every band the curves it lists, as
/// the `f16` bits of `p1`, `p2` and `p3`.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedGlyph {
    pub band_max: [u8; 2],
    pub band_transform_bits: [u32; 4],
    pub bands: Vec<Vec<[u16; 6]>>,
}

fn texel_at(loc: [u16; 2], offset: usize) -> usize {
    loc[1] as usize * TEXTURE_WIDTH + loc[0] as usize + offset
}

pub fn decode_glyph(p: &PackedAtlas, k: GlyphKey) -> DecodedGlyph {
    let g = p.glyphs[&k];
    let headers = (g.band_max[0] as usize + 1) + (g.band_max[1] as usize + 1);
    let bands = (0..headers)
        .map(|h| {
            let [count, offset] = p.band_texels[texel_at(g.location, h)];
            (0..count as usize)
                .map(|i| {
                    let [cx, cy] = p.band_texels[texel_at(g.location, offset as usize + i)];
                    let at = cy as usize * TEXTURE_WIDTH + cx as usize;
                    let (a, b) = (p.curve_texels[at], p.curve_texels[at + 1]);
                    [a[0], a[1], a[2], a[3], b[0], b[1]]
                })
                .collect()
        })
        .collect();
    DecodedGlyph { band_max: g.band_max, band_transform_bits: g.band_transform.map(f32::to_bits), bands }
}

/// A renderer that uploads only what `Packer::sync` reports: on `grew` it
/// reallocates to the new height keeping its old rows, then copies the
/// reported rows. If the packer ever forgets a row or a growth, the copy
/// drifts from `PackedAtlas` and `assert_matches` says where.
#[derive(Default)]
pub struct Uploader {
    pub curve: Vec<[u16; 4]>,
    pub band: Vec<[u16; 2]>,
    pub uploads: usize,
}

impl Uploader {
    pub fn apply(&mut self, u: &PackUpdate, p: &PackedAtlas) {
        if u.grew {
            assert!(p.curve_texels.len() >= self.curve.len() && p.band_texels.len() >= self.band.len(), "textures shrank");
            self.curve.resize(p.curve_texels.len(), [0; 4]);
            self.band.resize(p.band_texels.len(), [0; 2]);
        }
        for &r in &u.curve_rows {
            let s = r * TEXTURE_WIDTH;
            assert!(s + TEXTURE_WIDTH <= self.curve.len(), "curve row {r} reported past height without growth");
            self.curve[s..s + TEXTURE_WIDTH].copy_from_slice(&p.curve_texels[s..s + TEXTURE_WIDTH]);
        }
        for &r in &u.band_rows {
            let s = r * TEXTURE_WIDTH;
            assert!(s + TEXTURE_WIDTH <= self.band.len(), "band row {r} reported past height without growth");
            self.band[s..s + TEXTURE_WIDTH].copy_from_slice(&p.band_texels[s..s + TEXTURE_WIDTH]);
        }
        self.uploads += 1;
    }

    pub fn assert_matches(&self, p: &PackedAtlas, label: &str) {
        assert_eq!(self.curve.len(), p.curve_texels.len(), "{label}: curve height (missed growth)");
        assert_eq!(self.band.len(), p.band_texels.len(), "{label}: band height (missed growth)");
        let row = |a: usize| a / TEXTURE_WIDTH;
        if let Some(i) = (0..self.curve.len()).find(|&i| self.curve[i] != p.curve_texels[i]) {
            panic!("{label}: curve row {} was changed but never reported", row(i));
        }
        if let Some(i) = (0..self.band.len()).find(|&i| self.band[i] != p.band_texels[i]) {
            panic!("{label}: band row {} was changed but never reported", row(i));
        }
    }
}
