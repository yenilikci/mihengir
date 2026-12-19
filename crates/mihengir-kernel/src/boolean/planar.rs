//! Bodies bounded by planar faces, as polygons: what the pre-pass, the
//! reconstruction and the membership test of the planar boolean measure.

use glam::{DVec2, DVec3};

use super::engine::Operand;
use crate::geom::{ParametricSurface, Sense, Surface};
use crate::math::{Sign, orient2d};
use crate::tol;
use crate::topo::{Body, FaceId};

/// Ray directions for point classification, normalised before use and tried in order until one
/// passes clear of every edge. Not tolerances: any directions do, as long
/// as they are not parallel to the coordinate planes, along which models
/// tend to be aligned.
pub(super) const RAY_DIRECTIONS: [[f64; 3]; 4] = [
    [1.0, 2.0, 3.0],
    [-3.0, 2.0, 3.0],
    [5.0, -3.0, 4.0],
    [1.0, 5.0, -7.0],
];

/// A face that is not planar, which the planar boolean refuses.
pub(super) struct NonPlanar {
    pub operand: Operand,
    pub face: FaceId,
    pub kind: &'static str,
}

/// The name of a surface's kind, for diagnostics.
pub(super) const fn surface_kind(surface: &Surface) -> &'static str {
    match surface {
        Surface::Plane(_) => "plane",
        Surface::Cylinder(_) => "cylinder",
        Surface::Cone(_) => "cone",
        Surface::Sphere(_) => "sphere",
        Surface::Torus(_) => "torus",
        Surface::Extrusion(_) => "extrusion",
        Surface::Revolution(_) => "revolution",
        Surface::Screw(_) => "screw",
    }
}

/// A planar face as polygons, in millimetres.
#[derive(Clone, Debug)]
pub(super) struct PlanarFace {
    /// The outward unit normal.
    pub normal: DVec3,
    /// The plane is `normal · x = offset`.
    pub offset: f64,
    /// A point of the plane, the origin of the 2D frame.
    pub origin: DVec3,
    /// The 2D frame's axes: `u × v = normal`, so the outer loop runs
    /// counter-clockwise in 2D.
    pub u: DVec3,
    pub v: DVec3,
    /// The loops, outer first, as points in 3D and in the 2D frame.
    pub loops: Vec<Vec<DVec3>>,
    pub loops_2d: Vec<Vec<DVec2>>,
    /// The axis-aligned bounding box.
    pub lo: DVec3,
    pub hi: DVec3,
}

