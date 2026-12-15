//! The sample-level rasteriser: triangles with a depth test and edges
//! over them, both in a fixed order and with integer coverage.
//!
//! Sample space has one unit per sample and its origin at the top left of
//! the image. Triangle corners are snapped to [`SUBSAMPLE`] steps per sample
//! and stored with y pointing up, so that coverage is decided by exact
//! integer edge functions and a counter-clockwise triangle is front-facing.

/// Fixed-point steps per sample: corners are snapped to 1/256 of a sample.
pub(crate) const SUBSAMPLE: i64 = 256;

/// Half a sample in fixed-point steps: sample centres lie at odd multiples.
const HALF: i64 = SUBSAMPLE / 2;

/// The triangle index of a sample that no triangle covers.
pub(crate) const NO_TRIANGLE: u32 = u32::MAX;

/// A projected mesh vertex: fixed-point sample coordinates with y pointing
/// up, and the depth along the view direction (smaller is nearer).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vertex {
    pub(crate) x: i64,
    pub(crate) y: i64,
    pub(crate) depth: f64,
}

/// Twice the signed area of the triangle `a`, `b`, `p`: positive when `p`
/// lies to the left of `a`→`b`. Exact: snapped coordinates stay below 2²⁴,
/// so products stay below 2⁴⁹.
fn edge(a: Vertex, b: Vertex, px: i64, py: i64) -> i64 {
    (b.x - a.x) * (py - a.y) - (b.y - a.y) * (px - a.x)
}

/// Whether a sample exactly on `a`→`b` belongs to the triangle on its left:
/// the top-left rule, so that a sample on an edge shared by two triangles
/// is covered by exactly one of them.
fn owns_boundary(a: Vertex, b: Vertex) -> bool {
    let dy = b.y - a.y;
    dy < 0 || (dy == 0 && b.x < a.x)
}

/// Twice the signed area of a projected triangle; positive when it faces
/// the camera.
pub(crate) fn doubled_area([a, b, c]: [Vertex; 3]) -> i64 {
    edge(a, b, c.x, c.y)
}

/// Whether a projected triangle faces the camera, or `None` if it is so thin
/// that the rounding of its corners to the fixed-point grid may have changed
/// the sign of its area.
pub(crate) fn facing(corners: [Vertex; 3]) -> Option<bool> {
    let area = doubled_area(corners);
    (2 * area.abs() > rounding(corners)).then_some(area > 0)
}

/// Four times the most that the rounding of the corners to the grid can
/// change the area of a projected triangle.
fn rounding([a, b, c]: [Vertex; 3]) -> i64 {
    // A corner moves by at most half a step in x and y. That changes twice
    // the area by at most half the opposite side, as |dx| + |dy|, and the
    // moves of two corners together by at most half a step² for each pair.
    let side = |p: Vertex, q: Vertex| (q.x - p.x).abs() + (q.y - p.y).abs();
    side(a, b) + side(b, c) + side(c, a) + 3
}

/// Whether a triangle that faces the camera hides the mesh edge from its
/// corner `v` to `w` next to `v`. `p` and `q` are its other corners,
/// counter-clockwise from `v`.
///
/// Both start at `v`, so the triangle covers the edge there if the edge
/// leaves `v` between `p` and `q`, and it is nearer along the whole edge if
/// its plane is nearer at `w`. An edge on the outline of the triangle is
/// covered as well: a hidden edge may run exactly behind a visible one.
///
/// If the edge is so close to the outline that the rounding to the grid may
/// have put it on this side, the triangle may lie beside the edge on the
/// surface, behind a sliver. Then its plane must be nearer by more than the
/// rounding can account for.
pub(crate) fn hides_from_corner([v, p, q]: [Vertex; 3], w: Vertex) -> bool {
    // The triangles that `w` forms with the sides. Their areas are the
    // weights of `q`, `p` and `v` in the depth of the plane at `w`.
    let parts = [([v, p, w], q), ([q, v, w], p), ([p, q, w], v)];
    if doubled_area(parts[0].0) < 0 || doubled_area(parts[1].0) < 0 {
        return false;
    }
    let sum = |weight: fn([Vertex; 3]) -> i64, depth: fn(f64) -> f64| -> f64 {
        parts
            .iter()
            .map(|&(part, corner)| exact(weight(part)) * depth(corner.depth - w.depth))
            .sum()
    };
    let nearer = -sum(doubled_area, |depth| depth);
    if facing(parts[0].0).is_some() && facing(parts[1].0).is_some() {
        nearer > 0.0
    } else {
        2.0 * nearer > sum(rounding, f64::abs)
    }
}

