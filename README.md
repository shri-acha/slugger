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
source does not have. The second round of lookups is all cache hits. Glyph 3
is an empty outline: it keeps its advance and draws nothing. Every step
asserts what it prints, so the example exits non-zero if anything is wrong.

## Limits

- Output is texel data only (`Rgba16Float` curves, `Rg16Uint` bands, 4096
  texels wide). Uploading it and drawing quads is up to your renderer; the
  WGSL shaders that read it are in `shaders/`.
- Curves are stored as `f16`, and each texture is at most 65536 rows.
  A glyph whose band data does not fit the 16-bit offsets fails with
  `PackError::TooLarge`.
- Fill is nonzero winding. Outlines are quadratic Béziers in em units;
  `slugger-ttf` splits cubic (CFF) curves into quadratics.
- `Packer::sync` matches glyphs by key and serial. It cannot see in-place
  edits of an atlas's public fields that keep a glyph's serial. Re-insert
  such glyphs, start a new `Packer`, or use `TrackedAtlas` with
  `Packer::sync_tracked` (see the `Packer` docs).
- Handles are only valid while their key stays cached; eviction reuses slots.

## Tests

```sh
cargo test --workspace
cargo test --workspace --release
```

Real-font tests read the fonts listed in `SLUGGER_TEST_FONT` (paths
separated by `:`), or a few common system fonts. With no font they print a
note and pass. A font that lacks some of the ASCII samples is topped up with
other glyphs it maps, so script fonts work too:

```sh
SLUGGER_TEST_FONT=/path/to/NotoSansDevanagari.ttf:/path/to/NotoSansTifinaghSIL-Regular.otf \
  cargo test -p slugger-slug --test render
```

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