impl PlanarFace {
    /// A face on the plane through `origin` with axes `u`, `v` and normal
    /// `u × v`, bounded by `loops`.
    pub fn new(origin: DVec3, u: DVec3, v: DVec3, loops: Vec<Vec<DVec3>>) -> Self {
        let normal = u.cross(v);
        let loops_2d = loops
            .iter()
            .map(|l| l.iter().map(|&p| project(origin, u, v, p)).collect())
            .collect();
        let (mut lo, mut hi) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
        for &p in loops.iter().flatten() {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        Self {
            normal,
            offset: normal.dot(origin),
            origin,
            u,
            v,
            loops,
            loops_2d,
            lo,
            hi,
        }
    }

    /// `p` in the face's 2D frame.
    pub fn to_2d(&self, p: DVec3) -> DVec2 {
        project(self.origin, self.u, self.v, p)
    }

    /// The point of the plane at `q` in the 2D frame.
    pub fn to_3d(&self, q: DVec2) -> DVec3 {
        self.origin + self.u * q.x + self.v * q.y
    }

    /// The signed distance of `p` from the plane, positive outside.
    pub fn distance(&self, p: DVec3) -> f64 {
        self.normal.dot(p) - self.offset
    }

    /// Whether `q` lies inside the face's polygon, by the parity of the
    /// loops it is enclosed by, and its distance from the nearest loop edge.
    pub fn contains_2d(&self, q: DVec2) -> (bool, f64) {
        contains(&self.loops_2d, q)
    }
}

fn project(origin: DVec3, u: DVec3, v: DVec3, p: DVec3) -> DVec2 {
    let d = p - origin;
    DVec2::new(d.dot(u), d.dot(v))
}

/// The signed area of a closed polygon, positive if it runs
/// counter-clockwise.
pub(super) fn signed_area(polygon: &[DVec2]) -> f64 {
    let Some(&first) = polygon.first() else {
        return 0.0;
    };
    let mut twice = 0.0;
    for (i, &p) in polygon.iter().enumerate() {
        let q = polygon.get(i + 1).copied().unwrap_or(first);
        twice += (p - first).perp_dot(q - first);
    }
    twice / 2.0
}

/// Whether `q` lies inside the region bounded by `loops` (by parity), and
/// its distance from the nearest edge. The crossing test uses the exact
/// [`orient2d`].
pub(super) fn contains(loops: &[Vec<DVec2>], q: DVec2) -> (bool, f64) {
    let mut inside = false;
    let mut nearest = f64::INFINITY;
    for polygon in loops {
        for (i, &a) in polygon.iter().enumerate() {
            let b = polygon[(i + 1) % polygon.len()];
            nearest = nearest.min(segment_distance(a, b, q));
            if (a.y > q.y) != (b.y > q.y) {
                let side = orient2d(a, b, q);
                let upward = b.y > a.y;
                if (upward && side == Sign::Positive) || (!upward && side == Sign::Negative) {
                    inside = !inside;
                }
            }
        }
    }
    (inside, nearest)
}

/// The distance from `q` to the segment from `a` to `b`.
pub(super) fn segment_distance(a: DVec2, b: DVec2, q: DVec2) -> f64 {
    let ab = b - a;
    let length = ab.length_squared();
    let t = if length > 0.0 {
        ((q - a).dot(ab) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + ab * t - q).length()
}

/// The faces of a body as polygons, with the operand they belong to.
#[derive(Clone, Debug, Default)]
pub(super) struct PlanarSolid {
    pub faces: Vec<PlanarFace>,
    pub lo: DVec3,
    pub hi: DVec3,
}

/// The loops of `face` as points: each coedge's start vertex. Faces of a
/// planar body are bounded by line edges, so the polygon is exact.
fn face_loops(body: &Body, face: FaceId) -> Vec<Vec<DVec3>> {
    let Some(face) = body.face(face) else {
        return Vec::new();
    };
    face.loops()
        .iter()
        .filter_map(|&l| body.boundary(l))
        .map(|l| {
            l.coedges()
                .iter()
                .filter_map(|&c| body.coedge(c))
                .filter_map(|c| {
                    let edge = body.edge(c.edge())?;
                    let start = match c.sense() {
                        Sense::Same => edge.start(),
                        Sense::Opposite => edge.end(),
                    };
                    body.vertex(start).map(|v| v.point().to_mm_dvec3())
                })
                .collect()
        })
        .collect()
}

impl PlanarSolid {
    /// The faces of `body`, which must all be planar.
    ///
    /// # Errors
    ///
    /// The first face that is not planar.
    pub fn new(body: &Body, operand: Operand) -> Result<Self, NonPlanar> {
        let mut faces = Vec::with_capacity(body.faces().count());
        for (id, face) in body.faces() {
            let surface = body.surfaces().get(face.surface());
            let Some(Surface::Plane(plane)) = surface else {
                return Err(NonPlanar {
                    operand,
                    face: id,
                    kind: surface.map_or("unknown", surface_kind),
                });
            };
            let frame = plane.frame();
            let (x, y) = (frame.x_axis().to_dvec3(), frame.y_axis().to_dvec3());
            let v = match face.sense() {
                Sense::Same => y,
                Sense::Opposite => -y,
            };
            let origin = plane.point(0.0, 0.0).to_mm_dvec3();
            faces.push(PlanarFace::new(origin, x, v, face_loops(body, id)));
        }
        Ok(Self::from_faces(faces))
    }

    /// A solid bounded by `faces`.
    pub fn from_faces(faces: Vec<PlanarFace>) -> Self {
        let (mut lo, mut hi) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
        for face in &faces {
            lo = lo.min(face.lo);
            hi = hi.max(face.hi);
        }
        Self { faces, lo, hi }
    }

    /// Whether `p` lies inside the solid: `None` if it lies within
    /// [`tol::MEMBERSHIP_TOLERANCE`] of the boundary, or if no ray passes
    /// clear of every edge.
    pub fn classify(&self, p: DVec3) -> Option<bool> {
        let tolerance = tol::MEMBERSHIP_TOLERANCE.mm();
        if self.faces.is_empty() {
            return Some(false);
        }
        let outside_box =
            (p - self.hi).max_element() > tolerance || (self.lo - p).max_element() > tolerance;
        if outside_box {
            return Some(false);
        }
        for face in &self.faces {
            if (p - face.hi).max_element() >= tolerance || (face.lo - p).max_element() >= tolerance
            {
                continue;
            }
            let height = face.distance(p);
            if height.abs() >= tolerance {
                continue;
            }
            let (inside, edge) = face.contains_2d(face.to_2d(p));
            if inside || height * height + edge * edge < tolerance * tolerance {
                return None;
            }
        }
        RAY_DIRECTIONS
            .iter()
            .find_map(|&d| self.cast(p, DVec3::from_array(d).normalize()))
    }

    /// The parity of the faces a ray from `p` along `direction` crosses, or
    /// `None` if it passes within the membership tolerance of an edge.
    fn cast(&self, p: DVec3, direction: DVec3) -> Option<bool> {
        let tolerance = tol::MEMBERSHIP_TOLERANCE.mm();
        let mut inside = false;
        for face in &self.faces {
            let along = face.normal.dot(direction);
            let height = face.distance(p);
            // The ray meets the plane ahead of `p` only if it heads towards it.
            if along == 0.0 || height * along >= 0.0 {
                continue;
            }
            let t = -height / along;
            let hit = p + direction * t;
            if (hit - face.hi).max_element() > tolerance
                || (face.lo - hit).max_element() > tolerance
            {
                continue;
            }
            let (contained, edge) = face.contains_2d(face.to_2d(hit));
            // Measured across the ray, the hit's distance to an edge shrinks
            // by the sine of the angle between ray and plane.
            if edge * along.abs() < tolerance {
                return None;
            }
            if contained {
                inside = !inside;
            }
        }
        Some(inside)
    }
}
