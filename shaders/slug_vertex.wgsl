// ===================================================
// WGSL port of the reference vertex shader for the Slug algorithm.
//
// Original HLSL: SlugVertexShader.hlsl from https://github.com/EricLengyel/Slug
// (commit e8c5f6dfdf04c7d855cd4a6d00325a96e72e701d).
// Slug shader code Copyright 2017 by Eric Lengyel.
// SPDX-License-Identifier: MIT OR Apache-2.0
//
// The Slug repository asks that software distributing this code give credit
// to Eric Lengyel. See shaders/README.md for the full notice.
// ===================================================


// The per-vertex input data consists of 5 attributes all having 4 floating-point components:
//
// 0 - pos
// 1 - tex
// 2 - jac
// 3 - bnd
// 4 - col

// pos.xy = object-space vertex coordinates.
// pos.zw = object-space normal vector.

// tex.xy = em-space sample coordinates.

// tex.z = location of glyph data in band texture (interpreted as integer):

// | 31                         24 | 23                         16 | 15                          8 | 7                           0 |
// +---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+
// |           y coordinate of glyph data in band texture          |           x coordinate of glyph data in band texture          |
// +---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+

// tex.w = max band indexes and flags (interpreted as integer):

// | 31                         24 | 23                         16 | 15                          8 | 7                           0 |
// +---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+
// | 0   0   0 | E | 0   0   0   0 |           band max y          | 0   0   0   0   0   0   0   0 |           band max x          |
// +---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+---+

// jac = inverse Jacobian matrix entries (00, 01, 10, 11).
// bnd = (band scale x, band scale y, band offset x, band offset y).
// col = vertex color (red, green, blue, alpha).


struct SlugUnpacked
{
	vbnd: vec4<f32>,
	vgly: vec4<i32>,
}

fn SlugUnpack(tex: vec4<f32>, bnd: vec4<f32>) -> SlugUnpacked
{
	let g = bitcast<vec2<u32>>(tex.zw);
	var result: SlugUnpacked;
	result.vgly = vec4<i32>(i32(g.x & 0xFFFFu), i32(g.x >> 16u), i32(g.y & 0xFFFFu), i32(g.y >> 16u));
	result.vbnd = bnd;
	return result;
}

// HLSL returns the em-space sample position and writes the dilated object-space
// position to an out parameter. WGSL has no out parameters, so both are returned.

struct SlugDilated
{
	texcoord: vec2<f32>,		// New em-space sample position.
	vpos: vec2<f32>,			// Dilated object-space vertex position.
}

fn SlugDilate(pos: vec4<f32>, tex: vec4<f32>, jac: vec4<f32>, m0: vec4<f32>, m1: vec4<f32>, m3: vec4<f32>, dim: vec2<f32>) -> SlugDilated
{
	let n = normalize(pos.zw);
	let s = dot(m3.xy, pos.xy) + m3.w;
	let t = dot(m3.xy, n);

	let u = (s * dot(m0.xy, n) - t * (dot(m0.xy, pos.xy) + m0.w)) * dim.x;
	let v = (s * dot(m1.xy, n) - t * (dot(m1.xy, pos.xy) + m1.w)) * dim.y;

	let s2 = s * s;
	let st = s * t;
	let uv = u * u + v * v;
	let d = pos.zw * (s2 * (st + sqrt(uv)) / (uv - st * st));

	var result: SlugDilated;
	result.vpos = pos.xy + d;
	result.texcoord = vec2<f32>(tex.x + dot(d, jac.xy), tex.y + dot(d, jac.zw));
	return result;
}

// Equivalent of the HLSL cbuffer ParamStruct : register(b0).

struct ParamStruct
{
	slug_matrix: array<vec4<f32>, 4>,	// The four rows of the MVP matrix.
	slug_viewport: vec4<f32>,			// The viewport dimensions, in pixels.
}

@group(0) @binding(0) var<uniform> params: ParamStruct;

struct VertexInput
{
	@location(0) pos: vec4<f32>,
	@location(1) tex: vec4<f32>,
	@location(2) jac: vec4<f32>,
	@location(3) bnd: vec4<f32>,
	@location(4) col: vec4<f32>,
}

struct VertexStruct
{
	@builtin(position) position: vec4<f32>,					// Clip-space vertex position.
	@location(0) color: vec4<f32>,							// Vertex color.
	@location(1) texcoord: vec2<f32>,						// Em-space sample coordinates.
	@location(2) @interpolate(flat) banding: vec4<f32>,		// Band scale and offset, constant over glyph.
	@location(3) @interpolate(flat) glyph: vec4<i32>,		// (glyph data x coord, glyph data y coord, band max x, band max y and flags), constant over glyph.
}

@vertex
fn vs_main(attrib: VertexInput) -> VertexStruct
{
	var vresult: VertexStruct;
	let m = params.slug_matrix;

	// Apply dynamic dilation to vertex position. Returns new em-space sample position.

	let dilated = SlugDilate(attrib.pos, attrib.tex, attrib.jac, m[0], m[1], m[3], params.slug_viewport.xy);
	let p = dilated.vpos;
	vresult.texcoord = dilated.texcoord;

	// Apply MVP matrix to dilated vertex position.

	vresult.position.x = p.x * m[0].x + p.y * m[0].y + m[0].w;
	vresult.position.y = p.x * m[1].x + p.y * m[1].y + m[1].w;
	vresult.position.z = p.x * m[2].x + p.y * m[2].y + m[2].w;
	vresult.position.w = p.x * m[3].x + p.y * m[3].y + m[3].w;

	// Unpack or pass through remaining vertex data.

	let unpacked = SlugUnpack(attrib.tex, attrib.bnd);
	vresult.banding = unpacked.vbnd;
	vresult.glyph = unpacked.vgly;
	vresult.color = attrib.col;
	return vresult;
}