/// `n / SUBSAMPLE`, rounded down.
fn floor_div(n: i64) -> i64 {
    n.div_euclid(SUBSAMPLE)
}

/// `n / SUBSAMPLE`, rounded up.
fn ceil_div(n: i64) -> i64 {
    -(-n).div_euclid(SUBSAMPLE)
}

/// An `i64` in sample range as `f64`; exact below 2⁵³.
#[expect(
    clippy::cast_precision_loss,
    reason = "fixed-point values stay far below 2^53"
)]
fn exact(n: i64) -> f64 {
    n as f64
}

/// Sample buffers: depth, the index of the triangle seen, colour, and
/// whether an edge is drawn.
pub(crate) struct Target {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) depth: Vec<f64>,
    pub(crate) triangle: Vec<u32>,
    pub(crate) colour: Vec<[u8; 3]>,
    pub(crate) edge: Vec<bool>,
}

impl Target {
    /// Empty buffers of `width` × `height` samples showing `background`.
    pub(crate) fn new(width: usize, height: usize, background: [u8; 3]) -> Self {
        let samples = width * height;
        Self {
            width,
            height,
            depth: vec![f64::INFINITY; samples],
            triangle: vec![NO_TRIANGLE; samples],
            colour: vec![background; samples],
            edge: vec![false; samples],
        }
    }

    /// The range of sample indices `0..count` whose centres lie in
    /// `[lo, hi]` (fixed point), as `(first, last)`.
    fn span(lo: i64, hi: i64, count: usize) -> Option<(usize, usize)> {
        let first = ceil_div(lo - HALF).max(0);
        let last = floor_div(hi - HALF).min(i64::try_from(count).ok()? - 1);
        if first > last {
            return None;
        }
        Some((usize::try_from(first).ok()?, usize::try_from(last).ok()?))
    }

    /// Rasterises front-facing triangle `index` with corners `corners`.
    ///
    /// A covered sample passes the depth test if the triangle is strictly
    /// nearer than what the sample holds, so of two triangles at the same
    /// depth the earlier one stays. `shade` gives the colour from the
    /// barycentric weights of the sample; `None` from it stops the
    /// rasterisation and is returned.
    #[expect(
        clippy::many_single_char_names,
        reason = "corners a, b, c with edge values e and weights w"
    )]
    pub(crate) fn triangle(
        &mut self,
        index: u32,
        corners: [Vertex; 3],
        mut shade: impl FnMut([f64; 3]) -> Option<[u8; 3]>,
    ) -> Option<()> {
        let area = doubled_area(corners);
        if area <= 0 {
            return Some(());
        }
        let [a, b, c] = corners;
        let height = i64::try_from(self.height).ok()?;
        let top = height * SUBSAMPLE;
        let (x_lo, x_hi) = (a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x));
        let (y_lo, y_hi) = (a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y));
        // Sample row r has its centre at y = top - (r + ½) samples.
        let Some((c0, c1)) = Self::span(x_lo, x_hi, self.width) else {
            return Some(());
        };
        let Some((r0, r1)) = Self::span(top - y_hi, top - y_lo, self.height) else {
            return Some(());
        };
        let bias = |u: Vertex, v: Vertex| i64::from(!owns_boundary(u, v));
        let biases = [bias(b, c), bias(c, a), bias(a, b)];
        let total = exact(area);
        for row in r0..=r1 {
            let py = top - i64::try_from(row).ok()? * SUBSAMPLE - HALF;
            for col in c0..=c1 {
                let px = i64::try_from(col).ok()? * SUBSAMPLE + HALF;
                let e = [edge(b, c, px, py), edge(c, a, px, py), edge(a, b, px, py)];
                if e.iter().zip(biases).any(|(&e, bias)| e < bias) {
                    continue;
                }
                let w = e.map(|e| exact(e) / total);
                let depth = w[0] * a.depth + w[1] * b.depth + w[2] * c.depth;
                let sample = row * self.width + col;
                if depth < self.depth[sample] {
                    self.colour[sample] = shade(w)?;
                    self.depth[sample] = depth;
                    self.triangle[sample] = index;
                }
            }
        }
        Some(())
    }

    /// Draws the mesh edge from vertex `ends[0]` to vertex `ends[1]` in
    /// `colour`, two samples wide, where it is visible.
    ///
    /// A sample of the edge is visible if no triangle covers it, if the
    /// edge is strictly nearer than the triangle seen there, or if that
    /// triangle lies beside the edge on the surface, so that no depth
    /// tolerance is needed there. These are the triangles with both ends of
    /// the edge as corners, and those with one end at which no triangle
    /// hides the edge, as `hidden` says for each end.
    pub(crate) fn edge(
        &mut self,
        ends: [u32; 2],
        hidden: [bool; 2],
        [a, b]: [Vertex; 2],
        triangles: &[[u32; 3]],
        colour: [u8; 3],
    ) {
        let height = exact_count(self.height);
        // Image coordinates in samples, y down: centres at whole + ½.
        let to_image = |v: Vertex| {
            (
                exact(v.x) / exact(SUBSAMPLE),
                height - exact(v.y) / exact(SUBSAMPLE),
            )
        };
        let (a_xy, b_xy) = (to_image(a), to_image(b));
        let (dx, dy) = (b_xy.0 - a_xy.0, b_xy.1 - a_xy.1);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        // Step along the major axis; `along` picks it from (x, y).
        let x_major = dx.abs() >= dy.abs();
        let along = |p: (f64, f64)| if x_major { p } else { (p.1, p.0) };
        let ((a_major, a_minor), (b_major, b_minor)) = (along(a_xy), along(b_xy));
        let (major_count, minor_count) = if x_major {
            (self.width, self.height)
        } else {
            (self.height, self.width)
        };
        let first = libm::ceil(a_major.min(b_major) - 0.5).max(0.0);
        let last = libm::floor(a_major.max(b_major) - 0.5).min(exact_count(major_count) - 1.0);
        let mut major = first;
        while major <= last {
            let t = (major + 0.5 - a_major) / (b_major - a_major);
            let minor = a_minor + t * (b_minor - a_minor);
            let depth = a.depth + t * (b.depth - a.depth);
            let below = libm::floor(minor - 0.5);
            for m in [below, below + 1.0] {
                if m < 0.0 || m >= exact_count(minor_count) {
                    continue;
                }
                let (col, row) = if x_major { (major, m) } else { (m, major) };
                let sample = to_index(row) * self.width + to_index(col);
                let seen = self.triangle[sample];
                let visible = seen == NO_TRIANGLE
                    || depth < self.depth[sample]
                    || triangles.get(seen as usize).is_some_and(|t| {
                        match ends.map(|end| t.contains(&end)) {
                            [true, true] => true,
                            [true, false] => !hidden[0],
                            [false, true] => !hidden[1],
                            [false, false] => false,
                        }
                    });
                if visible {
                    self.colour[sample] = colour;
                    self.edge[sample] = true;
                }
            }
            major += 1.0;
        }
    }
}

