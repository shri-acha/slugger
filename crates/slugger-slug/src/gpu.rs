//! Packs a [`SluggerAtlas`] into the two textures the Slug shaders read
//! (`shaders/slug_fragment.wgsl`), as plain texel data. No GPU API is used:
//! upload the bytes with whatever renderer you have.
//!
//! - Curve texture: `Rgba16Float`, [`TEXTURE_WIDTH`] texels wide. A curve is two
//!   texels in one row, `(p1.x, p1.y, p2.x, p2.y)` then `(p3.x, p3.y, ..)`.
//!   Connected curves share the texel at their common endpoint.
//! - Band texture: `Rg16Uint`, [`TEXTURE_WIDTH`] texels wide. Per glyph, one header
//!   texel per horizontal band, then one per vertical band, each
//!   `(curve count, offset to curve list)`. Each curve list holds `(x, y)`
//!   curve-texture locations, sorted by descending max x (horizontal bands) or
//!   max y (vertical bands).
//!
//! Only live glyphs are packed, so evicted glyphs drop out on the next `pack`.

use std::collections::HashMap;

use half::f16;
use slugger_core::{Curve, GlyphKey};

use crate::atlas::{GlyphEntry, SluggerAtlas};

/// Width of both textures, fixed by the shaders.
pub const TEXTURE_WIDTH: usize = 4096;
/// Most bands per axis for one glyph. A glyph gets one band per curve up to this.
const MAX_BANDS_PER_AXIS: usize = 8;
/// Bands overlap by this much (em units), as the Slug README recommends.
const BAND_EPSILON: f32 = 1.0 / 1024.0;

#[derive(Debug, PartialEq, Eq)]
pub enum PackError {
    /// The data needs more than 65536 rows, or one glyph's band data doesn't fit
    /// in the 16-bit offsets the band texture uses.
    TooLarge,
}

/// What the vertex shader needs to draw one packed glyph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PackedGlyph {
    /// `(x, y)` of the glyph's first header texel in the band texture
    pub location: [u16; 2],
    /// highest band index: `[x (vertical bands), y (horizontal bands)]`
    pub band_max: [u8; 2],
    /// the `bnd` vertex attribute: `(scale x, scale y, offset x, offset y)`
    pub band_transform: [f32; 4],
}

impl PackedGlyph {
    /// The `tex.z` and `tex.w` vertex attributes as raw bits (bitcast to `f32`
    /// when filling the vertex buffer). The even-odd flag is left off.
    pub fn tex_zw_bits(&self) -> [u32; 2] {
        [
            self.location[0] as u32 | (self.location[1] as u32) << 16,
            self.band_max[0] as u32 | (self.band_max[1] as u32) << 16,
        ]
    }
}

/// Texel data for both textures. Each has whole rows of [`TEXTURE_WIDTH`] texels.
pub struct PackedAtlas {
    /// `Rgba16Float` texels as `f16` bits
    pub curve_texels: Vec<[u16; 4]>,
    /// `Rg16Uint` texels
    pub band_texels: Vec<[u16; 2]>,
    pub glyphs: HashMap<GlyphKey, PackedGlyph>,
}

impl PackedAtlas {
    pub fn curve_height(&self) -> usize {
        self.curve_texels.len() / TEXTURE_WIDTH
    }

    pub fn band_height(&self) -> usize {
        self.band_texels.len() / TEXTURE_WIDTH
    }

