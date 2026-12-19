//! Ground truth for coverage: the nonzero winding number of a point, computed
//! straight from the curves in f64, independent of packing and of Slug.

use slugger_core::Curve;

fn eval(c: &Curve, t: f64) -> [f64; 2] {
    let [p1, p2, p3] = c.points.map(|p| p.map(f64::from));
    let u = 1.0 - t;
    [0, 1].map(|i| u * u * p1[i] + 2.0 * t * u * p2[i] + t * t * p3[i])
}

/// Winding number of `p` (rays cast towards +x).
pub fn winding(curves: &[Curve], p: [f32; 2]) -> i32 {
    let (px, py) = (p[0] as f64, p[1] as f64);
    let mut w = 0;
    for c in curves {
        let [y1, y2, y3] = c.points.map(|q| q[1] as f64);
        let (a, b, cc) = (y1 - 2.0 * y2 + y3, y1 - y2, y1 - py);
        let mut ts = Vec::new();
        if a.abs() < 1e-12 {
            if b.abs() > 1e-12 {
                ts.push(cc / (2.0 * b));
            }
        } else {
            let d = b * b - a * cc;
            if d >= 0.0 {
                let s = d.sqrt();
                ts.push((b - s) / a);
                ts.push((b + s) / a);
            }
        }
        for t in ts {
            let dy = 2.0 * (a * t - b);
            if (0.0..1.0).contains(&t) && dy != 0.0 && eval(c, t)[0] > px {
                w += if dy > 0.0 { 1 } else { -1 };
            }
        }
    }
    w
}

/// Approximate distance from `p` to the nearest curve.
pub fn distance(curves: &[Curve], p: [f32; 2]) -> f32 {
    let mut best = f64::INFINITY;
    for c in curves {
        for i in 0..=32 {
            let q = eval(c, i as f64 / 32.0);
            best = best.min((q[0] - p[0] as f64).hypot(q[1] - p[1] as f64));
        }
    }
    best as f32
}
