//! A CPU port of `SlugRender` from `shaders/slug_fragment.wgsl`. It reads a
//! `PackedAtlas` exactly the way the fragment shader reads its two textures, so
//! tests can check coverage end to end: cache, banding, packing and f16 data.
//!
//! Ported from `SlugPixelShader.hlsl` in https://github.com/EricLengyel/Slug
//! (commit e8c5f6dfdf04c7d855cd4a6d00325a96e72e701d), by way of the WGSL port.
//! Slug shader code Copyright 2017 by Eric Lengyel, used under the MIT License
//! (see `LICENSE-SLUG-MIT` in this crate). The Slug repository asks software
//! that distributes this code to credit Eric Lengyel.

use half::f16;
use slugger_slug::{PackedAtlas, PackedGlyph, TEXTURE_WIDTH};

const LOG_WIDTH: i32 = 12;

fn curve_load(p: &PackedAtlas, x: i32, y: i32) -> [f32; 4] {
    p.curve_texels[y as usize * TEXTURE_WIDTH + x as usize].map(|b| f16::from_bits(b).to_f32())
}

fn band_load(p: &PackedAtlas, x: i32, y: i32) -> [u32; 2] {
    p.band_texels[y as usize * TEXTURE_WIDTH + x as usize].map(u32::from)
}

fn sat(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn root_code(y1: f32, y2: f32, y3: f32) -> u32 {
    let i1 = y1.to_bits() >> 31;
    let i2 = y2.to_bits() >> 30;
    let i3 = y3.to_bits() >> 29;
    let mut shift = (i2 & 2) | (i1 & !2);
    shift = (i3 & 4) | (shift & !4);
    (0x2E74 >> shift) & 0x0101
}

/// `axis` 1 solves for y = 0 (SolveHorizPoly), 0 for x = 0 (SolveVertPoly).
fn solve(p12: [f32; 4], p3: [f32; 2], axis: usize) -> [f32; 2] {
    let other = 1 - axis;
    let a = [p12[0] - p12[2] * 2.0 + p3[0], p12[1] - p12[3] * 2.0 + p3[1]];
    let b = [p12[0] - p12[2], p12[1] - p12[3]];
    let (t1, t2);
    if a[axis].abs() < 1.0 / 65536.0 {
        let rb = 0.5 / b[axis];
        t1 = p12[axis] * rb;
        t2 = t1;
    } else {
        let ra = 1.0 / a[axis];
        let d = (b[axis] * b[axis] - a[axis] * p12[axis]).max(0.0).sqrt();
        t1 = (b[axis] - d) * ra;
        t2 = (b[axis] + d) * ra;
    }
    let f = |t: f32| (a[other] * t - b[other] * 2.0) * t + p12[other];
    [f(t1), f(t2)]
}

fn band_loc(glyph_loc: [i32; 2], offset: u32) -> [i32; 2] {
    let x = glyph_loc[0] + offset as i32;
    [x & ((1 << LOG_WIDTH) - 1), glyph_loc[1] + (x >> LOG_WIDTH)]
}

/// Coverage in [0, 1] of the pixel at em-space `rc`, at `ppem` pixels per em
/// (nonzero fill rule, no weight boost).
pub fn coverage(p: &PackedAtlas, g: &PackedGlyph, rc: [f32; 2], ppem: f32) -> f32 {
    let [z, w] = g.tex_zw_bits();
    let glyph_loc = [(z & 0xFFFF) as i32, (z >> 16) as i32];
    let band_max = [(w & 0xFFFF) as i32, ((w >> 16) & 0xFF) as i32];
    let bt = g.band_transform;
    let band = [
        ((rc[0] * bt[0] + bt[2]) as i32).clamp(0, band_max[0]),
        ((rc[1] * bt[1] + bt[3]) as i32).clamp(0, band_max[1]),
    ];

    // (axis solved, header x offset, which coordinate the early exit tests)
    let mut cov = [0.0f32; 2];
    let mut wgt = [0.0f32; 2];
    for (axis, header) in [(1usize, band[1]), (0, band_max[1] + 1 + band[0])] {
        let other = 1 - axis;
        let data = band_load(p, glyph_loc[0] + header, glyph_loc[1]);
        let loc = band_loc(glyph_loc, data[1]);
        for i in 0..data[0] as i32 {
            let cl = band_load(p, loc[0] + i, loc[1]).map(|v| v as i32);
            let c0 = curve_load(p, cl[0], cl[1]);
            let c1 = curve_load(p, cl[0] + 1, cl[1]);
            let p12 = [c0[0] - rc[0], c0[1] - rc[1], c0[2] - rc[0], c0[3] - rc[1]];
            let p3 = [c1[0] - rc[0], c1[1] - rc[1]];
            if p12[other].max(p12[other + 2]).max(p3[other]) * ppem < -0.5 {
                break;
            }
            let code = root_code(p12[axis], p12[axis + 2], p3[axis]);
            if code == 0 {
                continue;
            }
            let r = solve(p12, p3, axis).map(|v| v * ppem);
            // horizontal rays add the first root; vertical rays subtract it
            let sign = if axis == 1 { 1.0 } else { -1.0 };
            if code & 1 != 0 {
                cov[axis] += sign * sat(r[0] + 0.5);
                wgt[axis] = wgt[axis].max(sat(1.0 - r[0].abs() * 2.0));
            }
            if code > 1 {
                cov[axis] -= sign * sat(r[1] + 0.5);
                wgt[axis] = wgt[axis].max(sat(1.0 - r[1].abs() * 2.0));
            }
        }
    }
    let (xcov, ycov, xwgt, ywgt) = (cov[1], cov[0], wgt[1], wgt[0]);
    let c = ((xcov * xwgt + ycov * ywgt).abs() / (xwgt + ywgt).max(1.0 / 65536.0))
        .max(xcov.abs().min(ycov.abs()));
    sat(c)
}