    /// Curve texture as little-endian bytes, row by row.
    pub fn curve_bytes(&self) -> Vec<u8> {
        self.curve_texels.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// Band texture as little-endian bytes, row by row.
    pub fn band_bytes(&self) -> Vec<u8> {
        self.band_texels.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
    }
}

fn texel_xy(index: usize) -> Result<[u16; 2], PackError> {
    let y = u16::try_from(index / TEXTURE_WIDTH).map_err(|_| PackError::TooLarge)?;
    Ok([(index % TEXTURE_WIDTH) as u16, y])
}

fn pad_to_row(len: usize) -> usize {
    len.div_ceil(TEXTURE_WIDTH) * TEXTURE_WIDTH
}

/// Appends curves to the curve texture, sharing endpoint texels where it can.
#[derive(Default)]
struct CurveWriter {
    texels: Vec<[f32; 4]>,
    /// p3 of the last curve and the texel it sits in
    last_end: Option<([f32; 2], usize)>,
}

impl CurveWriter {
    /// Returns the index of the curve's first texel.
    fn push(&mut self, curve: &Curve) -> usize {
        let [p1, p2, p3] = curve.points;
        let start = match self.last_end {
            // both texels of a curve must sit in one row
            Some((end, t)) if end == p1 && t % TEXTURE_WIDTH != TEXTURE_WIDTH - 1 => t,
            _ => {
                if self.texels.len() % TEXTURE_WIDTH == TEXTURE_WIDTH - 1 {
                    self.texels.push([0.0; 4]);
                }
                self.texels.push([p1[0], p1[1], 0.0, 0.0]);
                self.texels.len() - 1
            }
        };
        self.texels[start][2] = p2[0];
        self.texels[start][3] = p2[1];
        self.texels.push([p3[0], p3[1], 0.0, 0.0]);
        self.last_end = Some((p3, start + 1));
        start
    }
}

/// Curves (by index into `curves`) for each band along one axis, sorted for the shader.
/// `axis` 1 = horizontal bands (split along y), 0 = vertical bands (split along x).
fn band_lists(curves: &[Curve], lo: f32, hi: f32, n: usize, axis: usize) -> Vec<Vec<usize>> {
    let other = 1 - axis;
    let size = (hi - lo) / n as f32;
    (0..n)
        .map(|i| {
            let b0 = lo + size * i as f32 - BAND_EPSILON;
            let b1 = lo + size * (i + 1) as f32 + BAND_EPSILON;
            let mut list: Vec<usize> = (0..curves.len())
                .filter(|&c| {
                    let p = curves[c].points;
                    // a straight line parallel to the band never crosses its rays
                    let parallel = p[0][axis] == p[1][axis] && p[1][axis] == p[2][axis];
                    let min = p.iter().map(|q| q[axis]).fold(f32::INFINITY, f32::min);
                    let max = p.iter().map(|q| q[axis]).fold(f32::NEG_INFINITY, f32::max);
                    !parallel && max >= b0 && min <= b1
                })
                .collect();
            let max_other = |c: usize| {
                curves[c].points.iter().map(|q| q[other]).fold(f32::NEG_INFINITY, f32::max)
            };
            list.sort_by(|&a, &b| max_other(b).total_cmp(&max_other(a)));
            list
        })
        .collect()
}

/// Scale and offset that map `[lo, hi]` onto band indexes `0..n`.
fn band_scale_offset(lo: f32, hi: f32, n: usize) -> (f32, f32) {
    if hi > lo {
        let scale = n as f32 / (hi - lo);
        (scale, -lo * scale)
    } else {
        (0.0, 0.0)
    }
}

fn pack_glyph(
    entry: &GlyphEntry,
    curves: &[Curve],
    curve_locs: &[[u16; 2]],
    bands: &mut Vec<[u16; 2]>,
) -> Result<PackedGlyph, PackError> {
    let [x0, y0, x1, y1] = entry.bounds;
    let n = curves.len().clamp(1, MAX_BANDS_PER_AXIS);
    let lists: Vec<Vec<usize>> = band_lists(curves, y0, y1, n, 1)
        .into_iter()
        .chain(band_lists(curves, x0, x1, n, 0))
        .collect();

    // header texels must all sit in the glyph's row
    let header_len = lists.len();
    if bands.len() % TEXTURE_WIDTH + header_len > TEXTURE_WIDTH {
        bands.resize(pad_to_row(bands.len()), [0; 2]);
    }
    let glyph_start = bands.len();
    bands.resize(glyph_start + header_len, [0; 2]);

    for (h, list) in lists.iter().enumerate() {
        if list.is_empty() {
            continue;
        }
        if list.len() > TEXTURE_WIDTH {
            return Err(PackError::TooLarge);
        }
        // each curve list must sit in one row
        if bands.len() % TEXTURE_WIDTH + list.len() > TEXTURE_WIDTH {
            bands.resize(pad_to_row(bands.len()), [0; 2]);
        }
        let offset = u16::try_from(bands.len() - glyph_start).map_err(|_| PackError::TooLarge)?;
        bands[glyph_start + h] = [list.len() as u16, offset];
        bands.extend(list.iter().map(|&c| curve_locs[c]));
    }

    let (sx, ox) = band_scale_offset(x0, x1, n);
    let (sy, oy) = band_scale_offset(y0, y1, n);
    Ok(PackedGlyph {
        location: texel_xy(glyph_start)?,
        band_max: [(n - 1) as u8, (n - 1) as u8],
        band_transform: [sx, sy, ox, oy],
    })
}

/// Packs every live glyph of `atlas` into fresh texture data.
pub fn pack(atlas: &SluggerAtlas) -> Result<PackedAtlas, PackError> {
    let mut live: Vec<(GlyphKey, u32)> = atlas.index.iter().map(|(k, h)| (*k, *h)).collect();
    live.sort_by_key(|&(_, h)| h);

    let mut curve_writer = CurveWriter::default();
    let mut band_texels = Vec::new();
    let mut glyphs = HashMap::new();

    for (key, handle) in live {
        let entry = atlas.entry(handle);
        let start = entry.curve_start as usize;
        let curves = &atlas.curves[start..start + entry.curve_count as usize];

        curve_writer.last_end = None;
        let curve_locs = curves
            .iter()
            .map(|c| texel_xy(curve_writer.push(c)))
            .collect::<Result<Vec<_>, _>>()?;
        glyphs.insert(key, pack_glyph(entry, curves, &curve_locs, &mut band_texels)?);
    }

    let mut curve_texels: Vec<[u16; 4]> = curve_writer
        .texels
        .iter()
        .map(|t| t.map(|v| f16::from_f32(v).to_bits()))
        .collect();
    curve_texels.resize(pad_to_row(curve_texels.len()), [0; 4]);
    band_texels.resize(pad_to_row(band_texels.len()), [0; 2]);
    texel_xy(curve_texels.len().max(band_texels.len()).saturating_sub(1))?;

    Ok(PackedAtlas { curve_texels, band_texels, glyphs })
}

#[cfg(test)]
mod tests {
    use super::*;
    use slugger_core::{FontId, GlyphCache, GlyphOutline};

