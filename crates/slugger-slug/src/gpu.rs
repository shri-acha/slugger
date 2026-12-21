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

use crate::alloc::RowAlloc;
use crate::atlas::{GlyphEntry, SluggerAtlas, TrackedAtlas};

#[cfg(test)]
thread_local! {
    /// Glyphs a sync looked at, so tests can see that a proven hit looks at none.
    static SCANNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[inline(always)]
fn scanned(_n: usize) {
    #[cfg(test)]
    SCANNED.with(|c| c.set(c.get() + _n));
}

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

/// Where a packed glyph's data sits in the two textures, and what it was
/// packed from.
struct Placed {
    serial: u64,
    curves: (usize, usize),
    bands: (usize, usize),
    /// exact packing inputs, to catch in-place edits (empty for [`pack`])
    bounds: [u32; 4],
    snapshot: Box<[Curve]>,
    /// the last sync that found this glyph unchanged
    seen: u64,
}

impl Placed {
    /// True if `entry` would pack exactly as this did: same serial, same
    /// bound bits and same curve bits. Compares every bit, so it never takes
    /// a changed glyph for an unchanged one.
    fn same_inputs(&self, entry: &GlyphEntry, curves: &[Curve]) -> bool {
        let start = entry.curve_start as usize;
        let Some(now) = start.checked_add(entry.curve_count as usize).and_then(|end| curves.get(start..end)) else {
            return false;
        };
        if self.serial != entry.serial || self.bounds != entry.bounds.map(f32::to_bits) || now.len() != self.snapshot.len() {
            return false;
        }
        // no early exit per curve, so this stays a straight vectorizable loop
        let mut diff = 0u32;
        for (a, b) in now.iter().zip(&self.snapshot[..]) {
            for i in 0..3 {
                for j in 0..2 {
                    diff |= a.points[i][j].to_bits() ^ b.points[i][j].to_bits();
                }
            }
        }
        diff == 0
    }
}

/// Rows of the textures that a `Packer::sync` changed. Upload these rows; if
/// the height grew, the textures need reallocating first (keeping their rows).
///
/// After a failed sync, the next successful one also reports every row the
/// failed ones wrote and any growth they caused, so applying only the updates
/// of successful syncs keeps an uploaded copy exact.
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
/// that were added, replaced or edited and reusing the texture space of
/// evicted ones. The textures never shrink.
///
/// # Cost of a sync
///
/// [`Packer::sync`] takes any `&SluggerAtlas`. Its fields are public, so a
/// curve or bound can have been edited in place without any record, and the
/// only proof that nothing changed is to look: every sync compares each live
/// glyph's exact packing inputs (serial, bound bits, curve bits) with a copy
/// kept from when it was packed. That is O(glyph slots + live curves) even
/// when nothing changed.
///
/// [`Packer::sync_tracked`] takes a [`TrackedAtlas`], which records changes.
/// When nothing changed since this packer's last successful sync of it, it
/// returns at once, without looking at a glyph or allocating. After changes
/// made only through [`GlyphCache`](slugger_core::GlyphCache) it matches
/// unchanged glyphs by serial and skips the curve comparison; after
/// [`TrackedAtlas::atlas_mut`] it checks everything, as `sync` does.
///
/// Each packer keeps a copy of the inputs it packed: about 24 bytes per live
/// curve plus a few dozen per glyph. [`pack`] keeps none. An atlas whose
/// index points outside `glyphs` or `curves` (possible only through raw
/// edits) makes either sync panic, as before; the packer then forgets any
/// proof, and rows written before the panic are reported by the next
/// successful sync.
pub struct Packer {
    packed: PackedAtlas,
    curve_alloc: RowAlloc,
    band_alloc: RowAlloc,
    placed: HashMap<GlyphKey, Placed>,
    /// rows written since the last successful sync
    pending_curve_rows: BTreeSet<usize>,
    pending_band_rows: BTreeSet<usize>,
    /// texture heights the last successful sync reported
    reported: (usize, usize),
    /// `(source, revision)` of the last successful `sync_tracked`, if nothing
    /// was synced since
    proven: Option<(u64, u64)>,
    /// false for a one-shot [`pack`]: no input copies, no dirty rows
    incremental: bool,
    /// counts syncs, to mark glyphs found unchanged
    sweep: u64,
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
            pending_curve_rows: BTreeSet::new(),
            pending_band_rows: BTreeSet::new(),
            reported: (0, 0),
            proven: None,
            incremental: true,
            sweep: 0,
        }
    }

    pub fn packed(&self) -> &PackedAtlas {
        &self.packed
    }

    pub fn into_packed(self) -> PackedAtlas {
        self.packed
    }

    /// Brings the textures up to date with `atlas`: drops evicted, replaced or
    /// edited glyphs, then packs new ones into the freed space first.
    ///
    /// Compares every live glyph's packing inputs with the copy kept when it
    /// was packed, so it is correct after any edit of the public fields, but
    /// it is O(glyph slots + live curves) even when nothing changed. Use
    /// [`sync_tracked`](Self::sync_tracked) to skip that.
    pub fn sync(&mut self, atlas: &SluggerAtlas) -> Result<PackUpdate, PackError> {
        self.proven = None;
        self.sync_inner(atlas, true)
    }

    /// Like [`sync`](Self::sync), but returns an empty update at once, without
    /// looking at any glyph or allocating, when `atlas` is the source this
    /// packer last synced successfully and has not changed since. If it
    /// changed only through [`GlyphCache`](slugger_core::GlyphCache) calls, unchanged glyphs are matched
    /// by serial, skipping the curve comparison.
    pub fn sync_tracked(&mut self, atlas: &TrackedAtlas) -> Result<PackUpdate, PackError> {
        let now = (atlas.source, atlas.revision);
        if self.proven == Some(now) {
            return Ok(PackUpdate::default());
        }
        // serials are only proof within one source, and only if nothing was
        // lent out raw since the revision this packer last saw
        let trusted = matches!(self.proven, Some((s, r)) if s == atlas.source && atlas.raw_at <= r);
        // forget the proof before anything can fail
        self.proven = None;
        let update = self.sync_inner(&atlas.atlas, !trusted)?;
        self.proven = Some(now);
        Ok(update)
    }

    /// `verify`: compare exact inputs, not just serials.
    fn sync_inner(&mut self, atlas: &SluggerAtlas, verify: bool) -> Result<PackUpdate, PackError> {
        // Walk the atlas slots in memory order (curves are laid out roughly in
        // slot order, and so are the copies, packed oldest first), marking
        // each placed glyph that is live and unchanged. Walking `placed` in
        // hash order instead made every comparison a cache miss.
        self.sweep += 1;
        let sweep = self.sweep;
        if !self.placed.is_empty() {
            scanned(atlas.glyphs.len());
            for (h, e) in atlas.glyphs.iter().enumerate() {
                // live only if the index points here; a stale or re-keyed slot
                // marks nothing, so its glyph counts as changed
                if atlas.index.get(&e.key) != Some(&(h as u32)) {
                    continue;
                }
                if let Some(p) = self.placed.get_mut(&e.key) {
                    let same = if verify { p.same_inputs(e, &atlas.curves) } else { e.serial == p.serial };
                    if same {
                        p.seen = sweep;
                    }
                }
            }
        }
        let (curve_alloc, band_alloc, glyphs) = (&mut self.curve_alloc, &mut self.band_alloc, &mut self.packed.glyphs);
        self.placed.retain(|k, p| {
            if p.seen == sweep {
                return true;
            }
            curve_alloc.free(p.curves.0, p.curves.1);
            band_alloc.free(p.bands.0, p.bands.1);
            glyphs.remove(k);
            false
        });

        // every placed key is live now, so equal counts mean no new keys
        let mut new: Vec<(GlyphKey, &GlyphEntry)> = Vec::new();
        if self.placed.len() != atlas.index.len() {
            scanned(atlas.index.len());
            new = atlas
                .index
                .iter()
                .filter(|(k, _)| !self.placed.contains_key(k))
                .map(|(k, &h)| (*k, atlas.entry(h)))
                .collect();
            // oldest first, so packing is deterministic
            new.sort_by_key(|(_, e)| e.serial);
        }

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

            // kept on the packer, so rows written before a failure are still
            // reported by the next successful sync
            let (bounds, snapshot) = if self.incremental {
                rows_of(c_at, c_len, &mut self.pending_curve_rows);
                rows_of(b_at, block.len(), &mut self.pending_band_rows);
                (entry.bounds.map(f32::to_bits), Box::from(curves))
            } else {
                ([0; 4], Box::default())
            };
            self.placed.insert(
                key,
                Placed { serial: entry.serial, curves: (c_at, c_len), bands: (b_at, block.len()), bounds, snapshot, seen: sweep },
            );
            self.packed.glyphs.insert(key, glyph);
        }

        // cover rows that only a failed glyph's allocation reached
        self.packed.curve_texels.resize(self.curve_alloc.height() * TEXTURE_WIDTH, [0; 4]);
        self.packed.band_texels.resize(self.band_alloc.height() * TEXTURE_WIDTH, [0; 2]);
        let height = (self.packed.curve_height(), self.packed.band_height());
        let grew = height != self.reported;
        self.reported = height;
        Ok(PackUpdate {
            curve_rows: std::mem::take(&mut self.pending_curve_rows).into_iter().collect(),
            band_rows: std::mem::take(&mut self.pending_band_rows).into_iter().collect(),
            grew,
        })
    }
}

