//! Coverage checks shared by the render and incremental-packing tests.

use slugger_core::{GlyphKey, GlyphOutline};
use slugger_slug::PackedAtlas;

use super::{slug_cpu, winding};

pub const PPEM: f32 = 64.0;

/// Checks a `steps` x `steps` grid of pixels over the glyph, skipping any within
/// 2 px of an edge: full coverage inside, none outside. Returns how many pixels
/// were checked.
pub fn check_glyph_grid(p: &PackedAtlas, k: GlyphKey, outline: &GlyphOutline, label: &str, steps: usize) -> usize {
    let g = p.glyphs[&k];
    let [x0, y0, x1, y1] = outline.bounds;
    let pad = 0.1;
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
