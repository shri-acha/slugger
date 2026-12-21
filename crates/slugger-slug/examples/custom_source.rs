//! A custom `OutlineSource`, cached and packed through public APIs only, with
//! no font file and no font crate.
//!
//! Run it with:
//!
//! ```text
//! cargo run -p slugger-slug --example custom_source
//! ```
//!
//! It builds outlines for a few "glyphs" in code, caches them with
//! `get_or_load` (a second lookup is a cache hit and never calls the source),
//! packs them into texture data with a `Packer`, then evicts one glyph and
//! syncs again. Every step checks itself and the example exits non-zero if
//! anything is off.

use std::cell::Cell;

use slugger_core::{Curve, FontId, GlyphCache, GlyphKey, GlyphOutline, OutlineSource};
use slugger_slug::{Packer, SluggerAtlas, TEXTURE_WIDTH};

/// Simple icons drawn in em units: glyph 0 is a square, 1 a triangle, 2 a
/// diamond with a square hole, 3 a blank that only advances. Counts how often
/// it is asked for an outline.
#[derive(Default)]
struct Icons {
    loads: Cell<usize>,
}

fn line(a: [f32; 2], b: [f32; 2]) -> Curve {
    // a straight line is a quadratic with its control point on the end point
    Curve { points: [a, b, b] }
}

/// A closed polygon. Counter-clockwise contours fill; clockwise ones cut holes.
fn polygon(pts: &[[f32; 2]]) -> Vec<Curve> {
    (0..pts.len()).map(|i| line(pts[i], pts[(i + 1) % pts.len()])).collect()
}

impl OutlineSource for Icons {
    fn outline(&self, glyph: u32) -> Option<GlyphOutline> {
        self.loads.set(self.loads.get() + 1);
        let (curves, bounds) = match glyph {
            0 => (polygon(&[[0.1, 0.0], [0.9, 0.0], [0.9, 0.8], [0.1, 0.8]]), [0.1, 0.0, 0.9, 0.8]),
            1 => (polygon(&[[0.0, 0.0], [1.0, 0.0], [0.5, 0.9]]), [0.0, 0.0, 1.0, 0.9]),
            2 => {
                let mut c = polygon(&[[0.5, 0.0], [1.0, 0.5], [0.5, 1.0], [0.0, 0.5]]);
                c.extend(polygon(&[[0.4, 0.4], [0.4, 0.6], [0.6, 0.6], [0.6, 0.4]]));
                (c, [0.0, 0.0, 1.0, 1.0])
            }
            // an empty outline still carries an advance, like a space
            3 => (Vec::new(), [0.0; 4]),
            _ => return None,
        };
        Some(GlyphOutline { curves, bounds, advance: 1.1 })
    }
}

fn main() {
    let icons = Icons::default();
    let font = FontId(7);
    let key = |glyph| GlyphKey { font, glyph };
    let mut atlas = SluggerAtlas::new();

    // load each glyph once; the second round is all cache hits
    for round in 0..2 {
        for g in 0..4 {
            let h = atlas.get_or_load(key(g), &icons).expect("icon exists");
            let e = atlas.entry(h);
            if round == 0 {
                println!("glyph {g}: {} curves, advance {}", e.curve_count, e.advance_width);
            }
        }
    }
    assert_eq!(icons.loads.get(), 4, "cache hits must not call the source");
    assert!(atlas.get_or_load(key(99), &icons).is_none(), "unknown glyphs are not cached");
    println!("cached {} glyphs with {} source loads", atlas.len(), icons.loads.get());

    let mut packer = Packer::new();
    let update = packer.sync(&atlas).expect("fits");
    let packed = packer.packed();
    println!(
        "packed {} glyphs: curve texture {}x{}, band texture {}x{}, rows to upload {:?} / {:?}",
        packed.glyphs.len(),
        TEXTURE_WIDTH,
        packed.curve_height(),
        TEXTURE_WIDTH,
        packed.band_height(),
        update.curve_rows,
        update.band_rows,
    );
    for g in 0..4 {
        let p = packed.glyphs[&key(g)];
        println!("  glyph {g}: band texel {:?}, bands {:?}, tex.zw bits {:?}", p.location, p.band_max, p.tex_zw_bits());
    }
    assert_eq!(packed.curve_bytes().len(), packed.curve_height() * TEXTURE_WIDTH * 8);
    assert_eq!(packed.band_bytes().len(), packed.band_height() * TEXTURE_WIDTH * 4);

    // evicting a glyph drops it from the next sync; its space is reused later
    assert!(atlas.evict(key(1)));
    packer.sync(&atlas).expect("fits");
    assert!(!packer.packed().glyphs.contains_key(&key(1)));
    assert!(packer.sync(&atlas).expect("fits").is_empty(), "no change, nothing to upload");
    println!("after evicting glyph 1: {} glyphs packed", packer.packed().glyphs.len());
    println!("ok");
}
