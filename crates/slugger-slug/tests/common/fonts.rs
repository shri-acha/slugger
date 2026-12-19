//! Real fonts for tests that want them. Set `SLUGGER_TEST_FONT` to one or more
//! font paths separated by `:`; otherwise a few common system fonts are tried.
//! Tests that need a font print a note and pass when none is found.

use std::path::PathBuf;

const CANDIDATES: &[&str] = &[
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/opentype/inter/InterDisplay-MediumItalic.otf",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "C:\\Windows\\Fonts\\arial.ttf",
];

pub fn test_fonts() -> Vec<PathBuf> {
    let fonts: Vec<PathBuf> = match std::env::var("SLUGGER_TEST_FONT") {
        Ok(v) => v.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect(),
        Err(_) => CANDIDATES.iter().map(PathBuf::from).filter(|p| p.exists()).collect(),
    };
    if fonts.is_empty() {
        eprintln!("no test font found; set SLUGGER_TEST_FONT to run real-font checks");
    }
    fonts
}
