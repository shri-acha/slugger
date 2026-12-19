// ===================================================
// WGSL port of the reference pixel shader for the Slug algorithm.
//
// Original HLSL: SlugPixelShader.hlsl from https://github.com/EricLengyel/Slug
// (commit e8c5f6dfdf04c7d855cd4a6d00325a96e72e701d).
// Slug shader code Copyright 2017 by Eric Lengyel.
// The original file is made available under the MIT License
// (the Slug repository as a whole is dual-licensed MIT OR Apache-2.0).
//
// The Slug repository asks that software distributing this code give credit
// to Eric Lengyel. See shaders/README.md for the full notice.
// ===================================================


// The curve and band textures use a fixed width of 4096 texels.

const kLogBandTextureWidth: u32 = 12u;

// The HLSL version selects these with preprocessor defines. WGSL has no
// preprocessor, so they are pipeline-overridable constants instead. Set them
// when creating the render pipeline; both default to off, as in the HLSL.

override SLUG_EVENODD: bool = false;	// Check the E flag in tex.w and allow the even-odd fill rule.
override SLUG_WEIGHT: bool = false;		// Take a square root of coverage to boost optical weight.


fn CalcRootCode(y1: f32, y2: f32, y3: f32) -> u32
{
	// Calculate the root eligibility code for a sample-relative quadratic Bézier curve.
	// Extract the signs of the y coordinates of the three control points.

	let i1 = bitcast<u32>(y1) >> 31u;
	let i2 = bitcast<u32>(y2) >> 30u;
	let i3 = bitcast<u32>(y3) >> 29u;

	var shift = (i2 & 2u) | (i1 & ~2u);
	shift = (i3 & 4u) | (shift & ~4u);

	// Eligibility is returned in bits 0 and 8.

	return ((0x2E74u >> shift) & 0x0101u);
}

fn SolveHorizPoly(p12: vec4<f32>, p3: vec2<f32>) -> vec2<f32>
{
	// Solve for the values of t where the curve crosses y = 0.
	// The quadratic polynomial in t is given by
	//
	//     a t^2 - 2b t + c,
	//
	// where a = p1.y - 2 p2.y + p3.y, b = p1.y - p2.y, and c = p1.y.
	// The discriminant b^2 - ac is clamped to zero, and imaginary
	// roots are treated as a double root at the global minimum
	// where t = b / a.

	let a = p12.xy - p12.zw * 2.0 + p3;
	let b = p12.xy - p12.zw;

	var t1: f32;
	var t2: f32;

	// If the polynomial is nearly linear, then solve -2b t + c = 0.
	// (The HLSL computes both branches and overwrites; here the reciprocals are
	// taken only in the branch that uses them, so no division by zero happens.
	// The results are the same.)

	if (abs(a.y) < 1.0 / 65536.0)
	{
		let rb = 0.5 / b.y;
		t1 = p12.y * rb;
		t2 = t1;
	}
	else
	{
		let ra = 1.0 / a.y;
		let d = sqrt(max(b.y * b.y - a.y * p12.y, 0.0));
		t1 = (b.y - d) * ra;
		t2 = (b.y + d) * ra;
	}

	// Return the x coordinates where C(t) = 0.

	return vec2<f32>((a.x * t1 - b.x * 2.0) * t1 + p12.x, (a.x * t2 - b.x * 2.0) * t2 + p12.x);
}

fn SolveVertPoly(p12: vec4<f32>, p3: vec2<f32>) -> vec2<f32>
{
	// Solve for the values of t where the curve crosses x = 0.

	let a = p12.xy - p12.zw * 2.0 + p3;
	let b = p12.xy - p12.zw;

	var t1: f32;
	var t2: f32;

	// If the polynomial is nearly linear, then solve -2b t + c = 0.

	if (abs(a.x) < 1.0 / 65536.0)
	{
		let rb = 0.5 / b.x;
		t1 = p12.x * rb;
		t2 = t1;
	}
	else
	{
		let ra = 1.0 / a.x;
		let d = sqrt(max(b.x * b.x - a.x * p12.x, 0.0));
		t1 = (b.x - d) * ra;
		t2 = (b.x + d) * ra;
	}

	// Return the y coordinates where C(t) = 0.

	return vec2<f32>((a.y * t1 - b.y * 2.0) * t1 + p12.y, (a.y * t2 - b.y * 2.0) * t2 + p12.y);
}

