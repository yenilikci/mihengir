//! Positive-area overlap of a contributor with a rebuilt planar face.

use glam::{DVec2, DVec3};

use super::prepass::CanonicalPlane;
use crate::tol;

#[derive(Clone, Copy)]
struct Edge(DVec2, DVec2);

impl Edge {
    fn at(self, x: f64) -> DVec2 {
        self.0.lerp(self.1, (x - self.0.x) / (self.1.x - self.0.x))
    }
}

fn edges(loops: &[Vec<DVec2>]) -> Vec<Edge> {
    loops
        .iter()
        .flat_map(|vertices| {
            vertices
                .iter()
                .zip(vertices.iter().cycle().skip(1))
                .map(|(&a, &b)| Edge(a, b))
        })
        .collect()
}

// Crossing an edge toggles membership, including for holes.
fn crossings(edges: &[Edge], x: f64) -> Vec<Edge> {
    let mut active = edges
        .iter()
        .copied()
        .filter(|e| (e.0.x < x) != (e.1.x < x))
        .collect::<Vec<_>>();
    active.sort_unstable_by(|a, b| a.at(x).y.total_cmp(&b.at(x).y));
    active
}

// Between consecutive vertices and crossings, the vertical order of the
// edges is constant. Each shared interval sweeps out one trapezoid.
fn intersection(
    plane: &CanonicalPlane,
    loops: &[&[DVec3]],
    output: &[Vec<DVec2>],
) -> Vec<[DVec3; 4]> {
    let flat = loops
        .iter()
        .map(|l| l.iter().map(|&p| plane.to_2d(p)).collect())
        .collect::<Vec<_>>();
    let input = edges(&flat);
    let result = edges(output);
    let mut cuts = input
        .iter()
        .chain(&result)
        .map(|e| e.0.x)
        .collect::<Vec<_>>();
    for &Edge(a, b) in &input {
        for &Edge(c, d) in &result {
            let det = (b - a).perp_dot(d - c);
            if det != 0.0 {
                let t = (c - a).perp_dot(d - c) / det;
                let u = (c - a).perp_dot(b - a) / det;
                if (0.0..1.0).contains(&t) && (0.0..1.0).contains(&u) {
                    cuts.push(a.lerp(b, t).x);
                }
            }
        }
    }
    cuts.sort_unstable_by(f64::total_cmp);
    let lift = |p: DVec2| plane.origin + plane.u * p.x + plane.v * p.y;
    let mut patches = Vec::new();
    let resolution = tol::CLOSED_FORM_ACCURACY.mm();
    for &[left, right] in cuts.array_windows() {
        if right - left <= resolution {
            continue;
        }
        let x = left.midpoint(right);
        let first = crossings(&input, x);
        let second = crossings(&result, x);
        for &[a, b] in first.as_chunks::<2>().0 {
            for &[c, d] in second.as_chunks::<2>().0 {
                let low = if a.at(x).y > c.at(x).y { a } else { c };
                let high = if b.at(x).y < d.at(x).y { b } else { d };
                if high.at(x).y - low.at(x).y > resolution {
                    patches.push(
                        [low.at(left), low.at(right), high.at(right), high.at(left)].map(lift),
                    );
                }
            }
        }
    }
    patches
}

pub(super) fn lineage(
    plane: &CanonicalPlane,
    inputs: &[(&crate::topo::Lineage, &[Vec<DVec3>])],
    output: &[Vec<DVec2>],
) -> crate::topo::Lineage {
    crate::topo::Lineage::planar(
        inputs,
        |loops| intersection(plane, loops, output),
        |point| {
            let (inside, distance) = super::planar::contains(output, plane.to_2d(point));
            inside && distance > tol::MEMBERSHIP_TOLERANCE.mm()
        },
    )
}
