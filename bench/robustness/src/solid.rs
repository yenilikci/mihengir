//! Convex polyhedra: corpus operands and the reference volume.

use core::f64::consts::TAU;

use glam::{DMat3, DVec3};
use mihengir_kernel::math::Point3;
use mihengir_kernel::mesh::{SourceTag, TriMesh};
use mihengir_kernel::tol;

/// A convex polyhedron given by its vertices and its faces, each face a
/// polygon listed counter-clockwise seen from outside.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvexSolid {
    points: Vec<DVec3>,
    faces: Vec<Vec<u32>>,
    fan_start: usize,
}

/// The plane `normal · x = offset`, with a unit normal pointing out of the
/// solid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    /// The outward unit normal.
    pub normal: DVec3,
    /// The signed distance of the plane from the origin, in millimetres.
    pub offset: f64,
}

impl Plane {
    /// The signed distance of `p` from the plane, positive outside.
    #[must_use]
    pub fn distance(&self, p: DVec3) -> f64 {
        self.normal.dot(p) - self.offset
    }
}

impl ConvexSolid {
    /// A box centred on the origin with edge lengths `size`.
    #[must_use]
    pub fn cuboid(size: DVec3) -> Self {
        let half = size / 2.0;
        let points = (0..8_u32)
            .map(|i| {
                let bit = |b: u32| if i >> b & 1 == 1 { 1.0 } else { -1.0 };
                DVec3::new(bit(0), bit(1), bit(2)) * half
            })
            .collect();
        let faces = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ]
        .map(Vec::from)
        .into();
        Self {
            points,
            faces,
            fan_start: 0,
        }
    }

    /// A right prism over a regular polygon with `sides` corners on a circle
    /// of `radius` about the z axis, from `-height / 2` to `height / 2`, the
    /// first corner at angle `phase`. A cylinder proxy when `sides` is large.
    #[must_use]
    pub fn prism(sides: u32, radius: f64, height: f64, phase: f64) -> Self {
        let mut points = Vec::new();
        for k in 0..sides {
            let angle = phase + TAU * f64::from(k) / f64::from(sides);
            let (x, y) = (radius * libm::cos(angle), radius * libm::sin(angle));
            points.push(DVec3::new(x, y, -height / 2.0));
            points.push(DVec3::new(x, y, height / 2.0));
        }
        let mut faces: Vec<Vec<u32>> = (0..sides)
            .map(|k| {
                let next = (k + 1) % sides;
                vec![2 * k, 2 * next, 2 * next + 1, 2 * k + 1]
            })
            .collect();
        faces.push(
            core::iter::once(0)
                .chain((1..sides).rev().map(|k| 2 * k))
                .collect(),
        );
        faces.push((0..sides).map(|k| 2 * k + 1).collect());
        Self {
            points,
            faces,
            fan_start: 0,
        }
    }

    /// The solid moved by `p ↦ rotation · p + shift`.
    #[must_use]
    pub fn transformed(&self, rotation: DMat3, shift: DVec3) -> Self {
        Self {
            points: self.points.iter().map(|&p| rotation * p + shift).collect(),
            ..self.clone()
        }
    }

    /// The same solid with each face fanned from its corner `start` instead
    /// of its first corner: the same surface, triangulated differently.
    #[must_use]
    pub fn with_fan_start(mut self, start: usize) -> Self {
        self.fan_start = start;
        self
    }

    /// The number of faces.
    #[must_use]
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// The faces, each a list of vertex indices counter-clockwise seen
    /// from outside.
    #[must_use]
    pub fn faces(&self) -> &[Vec<u32>] {
        &self.faces
    }

    /// The vertices.
    #[must_use]
    pub fn points(&self) -> &[DVec3] {
        &self.points
    }

    /// The mean of the vertices, inside the solid.
    #[must_use]
    pub fn centre(&self) -> DVec3 {
        let sum: DVec3 = self.points.iter().sum();
        sum / f64::from(u32::try_from(self.points.len()).unwrap_or(u32::MAX))
    }

    /// The largest distance from [`centre`](Self::centre) to a vertex.
    #[must_use]
    pub fn radius(&self) -> f64 {
        let centre = self.centre();
        self.points
            .iter()
            .map(|p| p.distance(centre))
            .fold(0.0, f64::max)
    }

    /// The faces as polygons of points.
    #[must_use]
    pub fn polygons(&self) -> Vec<Vec<DVec3>> {
        self.faces
            .iter()
            .map(|f| f.iter().map(|&i| self.points[i as usize]).collect())
            .collect()
    }

    /// The plane of each face, from Newell's normal of its polygon.
    #[must_use]
    pub fn planes(&self) -> Vec<Plane> {
        self.polygons()
            .iter()
            .map(|polygon| {
                let normal = newell(polygon).normalize();
                let centre = polygon.iter().sum::<DVec3>()
                    / f64::from(u32::try_from(polygon.len()).unwrap_or(u32::MAX));
                Plane {
                    normal,
                    offset: normal.dot(centre),
                }
            })
            .collect()
    }

    /// The solid as a triangle mesh: each face fanned into triangles that
    /// carry the tag `first_tag + face index`.
    ///
    /// # Panics
    ///
    /// If the solid lies beyond the model extent, which corpus solids never
    /// do.
    #[must_use]
    pub fn mesh(&self, first_tag: u32) -> TriMesh {
        let mut triangles = Vec::new();
        let mut tags = Vec::new();
        for (tag, face) in (first_tag..).zip(&self.faces) {
            let m = face.len();
            let corner = |j: usize| face[(self.fan_start + j) % m];
            for j in 1..m - 1 {
                triangles.push([corner(0), corner(j), corner(j + 1)]);
                tags.push(SourceTag::new(tag));
            }
        }
        let positions = self
            .points
            .iter()
            .map(|&p| Point3::from_mm_dvec3(p))
            .collect();
        TriMesh::new(positions, triangles, tags)
            .unwrap_or_else(|e| unreachable!("a corpus solid is a valid mesh: {e}"))
    }

    /// The enclosed volume, in cubic millimetres.
    #[must_use]
    pub fn volume(&self) -> f64 {
        polyhedron_volume(&self.polygons())
    }
}