    fn line(a: [f32; 2], b: [f32; 2]) -> Curve {
        Curve { points: [a, b, b] }
    }

    fn square() -> GlyphOutline {
        GlyphOutline {
            curves: vec![
                line([0.0, 0.0], [1.0, 0.0]),
                line([1.0, 0.0], [1.0, 1.0]),
                line([1.0, 1.0], [0.0, 1.0]),
                line([0.0, 1.0], [0.0, 0.0]),
            ],
            bounds: [0.0, 0.0, 1.0, 1.0],
            advance: 1.0,
        }
    }

    fn key(glyph: u32) -> GlyphKey {
        GlyphKey { font: FontId(0), glyph }
    }

    fn curve_at(packed: &PackedAtlas, loc: [u16; 2]) -> [[f32; 2]; 3] {
        let i = loc[1] as usize * TEXTURE_WIDTH + loc[0] as usize;
        let f = |b: u16| f16::from_bits(b).to_f32();
        let [a, b] = [packed.curve_texels[i], packed.curve_texels[i + 1]];
        [[f(a[0]), f(a[1])], [f(a[2]), f(a[3])], [f(b[0]), f(b[1])]]
    }

    /// The curves a band's header points to, read back the way the shader reads them.
    fn band_curves(packed: &PackedAtlas, g: &PackedGlyph, band: usize) -> Vec<[[f32; 2]; 3]> {
        let start = g.location[1] as usize * TEXTURE_WIDTH + g.location[0] as usize;
        let [count, offset] = packed.band_texels[start + band];
        let list = start + offset as usize;
        (0..count as usize).map(|i| curve_at(packed, packed.band_texels[list + i])).collect()
    }

