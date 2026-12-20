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
//! Only live glyphs are packed. A [`Packer`] keeps the textures up to date as
//! glyphs come and go, repacking only what changed.

use std::collections::{BTreeSet, HashMap};

use half::f16;
use slugger_core::{Curve, GlyphKey};

use slugger_core::GlyphCache;

use crate::alloc::RowAlloc;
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

/// One glyph's band data, laid out from column 0: header texels, then the
/// curve lists. Offsets are relative to the block start, so a block of at most
/// one row can go anywhere inside a row.
fn band_block(entry: &GlyphEntry, curves: &[Curve], curve_locs: &[[u16; 2]]) -> Result<(Vec<[u16; 2]>, PackedGlyph), PackError> {
    let [x0, y0, x1, y1] = entry.bounds;
    let n = curves.len().clamp(1, MAX_BANDS_PER_AXIS);
    let lists: Vec<Vec<usize>> = band_lists(curves, y0, y1, n, 1)
        .into_iter()
        .chain(band_lists(curves, x0, x1, n, 0))
        .collect();

    let mut block = vec![[0u16; 2]; lists.len()];
    for (h, list) in lists.iter().enumerate() {
        if list.is_empty() {
            continue;
        }
        if list.len() > TEXTURE_WIDTH {
            return Err(PackError::TooLarge);
        }
        // each curve list must sit in one row
        if block.len() % TEXTURE_WIDTH + list.len() > TEXTURE_WIDTH {
            block.resize(pad_to_row(block.len()), [0; 2]);
        }
        let offset = u16::try_from(block.len()).map_err(|_| PackError::TooLarge)?;
        block[h] = [list.len() as u16, offset];
        block.extend(list.iter().map(|&c| curve_locs[c]));
    }

    let (sx, ox) = band_scale_offset(x0, x1, n);
    let (sy, oy) = band_scale_offset(y0, y1, n);
    let glyph = PackedGlyph {
        location: [0, 0],
        band_max: [(n - 1) as u8, (n - 1) as u8],
        band_transform: [sx, sy, ox, oy],
    };
    Ok((block, glyph))
}

/// Where a packed glyph's data sits in the two textures.
struct Placed {
    serial: u64,
    curves: (usize, usize),
    bands: (usize, usize),
}

/// Rows of the textures that a `Packer::sync` changed. Upload these rows; if
/// the height grew, the textures need reallocating first.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PackUpdate {
    pub curve_rows: Vec<usize>,
    pub band_rows: Vec<usize>,
    pub grew: bool,
}

impl PackUpdate {
    pub fn is_empty(&self) -> bool {
        self.curve_rows.is_empty() && self.band_rows.is_empty()
    }
}

/// Keeps a `PackedAtlas` in step with a `SluggerAtlas`, packing only glyphs
/// that were added or replaced and reusing the texture space of evicted ones.
/// The textures never shrink.
pub struct Packer {
    packed: PackedAtlas,
    curve_alloc: RowAlloc,
    band_alloc: RowAlloc,
    placed: HashMap<GlyphKey, Placed>,
}

impl Default for Packer {
    fn default() -> Self {
        Self::new()
    }
}

fn rows_of(start: usize, len: usize, rows: &mut BTreeSet<usize>) {
    if len > 0 {
        rows.extend(start / TEXTURE_WIDTH..=(start + len - 1) / TEXTURE_WIDTH);
    }
}

impl Packer {
    pub fn new() -> Self {
        Self {
            packed: PackedAtlas { curve_texels: Vec::new(), band_texels: Vec::new(), glyphs: HashMap::new() },
            curve_alloc: RowAlloc::new(TEXTURE_WIDTH),
            band_alloc: RowAlloc::new(TEXTURE_WIDTH),
            placed: HashMap::new(),
        }
    }

    pub fn packed(&self) -> &PackedAtlas {
        &self.packed
    }

    pub fn into_packed(self) -> PackedAtlas {
        self.packed
    }

