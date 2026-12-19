//! Synthetic glyph outlines in em units, so tests need no font file.
#![allow(dead_code)]

use std::f32::consts::PI;

use slugger_core::{Curve, GlyphOutline, OutlineSource};

pub fn line(a: [f32; 2], b: [f32; 2]) -> Curve {
    Curve { points: [a, b, b] }
}

pub fn quad(a: [f32; 2], c: [f32; 2], b: [f32; 2]) -> Curve {
    Curve { points: [a, c, b] }
}

/// Wraps curves in an outline whose bounds cover every control point.
pub fn outline(curves: Vec<Curve>) -> GlyphOutline {
    let pts = curves.iter().flat_map(|c| c.points);
    let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for [x, y] in pts {
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    GlyphOutline { curves, bounds: b, advance: b[2] }
}

/// Closed polygon through `pts`, as line curves. Counter-clockwise points fill.
pub fn polygon(pts: &[[f32; 2]]) -> Vec<Curve> {
    (0..pts.len()).map(|i| line(pts[i], pts[(i + 1) % pts.len()])).collect()
}

pub fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> GlyphOutline {
    outline(polygon(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]]))
}

/// Circle from `n` quadratic arcs; `clockwise` makes it a hole under nonzero fill.
pub fn circle_curves(c: [f32; 2], r: f32, n: usize, clockwise: bool) -> Vec<Curve> {
    let step = 2.0 * PI / n as f32 * if clockwise { -1.0 } else { 1.0 };
    let at = |a: f32, rr: f32| [c[0] + rr * a.cos(), c[1] + rr * a.sin()];
    let rc = r / (step / 2.0).cos();
    // compute each endpoint once so neighbouring arcs share it exactly
    let ends: Vec<[f32; 2]> = (0..n).map(|i| at(step * i as f32, r)).collect();
    (0..n)
        .map(|i| quad(ends[i], at(step * (i as f32 + 0.5), rc), ends[(i + 1) % n]))
        .collect()
}

pub fn circle(n: usize) -> GlyphOutline {
    outline(circle_curves([0.5, 0.5], 0.4, n, false))
}

/// Square with a square hole: two contours with opposite winding.
pub fn ring() -> GlyphOutline {
    let mut curves = polygon(&[[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9]]);
    curves.extend(polygon(&[[0.3, 0.3], [0.3, 0.7], [0.7, 0.7], [0.7, 0.3]]));
    outline(curves)
}

/// Disc with a round hole, both made of quadratics.
pub fn donut() -> GlyphOutline {
    let mut curves = circle_curves([0.5, 0.5], 0.45, 12, false);
    curves.extend(circle_curves([0.5, 0.5], 0.2, 8, true));
    outline(curves)
}

/// Overlapping contours with the same winding (as in many fonts' accents and
/// joins): the overlap must still fill once.
pub fn overlap() -> GlyphOutline {
    let mut curves = polygon(&[[0.1, 0.1], [0.6, 0.1], [0.6, 0.6], [0.1, 0.6]]);
    curves.extend(polygon(&[[0.4, 0.4], [0.9, 0.4], [0.9, 0.9], [0.4, 0.9]]));
    outline(curves)
}

/// Star polygon with a self-intersecting outline (centre has winding 2).
pub fn star() -> GlyphOutline {
    let pts: Vec<[f32; 2]> = (0..5)
        .map(|i| {
            let a = PI / 2.0 + i as f32 * 4.0 * PI / 5.0;
            [0.5 + 0.45 * a.cos(), 0.5 + 0.45 * a.sin()]
        })
        .collect();
    outline(polygon(&pts))
}

/// A glyph-like outline with `n` arcs, wobbled so curves differ.
pub fn wobbly(n: usize, seed: u32) -> GlyphOutline {
    let mut curves = circle_curves([0.5, 0.5], 0.4, n, false);
    for (i, c) in curves.iter_mut().enumerate() {
        let w = 1.0 + 0.15 * (((i as u32 * 7 + seed) % 5) as f32 - 2.0) / 2.0;
        let p = &mut c.points[1];
        *p = [0.5 + (p[0] - 0.5) * w, 0.5 + (p[1] - 0.5) * w];
    }
    outline(curves)
}

/// Every shape above, by name.
pub fn all() -> Vec<(&'static str, GlyphOutline)> {
    vec![
        ("square", square(0.1, 0.1, 0.9, 0.9)),
        ("circle", circle(8)),
        ("ring", ring()),
        ("donut", donut()),
        ("overlap", overlap()),
        ("star", star()),
        ("wobbly", wobbly(24, 3)),
    ]
}

/// An `OutlineSource` that serves `wobbly` shapes and counts loads.
#[derive(Default)]
pub struct SynthSource {
    pub curves_per_glyph: usize,
    pub loads: std::cell::Cell<usize>,
}

impl OutlineSource for SynthSource {
    fn outline(&self, glyph: u32) -> Option<GlyphOutline> {
        self.loads.set(self.loads.get() + 1);
        (glyph != u32::MAX).then(|| wobbly(self.curves_per_glyph.max(3), glyph))
    }
}