fn CalcBandLoc(glyphLoc: vec2<i32>, offset: u32) -> vec2<i32>
{
	// If the offset causes the x coordinate to exceed the texture width, then wrap to the next line.

	var bandLoc = vec2<i32>(glyphLoc.x + i32(offset), glyphLoc.y);
	bandLoc.y += bandLoc.x >> kLogBandTextureWidth;
	bandLoc.x &= (1 << kLogBandTextureWidth) - 1;
	return bandLoc;
}

fn CalcCoverage(xcov: f32, ycov: f32, xwgt: f32, ywgt: f32, flags: i32) -> f32
{
	// Combine coverages from the horizontal and vertical rays using their weights.
	// Absolute values ensure that either winding direction convention works.

	var coverage = max(abs(xcov * xwgt + ycov * ywgt) / max(xwgt + ywgt, 1.0 / 65536.0), min(abs(xcov), abs(ycov)));

	// If SLUG_EVENODD is set, then check E flag in tex.w. (See vertex shader.)

	if (!SLUG_EVENODD || (flags & 0x1000) == 0)
	{
		// Using nonzero fill rule here.

		coverage = saturate(coverage);
	}
	else
	{
		// Using even-odd fill rule here.

		coverage = 1.0 - abs(1.0 - fract(coverage * 0.5) * 2.0);
	}

	// If SLUG_WEIGHT is set, then take a square root to boost optical weight.

	if (SLUG_WEIGHT)
	{
		coverage = sqrt(coverage);
	}

	return coverage;
}

// Texel load helper, matching the HLSL TexelLoad2D macro.

fn CurveLoad(loc: vec2<i32>) -> vec4<f32>
{
	return textureLoad(curveTexture, loc, 0);
}

fn BandLoad(loc: vec2<i32>) -> vec4<u32>
{
	return textureLoad(bandTexture, loc, 0);
}

