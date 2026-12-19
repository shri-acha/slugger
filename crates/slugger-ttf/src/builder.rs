use ttf_parser::OutlineBuilder;

use slugger_core::Curve;

/// Collects a glyph outline as quadratic Bézier curves in em units.
///
/// Lines are stored as `{p1, p2, p2}` (the encoding the Slug README recommends).
/// Cubic curves are split once at t = 0.5 and each half is approximated by one
/// quadratic.
pub(crate) struct Bob {
    /// multiplier from font units to em units (`1 / units_per_em`)
    scale: f32,
    start: [f32; 2],
    current: [f32; 2],
    pub curves: Vec<Curve>,
}

impl Bob {
    pub fn new(units_per_em: u16) -> Self {
        Self {
            scale: 1.0 / units_per_em as f32,
            start: [0.0; 2],
            current: [0.0; 2],
            curves: Vec::new(),
        }
    }

    fn em(&self, x: f32, y: f32) -> [f32; 2] {
        [x * self.scale, y * self.scale]
    }

    fn push(&mut self, p1: [f32; 2], p2: [f32; 2], p3: [f32; 2]) {
        self.curves.push(Curve { points: [p1, p2, p3] });
        self.current = p3;
    }
}

fn lerp(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Approximates a cubic with one quadratic whose control point is
/// (3(c1 + c2) - p0 - p3) / 4.
fn cubic_to_quad(p0: [f32; 2], c1: [f32; 2], c2: [f32; 2], p3: [f32; 2]) -> [f32; 2] {
    [
        (3.0 * (c1[0] + c2[0]) - p0[0] - p3[0]) / 4.0,
        (3.0 * (c1[1] + c2[1]) - p0[1] - p3[1]) / 4.0,
    ]
}

impl OutlineBuilder for Bob {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.em(x, y);
        self.start = p;
        self.current = p;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.em(x, y);
        self.push(self.current, p, p);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let c = self.em(x1, y1);
        let p = self.em(x, y);
        self.push(self.current, c, p);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let p0 = self.current;
        let c1 = self.em(x1, y1);
        let c2 = self.em(x2, y2);
        let p3 = self.em(x, y);

        // de Casteljau split at t = 0.5
        let ab = lerp(p0, c1, 0.5);
        let bc = lerp(c1, c2, 0.5);
        let cd = lerp(c2, p3, 0.5);
        let abc = lerp(ab, bc, 0.5);
        let bcd = lerp(bc, cd, 0.5);
        let mid = lerp(abc, bcd, 0.5);

        self.push(p0, cubic_to_quad(p0, ab, abc, mid), mid);
        self.push(mid, cubic_to_quad(mid, bcd, cd, p3), p3);
    }

    fn close(&mut self) {
        if self.current != self.start {
            let s = self.start;
            self.push(self.current, s, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_becomes_four_line_curves() {
        let mut b = Bob::new(1000);
        b.move_to(0.0, 0.0);
        b.line_to(1000.0, 0.0);
        b.line_to(1000.0, 1000.0);
        b.line_to(0.0, 1000.0);
        b.close(); // adds the closing edge back to (0, 0)

        assert_eq!(b.curves.len(), 4);
        assert_eq!(b.curves[0].points, [[0.0, 0.0], [1.0, 0.0], [1.0, 0.0]]);
        assert_eq!(b.curves[3].points, [[0.0, 1.0], [0.0, 0.0], [0.0, 0.0]]);
    }

    #[test]
    fn close_skips_edge_when_already_at_start() {
        let mut b = Bob::new(1000);
        b.move_to(0.0, 0.0);
        b.quad_to(500.0, 1000.0, 1000.0, 0.0);
        b.line_to(0.0, 0.0);
        b.close();
        assert_eq!(b.curves.len(), 2);
    }

    #[test]
    fn cubic_splits_into_two_connected_quads() {
        let mut b = Bob::new(1);
        b.move_to(0.0, 0.0);
        b.curve_to(0.0, 1.0, 1.0, 1.0, 1.0, 0.0);

        assert_eq!(b.curves.len(), 2);
        let (q0, q1) = (&b.curves[0], &b.curves[1]);
        assert_eq!(q0.points[0], [0.0, 0.0]);
        assert_eq!(q0.points[2], q1.points[0]);
        assert_eq!(q0.points[2], [0.5, 0.75]); // the cubic's point at t = 0.5
        assert_eq!(q1.points[2], [1.0, 0.0]);
    }
}