/// The volume of the intersection of two convex solids, in cubic
/// millimetres: `a` clipped by every face plane of `b`.
///
/// This is the corpus reference. It shares no code with the boolean engine:
/// each clip is the Sutherland–Hodgman polygon clip applied to every face,
/// plus a cap polygon on the cutting plane.
///
/// A cutting plane that holds a whole face of `a` within the linear
/// resolution (where a point lies on a plane, `tol::LINEAR_RESOLUTION`) is a
/// supporting plane of `a`: if the face points the same way, the plane cuts
/// nothing off; if it points the other way, `a` lies outside it and the
/// intersection has no volume. Deciding this per face, rather than snapping
/// single points, keeps a face and its cap from overlapping. All other
/// clipping uses exact signs. The error this leaves is at most the linear
/// resolution times the area of the face, inside the corpus tolerance.
#[must_use]
pub fn intersection_volume(a: &ConvexSolid, b: &ConvexSolid) -> f64 {
    let originals = a.polygons();
    let mut faces = originals.clone();
    for plane in b.planes() {
        let coincident = originals.iter().find(|face| {
            face.iter()
                .all(|&p| plane.distance(p).abs() <= tol::LINEAR_RESOLUTION.mm())
        });
        if let Some(face) = coincident {
            if newell(face).dot(plane.normal) > 0.0 {
                continue;
            }
            return 0.0;
        }
        let mut cap = Vec::new();
        faces = faces
            .iter()
            .filter_map(|face| clip(face, plane, &mut cap))
            .collect();
        if let Some(cap) = order_cap(&cap, plane.normal) {
            faces.push(cap);
        }
        if faces.is_empty() {
            return 0.0;
        }
    }
    polyhedron_volume(&faces)
}