fn SlugRender(renderCoord: vec2<f32>, bandTransform: vec4<f32>, glyphData: vec4<i32>) -> f32
{
	// The effective pixel dimensions of the em square are computed
	// independently for x and y directions with texcoord derivatives.

	let emsPerPixel = fwidth(renderCoord);
	let pixelsPerEm = 1.0 / emsPerPixel;

	var bandMax = glyphData.zw;
	bandMax.y &= 0x00FF;

	// Determine what bands the current pixel lies in by applying a scale and offset
	// to the render coordinates. The scales are given by bandTransform.xy, and the
	// offsets are given by bandTransform.zw. Band indexes are clamped to [0, bandMax.xy].

	let bandIndex = clamp(vec2<i32>(renderCoord * bandTransform.xy + bandTransform.zw), vec2<i32>(0, 0), bandMax);
	let glyphLoc = glyphData.xy;

	var xcov = 0.0;
	var xwgt = 0.0;

	// Fetch data for the horizontal band from the index texture. The number
	// of curves intersecting the band is in the x component, and the offset
	// to the list of locations for those curves is in the y component.

	let hbandData = BandLoad(vec2<i32>(glyphLoc.x + bandIndex.y, glyphLoc.y)).xy;
	let hbandLoc = CalcBandLoc(glyphLoc, hbandData.y);

	// Loop over all curves in the horizontal band.

	for (var curveIndex = 0; curveIndex < i32(hbandData.x); curveIndex++)
	{
		// Fetch the location of the current curve from the index texture.

		let curveLoc = vec2<i32>(BandLoad(vec2<i32>(hbandLoc.x + curveIndex, hbandLoc.y)).xy);

		// Fetch the three 2D control points for the current curve from the curve texture.
		// The first texel contains both p1 and p2 in the (x,y) and (z,w) components, respectively,
		// and the the second texel contains p3 in the (x,y) components. Subtracting the render
		// coordinates makes the curve relative to the sample position. The quadratic Bézier curve
		// C(t) is given by
		//
		//     C(t) = (1 - t)^2 p1 + 2t(1 - t) p2 + t^2 p3

		let p12 = CurveLoad(curveLoc) - vec4<f32>(renderCoord, renderCoord);
		let p3 = CurveLoad(vec2<i32>(curveLoc.x + 1, curveLoc.y)).xy - renderCoord;

		// If the largest x coordinate among all three control points falls
		// left of the current pixel, then there are no more curves in the
		// horizontal band that can influence the result, so exit the loop.
		// (The curves are sorted in descending order by max x coordinate.)

		if (max(max(p12.x, p12.z), p3.x) * pixelsPerEm.x < -0.5) { break; }

		let code = CalcRootCode(p12.y, p12.w, p3.y);
		if (code != 0u)
		{
			// At least one root makes a contribution. Calculate them and scale so
			// that the current pixel corresponds to the range [0,1].

			let r = SolveHorizPoly(p12, p3) * pixelsPerEm.x;

			// Bits in code tell which roots make a contribution.

			if ((code & 1u) != 0u)
			{
				xcov += saturate(r.x + 0.5);
				xwgt = max(xwgt, saturate(1.0 - abs(r.x) * 2.0));
			}

			if (code > 1u)
			{
				xcov -= saturate(r.y + 0.5);
				xwgt = max(xwgt, saturate(1.0 - abs(r.y) * 2.0));
			}
		}
	}

	var ycov = 0.0;
	var ywgt = 0.0;

	// Fetch data for the vertical band from the index texture. This follows
	// the data for all horizontal bands, so we have to add bandMax.y + 1.

	let vbandData = BandLoad(vec2<i32>(glyphLoc.x + bandMax.y + 1 + bandIndex.x, glyphLoc.y)).xy;
	let vbandLoc = CalcBandLoc(glyphLoc, vbandData.y);

	// Loop over all curves in the vertical band.

	for (var curveIndex = 0; curveIndex < i32(vbandData.x); curveIndex++)
	{
		let curveLoc = vec2<i32>(BandLoad(vec2<i32>(vbandLoc.x + curveIndex, vbandLoc.y)).xy);
		let p12 = CurveLoad(curveLoc) - vec4<f32>(renderCoord, renderCoord);
		let p3 = CurveLoad(vec2<i32>(curveLoc.x + 1, curveLoc.y)).xy - renderCoord;

		// If the largest y coordinate among all three control points falls
		// below the current pixel, then there are no more curves in the
		// vertical band that can influence the result, so exit the loop.
		// (The curves are sorted in descending order by max y coordinate.)

		if (max(max(p12.y, p12.w), p3.y) * pixelsPerEm.y < -0.5) { break; }

		let code = CalcRootCode(p12.x, p12.z, p3.x);
		if (code != 0u)
		{
			let r = SolveVertPoly(p12, p3) * pixelsPerEm.y;

			if ((code & 1u) != 0u)
			{
				ycov -= saturate(r.x + 0.5);
				ywgt = max(ywgt, saturate(1.0 - abs(r.x) * 2.0));
			}

			if (code > 1u)
			{
				ycov += saturate(r.y + 0.5);
				ywgt = max(ywgt, saturate(1.0 - abs(r.y) * 2.0));
			}
		}
	}

	return CalcCoverage(xcov, ycov, xwgt, ywgt, glyphData.w);
}

struct VertexStruct
{
	@builtin(position) position: vec4<f32>,					// Clip-space vertex position.
	@location(0) color: vec4<f32>,							// Vertex color.
	@location(1) texcoord: vec2<f32>,						// Em-space sample coordinates.
	@location(2) @interpolate(flat) banding: vec4<f32>,		// Band scale and offset, constant over glyph.
	@location(3) @interpolate(flat) glyph: vec4<i32>,		// (glyph data x coord, glyph data y coord, band max x, band max y and flags), constant over glyph.
}

// Equivalents of HLSL registers t0 and t1. Binding 0 of group 0 is the vertex
// shader's uniform buffer, so the textures follow it.

@group(0) @binding(1) var curveTexture: texture_2d<f32>;	// Control point texture (RGBA 16-bit float, 4096 texels wide).
@group(0) @binding(2) var bandTexture: texture_2d<u32>;		// Band data texture (RG 16-bit unsigned integer, 4096 texels wide).

@fragment
fn fs_main(vresult: VertexStruct) -> @location(0) vec4<f32>
{
	let coverage = SlugRender(vresult.texcoord, vresult.banding, vresult.glyph);
	return (vresult.color * coverage);
}