    /// Brings the textures up to date with `atlas`: drops evicted or replaced
    /// glyphs, then packs new ones into the freed space first.
    pub fn sync(&mut self, atlas: &SluggerAtlas) -> Result<PackUpdate, PackError> {
        let height = (self.curve_alloc.height(), self.band_alloc.height());

        let gone: Vec<GlyphKey> = self
            .placed
            .iter()
            .filter(|(k, p)| atlas.get(**k).is_none_or(|h| atlas.entry(h).serial != p.serial))
            .map(|(k, _)| *k)
            .collect();
        for k in gone {
            let p = self.placed.remove(&k).unwrap();
            self.curve_alloc.free(p.curves.0, p.curves.1);
            self.band_alloc.free(p.bands.0, p.bands.1);
            self.packed.glyphs.remove(&k);
        }

        // oldest first, so packing is deterministic
        let mut new: Vec<(GlyphKey, &GlyphEntry)> = atlas
            .index
            .iter()
            .filter(|(k, _)| !self.placed.contains_key(k))
            .map(|(k, &h)| (*k, atlas.entry(h)))
            .collect();
        new.sort_by_key(|(_, e)| e.serial);

        let (mut curve_rows, mut band_rows) = (BTreeSet::new(), BTreeSet::new());
        for (key, entry) in new {
            let start = entry.curve_start as usize;
            let curves = &atlas.curves[start..start + entry.curve_count as usize];

            let mut w = CurveWriter::default();
            let rel: Vec<usize> = curves.iter().map(|c| w.push(c)).collect();
            let c_len = w.texels.len();
            let c_at = self.curve_alloc.alloc(c_len);
            let locs = rel.iter().map(|&r| texel_xy(c_at + r)).collect::<Result<Vec<_>, _>>();
            let built = locs.and_then(|locs| band_block(entry, curves, &locs));
            let (block, mut glyph) = match built {
                Ok(b) => b,
                Err(e) => {
                    self.curve_alloc.free(c_at, c_len);
                    return Err(e);
                }
            };
            let b_at = self.band_alloc.alloc(block.len());
            glyph.location = match texel_xy(b_at) {
                Ok(l) => l,
                Err(e) => {
                    self.curve_alloc.free(c_at, c_len);
                    self.band_alloc.free(b_at, block.len());
                    return Err(e);
                }
            };

            let curve_end = self.curve_alloc.height() * TEXTURE_WIDTH;
            self.packed.curve_texels.resize(curve_end, [0; 4]);
            for (i, t) in w.texels.iter().enumerate() {
                self.packed.curve_texels[c_at + i] = t.map(|v| f16::from_f32(v).to_bits());
            }
            let band_end = self.band_alloc.height() * TEXTURE_WIDTH;
            self.packed.band_texels.resize(band_end, [0; 2]);
            self.packed.band_texels[b_at..b_at + block.len()].copy_from_slice(&block);

            rows_of(c_at, c_len, &mut curve_rows);
            rows_of(b_at, block.len(), &mut band_rows);
            self.placed.insert(key, Placed { serial: entry.serial, curves: (c_at, c_len), bands: (b_at, block.len()) });
            self.packed.glyphs.insert(key, glyph);
        }

        Ok(PackUpdate {
            curve_rows: curve_rows.into_iter().collect(),
            band_rows: band_rows.into_iter().collect(),
            grew: (self.curve_alloc.height(), self.band_alloc.height()) != height,
        })
    }
}

/// Packs every live glyph of `atlas` into fresh texture data. Use a [`Packer`]
/// to keep textures up to date as glyphs come and go.
pub fn pack(atlas: &SluggerAtlas) -> Result<PackedAtlas, PackError> {
    let mut packer = Packer::new();
    packer.sync(atlas)?;
    Ok(packer.into_packed())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(a: [f32; 2], b: [f32; 2]) -> Curve {
        Curve { points: [a, b, b] }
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
}