/// Newell's normal of a polygon: twice its vector area.
fn newell(polygon: &[DVec3]) -> DVec3 {
    let n = polygon.len();
    (0..n).map(|i| polygon[i].cross(polygon[(i + 1) % n])).sum()
}

/// The part of `polygon` on the inner side of `plane`; points it creates on
/// the plane, or keeps there, are added to `cap`.
fn clip(polygon: &[DVec3], plane: Plane, cap: &mut Vec<DVec3>) -> Option<Vec<DVec3>> {
    let n = polygon.len();
    let mut kept = Vec::with_capacity(n + 1);
    for i in 0..n {
        let (p, q) = (polygon[i], polygon[(i + 1) % n]);
        let (dp, dq) = (plane.distance(p), plane.distance(q));
        if dp <= 0.0 {
            kept.push(p);
            if dp == 0.0 {
                cap.push(p);
            }
        }
        if (dp < 0.0 && dq > 0.0) || (dp > 0.0 && dq < 0.0) {
            // Compute from the lexicographically smaller end, so that the two
            // faces sharing the edge produce the same point.
            let (p, q) = if p.to_array() <= q.to_array() {
                (p, q)
            } else {
                (q, p)
            };
            let (dp, dq) = (plane.distance(p), plane.distance(q));
            let crossing = p + (q - p) * (dp / (dp - dq));
            kept.push(crossing);
            cap.push(crossing);
        }
    }
    (kept.len() >= 3).then_some(kept)
}

/// The points of a cap ordered counter-clockwise about `normal`, or `None`
/// when they span no area.
fn order_cap(points: &[DVec3], normal: DVec3) -> Option<Vec<DVec3>> {
    if points.len() < 3 {
        return None;
    }
    let centre =
        points.iter().sum::<DVec3>() / f64::from(u32::try_from(points.len()).unwrap_or(u32::MAX));
    let far = points
        .iter()
        .map(|&p| p - centre)
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))?;
    let u = far.try_normalize()?;
    let v = normal.cross(u);
    let mut keyed: Vec<(f64, DVec3)> = points
        .iter()
        .map(|&p| (libm::atan2((p - centre).dot(v), (p - centre).dot(u)), p))
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(keyed.into_iter().map(|(_, p)| p).collect())
}

/// The volume enclosed by outward polygons, by the divergence theorem, with
/// coordinates taken relative to the first point.
fn polyhedron_volume(faces: &[Vec<DVec3>]) -> f64 {
    let Some(&origin) = faces.first().and_then(|f| f.first()) else {
        return 0.0;
    };
    let sum: f64 = faces
        .iter()
        .flat_map(|f| {
            (1..f.len().saturating_sub(1)).map(move |j| {
                let (a, b, c) = (f[0] - origin, f[j] - origin, f[j + 1] - origin);
                a.dot(b.cross(c))
            })
        })
        .sum();
    sum / 6.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solids_are_closed_with_their_closed_form_volumes() {
        let cuboid = ConvexSolid::cuboid(DVec3::new(2.0, 3.0, 4.0));
        assert_eq!(cuboid.volume(), 24.0);
        assert_eq!(cuboid.mesh(0).check_closed_manifold(), Ok(()));
        assert_eq!(cuboid.mesh(0).signed_volume().mm3(), 24.0);
        let prism = ConvexSolid::prism(4, 1.0, 1.0, 0.0);
        assert_eq!(prism.mesh(0).check_closed_manifold(), Ok(()));
        assert_eq!(
            prism.with_fan_start(1).mesh(0).check_closed_manifold(),
            Ok(())
        );
    }

    #[test]
    fn intersection_of_offset_boxes_is_their_overlap() {
        let a = ConvexSolid::cuboid(DVec3::splat(2.0));
        let b = a.transformed(DMat3::IDENTITY, DVec3::splat(1.0));
        assert_eq!(intersection_volume(&a, &b), 1.0);
        let far = a.transformed(DMat3::IDENTITY, DVec3::splat(5.0));
        assert_eq!(intersection_volume(&a, &far), 0.0);
        assert_eq!(intersection_volume(&a, &a), 8.0);
    }
}