/// Packs every live glyph of `atlas` into fresh texture data. Use a [`Packer`]
/// to keep textures up to date as glyphs come and go.
pub fn pack(atlas: &SluggerAtlas) -> Result<PackedAtlas, PackError> {
    let mut packer = Packer { incremental: false, ..Packer::new() };
    packer.sync_inner(atlas, true)?;
    Ok(packer.into_packed())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(a: [f32; 2], b: [f32; 2]) -> Curve {
        Curve { points: [a, b, b] }
    }

    use slugger_core::{FontId, GlyphCache, GlyphOutline};

    fn scans<T>(f: impl FnOnce() -> T) -> (T, usize) {
        let before = SCANNED.with(|c| c.get());
        let r = f();
        (r, SCANNED.with(|c| c.get()) - before)
    }

    fn glyph(g: u32) -> (GlyphKey, GlyphOutline) {
        let curves = (0..6).map(|i| line([i as f32 * 0.1, 0.0], [0.5, 0.2 + g as f32 * 1e-3])).collect();
        (GlyphKey { font: FontId(g % 3), glyph: g }, GlyphOutline { curves, bounds: [0.0, 0.0, 1.0, 1.0], advance: 1.0 })
    }

    fn tracked(n: u32) -> TrackedAtlas {
        let mut t = TrackedAtlas::new();
        for g in 0..n {
            let (k, o) = glyph(g);
            t.insert(k, o);
        }
        t
    }

    #[test]
    fn proven_hit_looks_at_no_glyph() {
        let mut t = tracked(500);
        let mut p = Packer::new();
        let (_, n) = scans(|| p.sync_tracked(&t).unwrap());
        assert!(n >= 500);
        let (u, n) = scans(|| p.sync_tracked(&t).unwrap());
        assert_eq!((u, n), (PackUpdate::default(), 0));
        // a missing eviction is no change
        assert!(!t.evict(GlyphKey { font: FontId(9), glyph: 9 }));
        let (u, n) = scans(|| p.sync_tracked(&t).unwrap());
        assert_eq!((u, n), (PackUpdate::default(), 0));
    }

    #[test]
    fn changes_and_other_sources_are_never_a_hit() {
        let mut t = tracked(100);
        let other = tracked(100);
        let mut p = Packer::new();
        p.sync_tracked(&t).unwrap();
        assert!(scans(|| p.sync_tracked(&other).unwrap()).1 > 0, "other source");
        assert!(scans(|| p.sync_tracked(&t).unwrap()).1 > 0, "back to the first");
        assert_eq!(scans(|| p.sync_tracked(&t).unwrap()).1, 0);
        t.evict(GlyphKey { font: FontId(0), glyph: 0 });
        assert!(scans(|| p.sync_tracked(&t).unwrap()).1 > 0, "eviction");
        let _ = t.atlas_mut();
        assert!(scans(|| p.sync_tracked(&t).unwrap()).1 > 0, "lent out");
        p.sync(&t).unwrap();
        assert!(scans(|| p.sync_tracked(&t).unwrap()).1 > 0, "raw sync in between");
        assert_eq!(scans(|| p.sync_tracked(&t).unwrap()).1, 0);
    }

    #[test]
    fn trusted_only_after_tracked_changes_from_the_same_source() {
        let mut t = tracked(50);
        let mut p = Packer::new();
        p.sync_tracked(&t).unwrap();
        assert!(matches!(p.proven, Some((s, r)) if s == t.source && t.raw_at <= r));
        let (k, o) = glyph(1000);
        t.insert(k, o);
        assert!(matches!(p.proven, Some((s, r)) if s == t.source && t.raw_at <= r), "insert keeps trust");
        t.atlas_mut();
        assert!(!matches!(p.proven, Some((s, r)) if s == t.source && t.raw_at <= r), "atlas_mut drops it");
        p.sync_tracked(&t).unwrap();
        assert!(matches!(p.proven, Some((s, r)) if s == t.source && t.raw_at <= r));
    }

    /// The original API still has to look, but only once per glyph when no key
    /// was added: the second pass over the index is skipped.
    #[test]
    fn raw_unchanged_sync_looks_once_per_glyph() {
        let t = tracked(300);
        let mut p = Packer::new();
        p.sync(&t).unwrap();
        let (u, n) = scans(|| p.sync(&t).unwrap());
        assert_eq!((u, n), (PackUpdate::default(), 300));
    }

    #[test]
    fn failure_forgets_the_proof() {
        let mut t = tracked(20);
        let mut p = Packer::new();
        p.sync_tracked(&t).unwrap();
        let curves = (0..5000).map(|i| line([i as f32 / 5000.0, 0.0], [i as f32 / 5000.0, 1.0])).collect();
        let k = GlyphKey { font: FontId(7), glyph: 7 };
        t.insert(k, GlyphOutline { curves, bounds: [0.0, 0.0, 1.0, 1.0], advance: 1.0 });
        assert_eq!(p.sync_tracked(&t), Err(PackError::TooLarge));
        assert_eq!(p.proven, None);
        assert_eq!(p.sync_tracked(&t), Err(PackError::TooLarge));
        t.evict(k);
        p.sync_tracked(&t).unwrap();
        assert_eq!(scans(|| p.sync_tracked(&t).unwrap()).1, 0);
    }

    #[test]
    fn fresh_pack_keeps_no_input_copies() {
        let t = tracked(50);
        let mut p = Packer { incremental: false, ..Packer::new() };
        p.sync_inner(&t, true).unwrap();
        assert!(p.placed.values().all(|pl| pl.snapshot.is_empty()));
        assert!(p.pending_curve_rows.is_empty() && p.pending_band_rows.is_empty());
        let mut q = Packer::new();
        q.sync(&t).unwrap();
        assert_eq!(q.placed.values().map(|pl| pl.snapshot.len()).sum::<usize>(), 50 * 6);
        assert_eq!(p.packed.curve_texels, q.packed.curve_texels);
        assert_eq!(p.packed.band_texels, q.packed.band_texels);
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
