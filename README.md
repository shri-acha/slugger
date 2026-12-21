# Slugger

A Rust glyph cache utilizing the [slug algorithm](https://github.com/EricLengyel/Slug).

> **Note:** This library is currently in active development. APIs are unstable and subject to breaking changes.

## Crates

| Crate | What it does |
|-------|--------------|
| `slugger-core` | The traits and types the others meet through: `OutlineSource`, `GlyphCache`, `GlyphOutline`, `GlyphKey`. No font format, no renderer. |
| `slugger-slug` | `SluggerAtlas` (a `GlyphCache`), `TrackedAtlas`, and `Packer`/`pack`, which turn cached outlines into the curve and band texture data the Slug shaders read. |
| `slugger-ttf` | `TtfSource`, an `OutlineSource` for TrueType and OpenType fonts via `ttf-parser`. Optional: any `OutlineSource` works. |

## Using it without a font

Commands below run from the repository root.
`crates/slugger-slug/examples/custom_source.rs` implements `OutlineSource`
for a few shapes drawn in code, caches them with `get_or_load`, packs them
with a `Packer`, then evicts one and syncs again. It uses only public APIs
and no font crate.

```sh
cargo run -p slugger-slug --example custom_source
```

It prints each glyph's curve count and advance, then the texture sizes and
where each glyph landed, and ends with `ok`:

```text
glyph 0: 4 curves, advance 1.1
glyph 1: 3 curves, advance 1.1
glyph 2: 8 curves, advance 1.1
glyph 3: 0 curves, advance 1.1
cached 4 glyphs with 5 source loads
packed 4 glyphs: curve texture 4096x1, band texture 4096x1, rows to upload [0] / [0]
  ...
after evicting glyph 1: 3 glyphs packed
ok
```

The five source loads are the four glyphs plus one lookup of a glyph the
source does not have; the second round of lookups is all cache hits. The
example asserts the load count, that the unknown glyph is not cached, the
texture byte sizes, that the evicted glyph is gone and that a sync with no
change reports nothing to upload. It does not assert the other printed
values, and it does not render.

Glyph 3 is a custom *empty outline with an advance*: it is cached, takes no
curves, keeps its advance and draws nothing. `TtfSource` is different: for a
glyph with no outline, such as a space, it returns `None`, so `get_or_load`
caches nothing and the advance has to come from the font itself.

## Limits

- **Output is texel data only.** Both textures are 4096 texels wide:
  curves are `Rgba16Float` (`f16` values), bands `Rg16Uint`. Uploading them
  and drawing quads is up to your renderer. The WGSL shaders that read them
  are `shaders/slug_vertex.wgsl` and `shaders/slug_fragment.wgsl` in this
  repository; they are not part of any crate package.
- **Bands.** A glyph gets one band per curve, at most eight per axis.
  Each band's curve list must fit in one 4096-texel row, so a list of more
  than 4096 curves fails. List offsets are 16-bit and relative to the
  start of the glyph's band data, so every list must start within 65536
  texels of it.
- **Rows.** Texture locations carry 16-bit row coordinates, so row indices
  0 to 65535 are addressable. That is not an allocation cap: rows are
  allocated before a glyph's location is checked, and a failed glyph's rows
  are freed again. Whether a GPU accepts a texture that tall depends on the
  device.
- Going past the band or row limits makes `Packer::sync`,
  `Packer::sync_tracked` or `pack` fail with `PackError::TooLarge`.
- **Fill rule.** The shaders use nonzero winding by default. Even-odd fill
  needs the `SLUG_EVENODD` pipeline override in `shaders/slug_fragment.wgsl`
  and the E flag (bit 28) set in each glyph's `tex.w`.
  `PackedGlyph::tex_zw_bits` leaves that flag clear.
- **Curves.** Outlines are quadratic Béziers in em units. `slugger-ttf`
  approximates each cubic (CFF) curve by two quadratics, splitting it at its
  midpoint, so CFF glyphs are close to the font's shapes rather than exact.
- **Raw `Packer::sync`** matches glyphs by key and serial. It cannot see
  in-place edits of an atlas's public fields that keep a glyph's serial, nor
  a switch to another atlas with the same keys and serials. After either,
  re-insert the changed glyphs, or start a new `Packer` and upload its
  textures in full, or keep the atlas in a `TrackedAtlas` and use
  `Packer::sync_tracked`, which repacks everything when it cannot prove
  nothing changed (see the `Packer` docs).
- Handles are only valid while their key stays cached; eviction reuses slots.

## Tests

```sh
cargo test --workspace
cargo test --workspace --release
```

Real-font tests read the fonts listed in `SLUGGER_TEST_FONT` (paths
separated by `:`). If it is unset they look for a few common system font
paths and, when none exists, print a note and pass. A font named in
`SLUGGER_TEST_FONT` is never skipped: an unreadable or unparsable file fails
the tests.

Each test uses its original sample characters where a font maps them and
picks replacements from that font's own Unicode map otherwise, so script
fonts can be checked too. A supplied font must provide:

- `slugger-slug` render tests: ten distinct drawn glyphs, made of the ASCII
  samples it maps and other mapped glyphs at least a quarter em in each
  direction;
- `slugger-ttf` outline tests: a mapped space; `H` or another glyph over
  half an em tall with an advance between 0.3 and 1.5 em; `H` or a glyph
  with at least eight straight source segments; seven distinct drawn glyphs with a positive
  advance; and, for CFF fonts, `O` or a glyph with at least four cubics.

A font that lacks these fails with the font, the test's role and the glyphs
found. Other fonts are not guaranteed to pass. The fonts this was checked
with are DejaVu Sans, Noto Sans Devanagari and Noto Sans Tifinagh SIL. To
run all three in one release build:

```sh
SLUGGER_TEST_FONT=/path/to/DejaVuSans.ttf:/path/to/NotoSansDevanagari.ttf:/path/to/NotoSansTifinaghSIL-Regular.otf \
  cargo test --workspace --release -- --nocapture
```

With `--nocapture`, the outline tests print the glyphs chosen for each font
(`*` marks a replacement) with their source line, quadratic and cubic
counts, and the render test prints its glyphs and pixel counts.

## Credits

The shaders in `shaders/` are WGSL ports of Eric Lengyel's reference Slug
shaders (https://github.com/EricLengyel/Slug). Slug shader code Copyright 2017
by Eric Lengyel, distributed under the MIT License; see `shaders/README.md`
and `shaders/LICENSE-SLUG-MIT`. The CPU port of the pixel shader used by the
`slugger-slug` tests carries the same notice, in
`crates/slugger-slug/LICENSE-SLUG-MIT`.

## License

The Rust crates are licensed under either of

- Apache License, Version 2.0 (`LICENSE-APACHE` in each crate)
- MIT License (`LICENSE-MIT` in each crate)

at your option. The shader files keep their own terms, described above.

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in the work by you, as defined in the Apache-2.0
license, shall be dual licensed as above, without any additional terms or
conditions.
