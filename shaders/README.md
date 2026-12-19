# Slug shaders (WGSL)

WGSL ports of the two reference shaders for the Slug font rendering algorithm
by Eric Lengyel:

- `slug_vertex.wgsl`: port of `SlugVertexShader.hlsl` (dynamic dilation, MVP transform, glyph data unpacking).
- `slug_fragment.wgsl`: port of `SlugPixelShader.hlsl` (per-pixel coverage from the curve and band textures).

Source: https://github.com/EricLengyel/Slug, commit `e8c5f6dfdf04c7d855cd4a6d00325a96e72e701d`.
Paper: https://jcgt.org/published/0006/02/02/

## Credit and licence

Slug shader code Copyright 2017 by Eric Lengyel.

The Slug repository is dual-licensed under either the MIT License or the Apache
License, Version 2.0, at your option; the pixel shader file itself states the
MIT License. These ports are distributed under the MIT License; its text is in
`LICENSE-SLUG-MIT`. The Slug README also says that the code may be used freely
by anyone for any purpose, that the patent has been dedicated to the public
domain, and that software distributing the code in any way is required to give
credit.

## Data layout

Unchanged from the reference shaders:

- Curve texture: `Rgba16Float`, 4096 texels wide. Each quadratic Bézier takes
  two consecutive texels: (p1.x, p1.y, p2.x, p2.y) then (p3.x, p3.y, -, -).
  Connected curves share the texel at their common endpoint.
- Band texture: `Rg16Uint`, 4096 texels wide. Per glyph: one header texel per
  horizontal band, then one per vertical band, each (curve count, offset to
  curve list); curve lists hold (x, y) curve-texture locations, sorted by
  descending max x (horizontal bands) or max y (vertical bands).
- Vertex input: five `Float32x4` attributes at locations 0 to 4
  (pos, tex, jac, bnd, col), packed as described at the top of `slug_vertex.wgsl`.

## Bindings

| Group | Binding | Stage    | Resource                         | HLSL register |
|-------|---------|----------|----------------------------------|---------------|
| 0     | 0       | vertex   | uniform `ParamStruct` (80 bytes) | `b0`          |
| 0     | 1       | fragment | `texture_2d<f32>` curve texture  | `t0`          |
| 0     | 2       | fragment | `texture_2d<u32>` band texture   | `t1`          |

Both textures are read with `textureLoad`, so no sampler is needed.

## Differences from the HLSL

- The `SLUG_EVENODD` and `SLUG_WEIGHT` preprocessor defines are pipeline-overridable
  constants (`override`) in `slug_fragment.wgsl`, both `false` by default.
- Entry points are `vs_main` and `fs_main` instead of `main`.
- HLSL `out` parameters are returned as small structs.
- `SolveHorizPoly` and `SolveVertPoly` take each reciprocal only in the branch
  that uses it, so no division by zero is evaluated. Results are the same.
- `nointerpolation` is `@interpolate(flat)`.

## Validating

```sh
cargo install naga-cli
naga shaders/slug_vertex.wgsl
naga shaders/slug_fragment.wgsl
```
