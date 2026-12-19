//! Outlines read from real fonts through `TtfSource`.

mod common;

use slugger_core::OutlineSource;
use slugger_ttf::{TtfSource, ttf_parser::Face};

fn each_font(mut f: impl FnMut(&str, &TtfSource, bool)) {
    for (path, data) in common::test_fonts() {
        let src = TtfSource::new(Face::parse(&data, 0).unwrap());
        f(&path.display().to_string(), &src, common::is_cff(&data));
    }
}

fn gid(src: &TtfSource, ch: char) -> u32 {
    src.face.glyph_index(ch).unwrap().0 as u32
}

#[test]
fn space_and_missing_glyphs_have_no_outline() {
    each_font(|name, src, _| {
        assert!(src.outline(gid(src, ' ')).is_none(), "{name}");
        assert!(src.outline(src.face.number_of_glyphs() as u32 + 10).is_none(), "{name}");
        // ids beyond u16 can't exist in a font
        assert!(src.outline(70_000).is_none(), "{name}");
    });
}

#[test]
fn coordinates_are_in_em_units() {
    each_font(|name, src, _| {
        let o = src.outline(gid(src, 'H')).unwrap();
        let [x0, y0, x1, y1] = o.bounds;
        assert!(x0 >= -0.5 && x1 <= 1.5 && y0 >= -0.5 && y1 <= 1.5, "{name}: {:?}", o.bounds);
        assert!(y1 > 0.5, "{name}: capital H should be over half an em tall");
        assert!(o.advance > 0.3 && o.advance < 1.5, "{name}: advance {}", o.advance);
    });
}

#[test]
fn every_curve_lies_within_glyph_bounds() {
    each_font(|name, src, _| {
        for ch in "AgQ@&8%".chars() {
            let o = src.outline(gid(src, ch)).unwrap();
            let [x0, y0, x1, y1] = o.bounds;
            for c in &o.curves {
                for [x, y] in c.points {
                    assert!(x >= x0 - 0.01 && x <= x1 + 0.01 && y >= y0 - 0.01 && y <= y1 + 0.01, "{name} '{ch}'");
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
    each_font(|name, src, _| {
        for ch in "AgQ@&8%".chars() {
            let o = src.outline(gid(src, ch)).unwrap();
            let mut contour_start = o.curves[0].points[0];
            for w in o.curves.windows(2) {
                let (end, next) = (w[0].points[2], w[1].points[0]);
                if end != next {
                    assert_eq!(end, contour_start, "{name} '{ch}': contour left open");
                    contour_start = next;
                }
            }
            assert_eq!(o.curves.last().unwrap().points[2], contour_start, "{name} '{ch}'");
        }
    });
}

/// Regression: cubic outlines (CFF fonts) are turned into quadratics, two per
/// cubic, so a CFF glyph has an even number of curved segments per cubic.
#[test]
fn cff_cubics_become_pairs_of_quadratics() {
    each_font(|name, src, cff| {
        if !cff {
            return;
        }
        let o = src.outline(gid(src, 'O')).unwrap();
        let curved = o.curves.iter().filter(|c| c.points[1] != c.points[2]).count();
        assert!(curved >= 8 && curved % 2 == 0, "{name}: {curved} curved segments");
    });
}

/// Lines are stored as `[p1, p2, p2]`, the encoding the Slug README recommends.
#[test]
fn straight_segments_repeat_their_end_point() {
    each_font(|name, src, _| {
        let o = src.outline(gid(src, 'H')).unwrap();
        let lines = o.curves.iter().filter(|c| c.points[1] == c.points[2]).count();
        assert!(lines >= 8, "{name}: H should be mostly straight lines, got {lines}");
    });
}