/// A sample count as `f64`; exact, counts are capped far below 2⁵³.
#[expect(
    clippy::cast_precision_loss,
    reason = "sample counts are capped far below 2^53"
)]
fn exact_count(n: usize) -> f64 {
    n as f64
}

/// A whole, non-negative `f64` below the sample count as an index.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "callers pass whole numbers in 0..count"
)]
fn to_index(x: f64) -> usize {
    x as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKGROUND: [u8; 3] = [255, 255, 255];

    fn v(x: f64, y: f64, depth: f64) -> Vertex {
        #[expect(clippy::cast_possible_truncation, reason = "test values")]
        let snap = |s: f64| (s * exact(SUBSAMPLE)) as i64;
        Vertex {
            x: snap(x),
            y: snap(y),
            depth,
        }
    }

    fn flat(colour: [u8; 3]) -> impl FnMut([f64; 3]) -> Option<[u8; 3]> {
        move |_| Some(colour)
    }

    #[test]
    fn nearer_triangle_wins_in_either_order() {
        // Two counter-clockwise squares' halves over the same samples.
        let near = [v(0.0, 0.0, 1.0), v(8.0, 0.0, 1.0), v(0.0, 8.0, 1.0)];
        let far = [v(0.0, 0.0, 5.0), v(8.0, 0.0, 5.0), v(0.0, 8.0, 5.0)];
        for order in [[0_u32, 1], [1, 0]] {
            let mut target = Target::new(8, 8, BACKGROUND);
            for index in order {
                let corners = if index == 0 { near } else { far };
                target.triangle(index, corners, flat([0, 0, 0]));
            }
            // Bottom-left sample (row 7, column 0) is inside both.
            let sample = 7 * 8;
            assert_eq!(target.triangle[sample], 0, "order {order:?}");
            assert_eq!(target.depth[sample], 1.0);
        }
    }

    #[test]
    fn shared_edge_samples_are_covered_once() {
        // A square of 4 × 4 samples split along its diagonal, which passes
        // through sample centres; every sample is covered exactly once.
        let square = [
            v(0.5, 0.5, 0.0),
            v(4.5, 0.5, 0.0),
            v(4.5, 4.5, 0.0),
            v(0.5, 4.5, 0.0),
        ];
        let mut counts = vec![0_u32; 25];
        for (index, corners) in [(0, [0, 1, 2]), (1, [0, 2, 3])] {
            let mut target = Target::new(5, 5, BACKGROUND);
            target.triangle(index, corners.map(|i| square[i]), flat([0, 0, 0]));
            for (count, seen) in counts.iter_mut().zip(&target.triangle) {
                *count += u32::from(*seen != NO_TRIANGLE);
            }
        }
        assert!(counts.iter().all(|&c| c <= 1), "{counts:?}");
        assert_eq!(counts.iter().sum::<u32>(), 16);
    }

    #[test]
    fn back_facing_triangles_are_skipped() {
        let mut target = Target::new(4, 4, BACKGROUND);
        let clockwise = [v(0.0, 0.0, 0.0), v(0.0, 4.0, 0.0), v(4.0, 0.0, 0.0)];
        target.triangle(0, clockwise, flat([0, 0, 0]));
        assert!(target.triangle.iter().all(|&t| t == NO_TRIANGLE));
    }

    #[test]
    fn hidden_edge_samples_keep_their_colour() {
        let mut target = Target::new(8, 8, BACKGROUND);
        let cover = [v(0.0, 0.0, 1.0), v(8.0, 0.0, 1.0), v(8.0, 8.0, 1.0)];
        target.triangle(0, cover, flat([100, 100, 100]));
        // A horizontal edge at depth 2 behind the triangle, at y = 4.
        let triangles = [[0, 1, 2]];
        target.edge(
            [7, 8],
            [false; 2],
            [v(0.0, 4.0, 2.0), v(8.0, 4.0, 2.0)],
            &triangles,
            [0, 0, 0],
        );
        // Row 3 and 4 straddle y = 4 (rows count down from the top).
        for col in 0..8 {
            let covered = target.triangle[3 * 8 + col] != NO_TRIANGLE;
            let expected = if covered { [100, 100, 100] } else { [0, 0, 0] };
            assert_eq!(target.colour[3 * 8 + col], expected, "column {col}");
        }
        // The same edge in front of the triangle is drawn everywhere.
        target.edge(
            [7, 8],
            [false; 2],
            [v(0.0, 4.0, 0.5), v(8.0, 4.0, 0.5)],
            &triangles,
            [0, 0, 0],
        );
        assert!((0..8).all(|col| target.colour[3 * 8 + col] == [0, 0, 0]));
        assert!((0..8).all(|col| target.colour[4 * 8 + col] == [0, 0, 0]));
    }

    #[test]
    fn a_triangle_hides_the_edges_behind_it_from_its_corner() {
        let t = [v(0.0, 0.0, 1.0), v(8.0, 0.0, 1.0), v(0.0, 8.0, 1.0)];
        // Between the two sides, behind and in front.
        assert!(hides_from_corner(t, v(9.0, 9.0, 1.5)));
        assert!(!hides_from_corner(t, v(9.0, 9.0, 0.5)));
        // Exactly behind a side.
        assert!(hides_from_corner(t, v(16.0, 0.0, 1.5)));
        // Beside the triangle, and on the far side of the corner.
        assert!(!hides_from_corner(t, v(8.0, -1.0, 1.5)));
        assert!(!hides_from_corner(t, v(-8.0, -8.0, 1.5)));
        // The plane goes on beyond the triangle: at (16, 0) it has depth 3.
        let sloping = [v(0.0, 0.0, 1.0), v(8.0, 0.0, 2.0), v(0.0, 8.0, 1.0)];
        assert!(hides_from_corner(sloping, v(16.0, 0.0, 3.5)));
        assert!(!hides_from_corner(sloping, v(16.0, 0.0, 2.5)));
    }

    #[test]
    fn the_side_of_a_sliver_is_unknown() {
        let (a, b) = (v(0.0, 0.0, 0.0), v(8.0, 0.0, 0.0));
        assert_eq!(facing([a, b, v(4.0, 1.0, 0.0)]), Some(true));
        assert_eq!(facing([b, a, v(4.0, 1.0, 0.0)]), Some(false));
        assert_eq!(facing([a, b, v(4.0, 0.0, 0.0)]), None);
        // One step of the grid off the line, to either side.
        let step = 1.0 / exact(SUBSAMPLE);
        assert_eq!(facing([a, b, v(4.0, step, 0.0)]), None);
        assert_eq!(facing([a, b, v(4.0, -step, 0.0)]), None);
        assert_eq!(facing([a, b, v(4.0, 2.0 * step, 0.0)]), Some(true));
    }
}
