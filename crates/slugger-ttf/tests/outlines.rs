//! Outlines read from real fonts through `TtfSource`.
//!
//! Each test keeps its original sample characters wherever a font maps them.
//! A font that lacks some (a script font) gets replacements chosen from its
//! own Unicode cmap, in codepoint order, by what ttf-parser reports for the
//! glyph directly (outline commands, bounding box, advance). Replacements
//! must draw and have a positive advance, which skips combining marks. The choice never
//! looks at `TtfSource` output, so it cannot pick a glyph because it passes.
//! Every font is checked on its own: one font failing does not hide another.

mod common;

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use slugger_core::{GlyphOutline, OutlineSource};
use slugger_ttf::TtfSource;
use slugger_ttf::ttf_parser::{Face, GlyphId, OutlineBuilder, Rect};

/// One glyph's outline commands as ttf-parser reports them, before any
/// conversion. Test-only and independent of `TtfSource`.
#[derive(Debug, Default, Clone, Copy)]
struct Census {
    /// contours that produced at least one segment
    contours: usize,
    lines: usize,
    quads: usize,
    cubics: usize,
    /// contours whose last point is not their first, so `close` adds an edge
    closing: usize,
    start: [f32; 2],
    current: [f32; 2],
    drew: bool,
}

impl Census {
    fn segment(&mut self, x: f32, y: f32) {
        self.current = [x, y];
        if !self.drew {
            self.drew = true;
            self.contours += 1;
        }
    }

    /// Curves `TtfSource` must emit: one per line or quadratic, two per
    /// cubic, one per closing edge.
    fn expected_curves(&self) -> usize {
        self.lines + self.quads + 2 * self.cubics + self.closing
    }
}

impl OutlineBuilder for Census {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = [x, y];
        self.current = [x, y];
        self.drew = false;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.lines += 1;
        self.segment(x, y);
    }

    fn quad_to(&mut self, _: f32, _: f32, x: f32, y: f32) {
        self.quads += 1;
        self.segment(x, y);
    }

    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
        self.cubics += 1;
        self.segment(x, y);
    }

    fn close(&mut self) {
        if self.current != self.start {
            self.closing += 1;
            if !self.drew {
                self.drew = true;
                self.contours += 1;
            }
        }
    }
}

/// A supplied font, its mapped characters in Unicode order, and its source data.
struct Font<'a> {
    name: String,
    src: TtfSource<'a>,
    cff: bool,
    /// every mapped character (glyph id not 0), in codepoint order
    mapped: Vec<(char, u32)>,
}

/// A glyph chosen for a test, and why.
#[derive(Debug, Clone, Copy)]
struct Pick {
    ch: char,
    id: u32,
    /// `true` for an original sample, `false` for a replacement
    original: bool,
    census: Census,
    /// source bounding box in font units
    rect: Rect,
}

impl Font<'_> {
    fn upem(&self) -> f32 {
        self.src.face.units_per_em() as f32
    }

    fn gid(&self, ch: char) -> Option<u32> {
        self.src.face.glyph_index(ch).map(|g| g.0 as u32).filter(|&g| g != 0)
    }

    fn census(&self, id: u32) -> Option<(Census, Rect)> {
        let mut c = Census::default();
        let rect = self.src.face.outline_glyph(GlyphId(id as u16), &mut c)?;
        Some((c, rect))
    }

    fn advance_em(&self, id: u32) -> f32 {
        self.src.face.glyph_hor_advance(GlyphId(id as u16)).unwrap_or(0) as f32 / self.upem()
    }

    /// Every mapped character of `originals`, then distinct replacements from
    /// the cmap, until there are `want`. A replacement must have source
    /// contours, a positive advance, and pass `suits`. Fails with the
    /// font, role and glyphs when there are too few. An original that is
    /// mapped but has no source outline also fails.
    fn pick(&self, role: &str, originals: &str, want: usize, suits: impl Fn(&Self, u32, &Census, Rect) -> bool) -> Vec<Pick> {
        let mut used = BTreeSet::new();
        let mut out = Vec::new();
        for ch in originals.chars() {
            let Some(id) = self.gid(ch) else { continue };
            let (census, rect) = self
                .census(id)
                .unwrap_or_else(|| panic!("{}: {role}: original {ch:?} (glyph {id}) has no source outline", self.name));
            if used.insert(id) {
                out.push(Pick { ch, id, original: true, census, rect });
            }
        }
        for &(ch, id) in &self.mapped {
            if out.len() >= want {
                break;
            }
            if used.contains(&id) {
                continue;
            }
            let Some((census, rect)) = self.census(id) else { continue };
            // a replacement draws and takes space (no zero-advance marks)
            if census.contours > 0 && self.advance_em(id) > 0.0 && suits(self, id, &census, rect) {
                used.insert(id);
                out.push(Pick { ch, id, original: false, census, rect });
            }
        }
        let list: Vec<String> = out.iter().map(|p| format!("{:?}#{}", p.ch, p.id)).collect();
        assert!(out.len() >= want, "{}: {role}: only {} of {want} suitable glyphs: {list:?}", self.name, out.len());
        let tag = |p: &Pick| if p.original { "" } else { "*" };
        let shown: Vec<String> = out
            .iter()
            .map(|p| format!("{:?}{}#{} (lines {}, quads {}, cubics {})", p.ch, tag(p), p.id, p.census.lines, p.census.quads, p.census.cubics))
            .collect();
        eprintln!("{}: {role}: {}", self.name, shown.join(", "));
        out
    }

    /// The outline `TtfSource` gives for `p`, which must exist and draw.
    fn outline(&self, role: &str, p: &Pick) -> GlyphOutline {
        let o = self
            .src
            .outline(p.id)
            .unwrap_or_else(|| panic!("{}: {role}: {:?} (glyph {}) has no outline", self.name, p.ch, p.id));
        assert!(!o.curves.is_empty(), "{}: {role}: {:?} (glyph {}) has no curves", self.name, p.ch, p.id);
        assert_eq!(
            o.curves.len(),
            p.census.expected_curves(),
            "{}: {role}: {:?} (glyph {}): curves vs source {:?}",
            self.name,
            p.ch,
            p.id,
            p.census
        );
        o
    }
}

