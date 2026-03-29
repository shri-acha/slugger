// this provides the slugger atlas i.e. the data for rendering the fonts +
// additional meta data that needs for obtaining the final matrix that needs
// to be passed to the shaders.
//
// INPUT:
// 1. glyph -> curves and glyph id
// 2. curves -> bands for curves, i.e. h/v bands (later will optimize for best performance)
// 3. band for curves -> fractional intersection for each ray from pixel
//
// OUTPUT:
// the shader expects a packed structure which can be represented as list of bytes 


/// Main runtime representation of the what will be sent to the GPU 
pub struct Slugger {
    slugger_atlas: SluggerAtlas,
}

pub struct Curve {
    pub points[[f32;2];3],
}

/// A glyph entry stores the glyph data loaded from the ttf_parser
pub struct GlyphEntry {
    /// unique identifier to glyph 
    pub glyph_id: u16,
    /// width to advance to another glyph 
    pub advance_width: f32,
    /// bounding box
    /// [x_min, y_min, x_max, y_max] in normalized em units
    pub bounds: [f32; 4],
    /// index that identifies the start of the band 
    pub band_start: u32,
    /// total number of bands
    pub band_count: u16,
}

pub enum BandAxis {
    Horizontal,
    Vertical,
}

pub struct Band {

    /// a band may be vertical or horizontal on the basis of `axis` discriminator
    pub axis: BandAxis,

    /// starting terminal of the band
    pub max: f32,
    /// ending terminal of the band
    pub min: f32,

    /// index to identify the start of the `Curve` for the `Band` in `SluggerAtlas`
    pub curve_start: u32,
    /// count to identify the number of `curves` associated with the `Band` 
    pub curve_count: u16,
}

pub struct SluggerAtlas {
    /// all glyphs
    pub glyphs: Vec<GlyphEntry>,
    /// band array
    pub bands: Vec<Band>,
    ///curves
    pub curves: Vec<Curve>,
}
