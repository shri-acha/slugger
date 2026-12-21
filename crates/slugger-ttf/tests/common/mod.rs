//! Fixtures shared by the slugger-ttf integration tests. Set `SLUGGER_TEST_FONT`
//! to one or more font paths separated by `:`; otherwise a few common system
//! fonts are tried. Tests print a note and pass when no font is found.
#![allow(dead_code)]

use std::path::PathBuf;

const CANDIDATES: &[&str] = &[
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/opentype/inter/InterDisplay-MediumItalic.otf",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "C:\\Windows\\Fonts\\arial.ttf",
];

pub fn test_fonts() -> Vec<(PathBuf, Vec<u8>)> {
    let paths: Vec<PathBuf> = match std::env::var("SLUGGER_TEST_FONT") {
        Ok(v) => v.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect(),
        Err(_) => CANDIDATES.iter().map(PathBuf::from).filter(|p| p.exists()).collect(),
    };
    if paths.is_empty() {
        eprintln!("no test font found; set SLUGGER_TEST_FONT to run real-font checks");
    }
    // a font named explicitly must be readable: never skip it
    paths
        .into_iter()
        .map(|p| {
            let d = std::fs::read(&p).unwrap_or_else(|e| panic!("{}: cannot read font: {e}", p.display()));
            (p, d)
        })
        .collect()
}

/// True if the font stores cubic curves (CFF / OpenType), false for TrueType quadratics.
pub fn is_cff(data: &[u8]) -> bool {
    data.starts_with(b"OTTO")
}