/// Runs `f` for every supplied font. A font that cannot be read or parsed
/// fails at once; check failures are collected so every font is checked.
fn each_font(test: &str, f: impl Fn(&Font)) {
    let mut failed = Vec::new();
    for (path, data) in common::test_fonts() {
        let name = path.display().to_string();
        let face = Face::parse(&data, 0).unwrap_or_else(|e| panic!("{name}: not a usable font: {e}"));
        let mut chars = BTreeSet::new();
        for sub in face.tables().cmap.into_iter().flat_map(|c| c.subtables).filter(|s| s.is_unicode()) {
            sub.codepoints(|cp| {
                chars.extend(char::from_u32(cp));
            });
        }
        let src = TtfSource::new(face);
        let mapped = chars
            .into_iter()
            .filter_map(|ch| src.face.glyph_index(ch).map(|g| (ch, g.0 as u32)).filter(|&(_, g)| g != 0))
            .collect();
        let font = Font { name: name.clone(), src, cff: common::is_cff(&data), mapped };
        if catch_unwind(AssertUnwindSafe(|| f(&font))).is_err() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "{test} failed for {failed:?}");
}

/// Within the existing thresholds: inside [-0.5, 1.5] em, over half an em
/// tall, advance in (0.3, 1.5) em.
fn full_height(font: &Font, id: u32, _: &Census, r: Rect) -> bool {
    let u = font.upem();
    let [x0, y0, x1, y1] = [r.x_min, r.y_min, r.x_max, r.y_max].map(|v| v as f32 / u);
    let adv = font.advance_em(id);
    x0 >= -0.5 && x1 <= 1.5 && y0 >= -0.5 && y1 <= 1.5 && y1 > 0.5 && adv > 0.3 && adv < 1.5
}

#[test]
fn space_and_missing_glyphs_have_no_outline() {
    each_font("space_and_missing_glyphs_have_no_outline", |font| {
        let name = &font.name;
        let space = font.gid(' ').unwrap_or_else(|| panic!("{name}: space is not mapped"));
        assert!(font.src.outline(space).is_none(), "{name}");
        assert!(font.src.outline(font.src.face.number_of_glyphs() as u32 + 10).is_none(), "{name}");
        // ids beyond u16 can't exist in a font
        assert!(font.src.outline(70_000).is_none(), "{name}");
    });
}