    #[test]
    fn connected_curves_share_endpoint_texels() {
        let mut atlas = SluggerAtlas::new();
        atlas.insert(key(1), square());
        let packed = pack(&atlas).unwrap();
        // 4 connected curves take 5 texels, padded to one row
        assert_eq!(packed.curve_height(), 1);
        assert!(packed.curve_texels[5..].iter().all(|t| *t == [0; 4]));
        assert_eq!(curve_at(&packed, [3, 0]), [[0.0, 1.0], [0.0, 0.0], [0.0, 0.0]]);
    }

    #[test]
    fn horizontal_bands_skip_horizontal_lines_and_sort_by_max_x() {
        let mut atlas = SluggerAtlas::new();
        atlas.insert(key(1), square());
        let packed = pack(&atlas).unwrap();
        let g = &packed.glyphs[&key(1)];
        assert_eq!(g.band_max, [3, 3]);
        for band in 0..4 {
            // only the two vertical edges, right edge (max x = 1) first
            let curves = band_curves(&packed, g, band);
            assert_eq!(curves.len(), 2);
            assert_eq!(curves[0][0][0], 1.0);
            assert_eq!(curves[1][0][0], 0.0);
        }
        // vertical bands follow: only horizontal edges, top edge (max y = 1) first
        let curves = band_curves(&packed, g, 4);
        assert_eq!(curves.len(), 2);
        assert_eq!(curves[0][0][1], 1.0);
    }

    #[test]
    fn band_transform_maps_bounds_to_band_indexes() {
        let mut atlas = SluggerAtlas::new();
        let mut outline = square();
        outline.bounds = [0.0, -0.25, 1.0, 0.75];
        atlas.insert(key(1), outline);
        let g = pack(&atlas).unwrap().glyphs[&key(1)];
        let [sx, sy, ox, oy] = g.band_transform;
        assert_eq!(0.0 * sx + ox, 0.0);
        assert_eq!(1.0 * sx + ox, 4.0);
        assert_eq!(-0.25 * sy + oy, 0.0);
        assert_eq!(0.75 * sy + oy, 4.0);
    }

    #[test]
    fn evicted_glyphs_are_not_packed() {
        let mut atlas = SluggerAtlas::new();
        atlas.insert(key(1), square());
        atlas.insert(key(2), square());
        atlas.evict(key(1));
        let packed = pack(&atlas).unwrap();
        assert_eq!(packed.glyphs.len(), 1);
        assert_eq!(packed.glyphs[&key(2)].location, [0, 0]);
    }

    #[test]
    fn no_curve_straddles_a_row() {
        // two connected curves take 3 texels, so the 2-texel curves after them
        // reach the row end at an odd position and must skip its last texel
        let mut w = CurveWriter::default();
        w.push(&line([-2.0, 0.0], [-1.0, 0.0]));
        w.push(&line([-1.0, 0.0], [-1.0, 1.0]));
        assert_eq!(w.texels.len(), 3);
        let starts: Vec<usize> = (0..3000)
            .map(|i| {
                let x = i as f32;
                w.push(&line([x, 0.0], [x, 1.0]))
            })
            .collect();
        assert!(w.texels.len() > TEXTURE_WIDTH);
        assert!(starts.iter().all(|s| s % TEXTURE_WIDTH != TEXTURE_WIDTH - 1));
        assert_eq!(w.texels[starts[2047]][0], 2047.0);
        assert_eq!(w.texels[starts[2048]][0], 2048.0);
    }

    #[test]
    fn tex_zw_bits_match_vertex_shader_layout() {
        let g = PackedGlyph { location: [5, 2], band_max: [7, 3], band_transform: [0.0; 4] };
        assert_eq!(g.tex_zw_bits(), [5 | 2 << 16, 7 | 3 << 16]);
    }

    #[test]
    fn byte_output_is_whole_rows() {
        let mut atlas = SluggerAtlas::new();
        atlas.insert(key(1), square());
        let packed = pack(&atlas).unwrap();
        assert_eq!(packed.curve_bytes().len(), TEXTURE_WIDTH * 8);
        assert_eq!(packed.band_bytes().len(), TEXTURE_WIDTH * 4);
    }
}