/// `H` where mapped, otherwise the first full-height glyph in cmap order.
#[test]
fn coordinates_are_in_em_units() {
    each_font("coordinates_are_in_em_units", |font| {
        let role = "full-height";
        let name = &font.name;
        for p in font.pick(role, "H", 1, full_height) {
            let o = font.outline(role, &p);
            let ch = p.ch;
            let [x0, y0, x1, y1] = o.bounds;
            assert!(x0 >= -0.5 && x1 <= 1.5 && y0 >= -0.5 && y1 <= 1.5, "{name} {ch:?}: {:?}", o.bounds);
            assert!(y1 > 0.5, "{name} {ch:?}: should be over half an em tall");
            assert!(o.advance > 0.3 && o.advance < 1.5, "{name} {ch:?}: advance {}", o.advance);
            // normalised exactly as the face's units say
            let u = font.upem();
            let want = [p.rect.x_min, p.rect.y_min, p.rect.x_max, p.rect.y_max].map(|v| v as f32 * (1.0 / u));
            assert_eq!(o.bounds, want, "{name} {ch:?}: bounds vs face units");
            let units = font.src.face.glyph_hor_advance(GlyphId(p.id as u16));
            let units = units.unwrap_or_else(|| panic!("{name} {ch:?}: no advance in the face"));
            assert_eq!(o.advance, units as f32 * (1.0 / u), "{name} {ch:?}: advance vs face units");
        }
    });
}

const SAMPLES: &str = "AgQ@&8%";
const SAMPLE_COUNT: usize = 7;

#[test]
fn every_curve_lies_within_glyph_bounds() {
    each_font("every_curve_lies_within_glyph_bounds", |font| {
        let role = "bounds";
        let name = &font.name;
        for p in font.pick(role, SAMPLES, SAMPLE_COUNT, |_, _, _, _| true) {
            let o = font.outline(role, &p);
            let ch = p.ch;
            let [x0, y0, x1, y1] = o.bounds;
            for c in &o.curves {
                for [x, y] in c.points {
                    assert!(x >= x0 - 0.01 && x <= x1 + 0.01 && y >= y0 - 0.01 && y <= y1 + 0.01, "{name} {ch:?}");
                }
            }
        }
    });
}

/// Contours are closed chains: each curve starts where the previous one ended,
/// and each contour ends where it started. Regression for the closing edge and
/// for the cubic split, whose two halves must join exactly.
#[test]
fn contours_are_closed_connected_chains() {
    each_font("contours_are_closed_connected_chains", |font| {
        let role = "chains";
        let name = &font.name;
        for p in font.pick(role, SAMPLES, SAMPLE_COUNT, |_, _, _, _| true) {
            let o = font.outline(role, &p);
            let ch = p.ch;
            let mut contour_start = o.curves[0].points[0];
            let mut contours = 1;
            for w in o.curves.windows(2) {
                let (end, next) = (w[0].points[2], w[1].points[0]);
                if end != next {
                    assert_eq!(end, contour_start, "{name} {ch:?}: contour left open");
                    contour_start = next;
                    contours += 1;
                }
            }
            assert_eq!(o.curves.last().unwrap().points[2], contour_start, "{name} {ch:?}");
            // a contour may start where the last one ended, so never more than the source
            assert!(contours <= p.census.contours, "{name} {ch:?}: {contours} contours, source has {}", p.census.contours);
        }
    });
}

/// Regression: cubic outlines (CFF fonts) are turned into quadratics, two per
/// cubic, so a CFF glyph has an even number of curved segments per cubic.
/// `O` where mapped, otherwise the first glyph with at least four source
/// cubics. TrueType fonts have no cubics and are exempt.
#[test]
fn cff_cubics_become_pairs_of_quadratics() {
    each_font("cff_cubics_become_pairs_of_quadratics", |font| {
        if !font.cff {
            return;
        }
        let role = "cubic-rich";
        let name = &font.name;
        for p in font.pick(role, "O", 1, |_, _, c, _| c.cubics >= 4) {
            let o = font.outline(role, &p);
            let ch = p.ch;
            let curved = o.curves.iter().filter(|c| c.points[1] != c.points[2]).count();
            assert!(curved >= 8 && curved % 2 == 0, "{name} {ch:?}: {curved} curved segments");
            assert_eq!(curved, 2 * p.census.cubics + p.census.quads, "{name} {ch:?}: two quadratics per source cubic");
        }
    });
}

/// Lines are stored as `[p1, p2, p2]`, the encoding the Slug README recommends.
/// `H` where mapped, otherwise the first glyph with at least eight source lines.
#[test]
fn straight_segments_repeat_their_end_point() {
    each_font("straight_segments_repeat_their_end_point", |font| {
        let role = "line-rich";
        let name = &font.name;
        for p in font.pick(role, "H", 1, |_, _, c, _| c.lines >= 8) {
            let o = font.outline(role, &p);
            let ch = p.ch;
            let lines = o.curves.iter().filter(|c| c.points[1] == c.points[2]).count();
            assert!(lines >= 8, "{name} {ch:?}: should be mostly straight lines, got {lines}");
            assert!(lines >= p.census.lines + p.census.closing, "{name} {ch:?}: {lines} lines, source {:?}", p.census);
        }
    });
}
