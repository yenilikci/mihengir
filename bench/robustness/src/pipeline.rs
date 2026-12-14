//! Running corpus cases through the full boolean pipeline
//! ([`boolean`]) on bodies, and checking
//! each result against the reference (ADR 0011).
//!
//! Each case ends in one of three outcomes:
//!
//! - **pass**: a valid body whose volume lies within
//!   [`volume_resolution`](mihengir_kernel::tol::volume_resolution) of the
//!   reference and whose faces lie on their source planes within
//!   [`LINEAR_RESOLUTION`](mihengir_kernel::tol::LINEAR_RESOLUTION);
//! - **typed error**: the pipeline refused, with a stable code;
//! - **wrong**: the pipeline accepted a body that fails the reference. This
//!   must never happen.

use core::fmt;
use core::ops::Range;

use glam::DVec3;
use mihengir_kernel::boolean::{BooleanError, BooleanOp, BooleanResult, Rejection, boolean};
use mihengir_kernel::geom::{Curve, Line, Plane as Surface, Sense, Surface as AnySurface};
use mihengir_kernel::math::{Area, Frame, Point3, UnitVector3, Vector3};
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol;
use mihengir_kernel::topo::{
    Body, BodyBuilder, EdgeId, FaceOrigin, FeatureId, ParamRange, Role, TopoError,
};

use crate::check::OPS;
use crate::corpus::{Case, Family, case};
use crate::solid::{ConvexSolid, Plane, intersection_volume};

/// The role of face `i` of a corpus solid.
fn role(i: u32) -> Role {
    Role::indexed("face", i)
}

/// `solid` as a body built by `feature`: one planar face per polygon, with
/// role `face[i]`, on the plane [`ConvexSolid::planes`] gives it.
///
/// # Errors
///
/// The builder's message, which a corpus solid never causes.
pub fn body(solid: &ConvexSolid, feature: FeatureId) -> Result<Body, String> {
    let geometry = |e: mihengir_kernel::math::MathError| e.to_string();
    let topo = |e: TopoError| e.to_string();
    let mut b = BodyBuilder::new();
    let solid_id = b.add_solid().map_err(topo)?;
    let shell = b.add_shell(solid_id).map_err(topo)?;
    let points = solid.points();
    let vertices = points
        .iter()
        .map(|&p| b.add_vertex(Point3::from_mm_dvec3(p)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(topo)?;
    let mut edges: Vec<((u32, u32), EdgeId)> = Vec::new();
    for ((i, polygon), plane) in (0..).zip(solid.faces()).zip(solid.planes()) {
        let first = points[polygon[0] as usize];
        let along = points[polygon[1] as usize] - first;
        let frame = Frame::new(
            Point3::from_mm_dvec3(first),
            UnitVector3::new(Vector3::from_mm_dvec3(plane.normal)).map_err(geometry)?,
            UnitVector3::new(Vector3::from_mm_dvec3(along)).map_err(geometry)?,
        )
        .map_err(geometry)?;
        let origin = FaceOrigin {
            feature,
            role: role(i),
            ordinal: 0,
        };
        let face = b
            .add_face(
                shell,
                AnySurface::Plane(Surface::new(frame)),
                Sense::Same,
                origin,
            )
            .map_err(topo)?;
        let mut coedges = Vec::with_capacity(polygon.len());
        for k in 0..polygon.len() {
            let (from, to) = (polygon[k], polygon[(k + 1) % polygon.len()]);
            let key = (from.min(to), from.max(to));
            let edge = if let Some(&(_, edge)) = edges.iter().find(|(known, _)| *known == key) {
                edge
            } else {
                let (start, end) = (points[key.0 as usize], points[key.1 as usize]);
                let line = Line::new(
                    Point3::from_mm_dvec3(start),
                    UnitVector3::new(Vector3::from_mm_dvec3(end - start)).map_err(geometry)?,
                );
                let range = ParamRange {
                    start: 0.0,
                    end: start.distance(end),
                };
                let edge = b
                    .add_edge(
                        Curve::Line(line),
                        range,
                        vertices[key.0 as usize],
                        vertices[key.1 as usize],
                    )
                    .map_err(topo)?;
                edges.push((key, edge));
                edge
            };
            let sense = if from < to {
                Sense::Same
            } else {
                Sense::Opposite
            };
            coedges.push((edge, sense));
        }
        b.add_loop(face, &coedges).map_err(topo)?;
    }
    b.build().map_err(topo)
}

/// The feature of the first operand of every case.
pub const FIRST: FeatureId = FeatureId::new(1);
/// The feature of the second operand of every case.
pub const SECOND: FeatureId = FeatureId::new(2);

/// The outcome of one operation.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// A valid body that meets the reference.
    Pass,
    /// A typed error with its code.
    Error(&'static str),
    /// An accepted body that fails the reference, and why.
    Wrong(String),
}

/// One operation that did not pass.
#[derive(Clone, Debug, PartialEq)]
pub struct Miss {
    /// The case.
    pub index: u64,
    /// Its family.
    pub family: Family,
    /// The operation.
    pub op: BooleanOp,
    /// What happened.
    pub outcome: Outcome,
    /// For a typed error after attempts, the code of the last rejection.
    pub last: Option<&'static str>,
}

/// The outcome of a range of cases.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// The cases run.
    pub cases: Range<u64>,
    /// Operations run.
    pub runs: usize,
    /// Operations that passed.
    pub passed: usize,
    /// Operations that ended in a typed error, by code.
    pub errors: Vec<(&'static str, usize)>,
    /// Every operation that did not pass, in case order.
    pub misses: Vec<Miss>,
    /// Attempts that verification rejected before one passed, by code.
    pub rejected: Vec<(&'static str, usize)>,
    /// Shells dropped as flat.
    pub dropped_shells: usize,
    /// Faces collapsed in reconstruction.
    pub collapsed_faces: usize,
    /// Membership sites left undecided.
    pub undecided_sites: usize,
    /// FNV-1a hash of every result body (vertex bits, topology, origins)
    /// and every error code, in case and operation order.
    pub hash: u64,
}

impl Summary {
    /// Operations that were accepted but fail the reference.
    #[must_use]
    pub fn wrong(&self) -> usize {
        self.misses
            .iter()
            .filter(|m| matches!(m.outcome, Outcome::Wrong(_)))
            .count()
    }
}

fn bump(counts: &mut Vec<(&'static str, usize)>, code: &'static str) {
    match counts.iter_mut().find(|(c, _)| *c == code) {
        Some((_, n)) => *n += 1,
        None => counts.push((code, 1)),
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "cases {}..{}: {} operations, {} passed, {} typed errors, {} wrong, hash {:016x}",
            self.cases.start,
            self.cases.end,
            self.runs,
            self.passed,
            self.errors.iter().map(|(_, n)| n).sum::<usize>(),
            self.wrong(),
            self.hash
        )?;
        writeln!(
            f,
            "  errors {:?}; rejected attempts {:?}; dropped shells {}, collapsed faces {}, undecided sites {}",
            self.errors,
            self.rejected,
            self.dropped_shells,
            self.collapsed_faces,
            self.undecided_sites
        )?;
        for miss in &self.misses {
            writeln!(
                f,
                "  MISS case {} {:?} {:?}: {:?} last {:?}",
                miss.index, miss.family, miss.op, miss.outcome, miss.last
            )?;
        }
        Ok(())
    }
}

/// Runs cases `cases` of the corpus with `seed` through the pipeline.
#[must_use]
pub fn run(seed: u64, cases: Range<u64>) -> Summary {
    let mut summary = Summary {
        cases: cases.clone(),
        hash: FNV_OFFSET,
        ..Summary::default()
    };
    for index in cases {
        check_case(&case(seed, index), &mut summary);
    }
    summary
}

/// Runs one operation of `case` through the pipeline.
///
/// # Errors
///
/// The pipeline's typed error.
pub fn run_one(case: &Case, op: BooleanOp) -> Result<BooleanResult, BooleanError> {
    let solid = |s, feature| {
        body(s, feature).unwrap_or_else(|e| {
            unreachable!("case {}: a corpus solid is a valid body: {e}", case.index)
        })
    };
    boolean(&solid(&case.a, FIRST), &solid(&case.b, SECOND), op)
}

fn check_case(case: &Case, summary: &mut Summary) {
    for op in OPS {
        summary.runs += 1;
        let mut last = None;
        let outcome = match run_one(case, op) {
            Err(error) => {
                if let BooleanError::Unverified { attempts, .. } = &error {
                    last = attempts
                        .last()
                        .and_then(|a| a.rejection.as_ref())
                        .map(Rejection::code);
                }
                hash_u64(&mut summary.hash, fnv(error.code().as_bytes()));
                Outcome::Error(error.code())
            }
            Ok(result) => {
                for attempt in &result.report().attempts {
                    if let Some(rejection) = &attempt.rejection {
                        bump(&mut summary.rejected, rejection.code());
                    }
                    summary.dropped_shells += attempt.dropped_shells;
                    summary.collapsed_faces += attempt.collapsed_faces;
                    summary.undecided_sites += attempt.undecided_sites;
                }
                hash_body(&mut summary.hash, result.body());
                match judge(case, op, result.body()) {
                    Ok(()) => Outcome::Pass,
                    Err(reason) => Outcome::Wrong(reason),
                }
            }
        };
        match &outcome {
            Outcome::Pass => summary.passed += 1,
            Outcome::Error(code) => bump(&mut summary.errors, code),
            Outcome::Wrong(_) => {}
        }
        if outcome != Outcome::Pass {
            summary.misses.push(Miss {
                index: case.index,
                family: case.family,
                op,
                outcome,
                last,
            });
        }
    }
}

/// Checks `body`, the result of `op` on `case`, against the reference: a
/// valid body with the exact volume, to [`tol::volume_resolution`] of the
/// operands' area, whose every vertex lies on its faces' source planes.
///
/// # Errors
///
/// Why the body fails the reference.
pub fn judge(case: &Case, op: BooleanOp, body: &Body) -> Result<(), String> {
    let planes = [case.a.planes(), case.b.planes()];
    let (va, vb) = (case.a.volume(), case.b.volume());
    let both = intersection_volume(&case.a, &case.b);
    let area = Area::from_mm2(case.a.mesh(0).area().mm2() + case.b.mesh(0).area().mm2());
    let tolerance = tol::volume_resolution(area).mm3();
    let expected = match op {
        BooleanOp::Union => va + vb - both,
        BooleanOp::Intersection => both,
        BooleanOp::Difference => va - both,
    };
    reference(body, expected, tolerance, &planes)
}

/// Checks an accepted body against the reference volume and its source
/// planes.
fn reference(
    body: &Body,
    expected: f64,
    tolerance: f64,
    planes: &[Vec<Plane>; 2],
) -> Result<(), String> {
    body.check()
        .map_err(|e| format!("invalid: {}: {e}", e.code()))?;
    let volume = if body.solids().next().is_none() {
        0.0
    } else {
        mass_properties(body)
            .map_err(|e| format!("unmeasurable: {}", e.code()))?
            .volume
            .value
            .mm3()
    };
    let error = (volume - expected).abs();
    if error > tolerance {
        return Err(format!(
            "volume {volume}, expected {expected}, error {error} above tolerance {tolerance}"
        ));
    }
    for (_, face) in body.faces() {
        let origin = face.origin();
        let operand = usize::from(origin.feature != FIRST);
        let plane = origin
            .role
            .index()
            .and_then(|i| planes[operand].get(i as usize))
            .ok_or_else(|| format!("face with unknown origin {origin:?}"))?;
        for &l in face.loops() {
            let Some(boundary) = body.boundary(l) else {
                continue;
            };
            for &c in boundary.coedges() {
                let edge = body.coedge(c).and_then(|c| body.edge(c.edge()));
                let Some(edge) = edge else { continue };
                for v in [edge.start(), edge.end()] {
                    let p = body
                        .vertex(v)
                        .map_or(DVec3::NAN, |v| v.point().to_mm_dvec3());
                    let distance = plane.distance(p);
                    if distance.is_nan() || distance.abs() > tol::LINEAR_RESOLUTION.mm() {
                        return Err(format!(
                            "a vertex of a face from {origin:?} lies {distance} mm off its source plane"
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) const FNV_OFFSET: u64 = 0xCBF2_9CE4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01B3;

pub(crate) fn hash_u64(hash: &mut u64, value: u64) {
    for byte in value.to_le_bytes() {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

pub(crate) fn fnv(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Feeds a body into the hash: its vertex bits, its topology in arena
/// order, and its face origins.
pub fn hash_body(hash: &mut u64, body: &Body) {
    hash_u64(hash, body.vertices().count() as u64);
    for (_, v) in body.vertices() {
        for c in v.point().to_mm_dvec3().to_array() {
            hash_u64(hash, c.to_bits());
        }
    }
    for (_, e) in body.edges() {
        hash_u64(hash, u64::from(e.start().get()));
        hash_u64(hash, u64::from(e.end().get()));
    }
    for (_, solid) in body.solids() {
        hash_u64(hash, solid.shells().len() as u64);
        for &s in solid.shells() {
            let Some(shell) = body.shell(s) else { continue };
            hash_u64(hash, shell.faces().len() as u64);
            for &f in shell.faces() {
                let Some(face) = body.face(f) else { continue };
                let o = face.origin();
                hash_u64(hash, o.feature.get());
                hash_u64(hash, u64::from(o.role.index().unwrap_or(u32::MAX)));
                hash_u64(hash, u64::from(o.ordinal));
                hash_u64(hash, u64::from(face.surface().get()));
                hash_u64(hash, u64::from(face.sense() == Sense::Same));
                for &l in face.loops() {
                    let Some(boundary) = body.boundary(l) else {
                        continue;
                    };
                    hash_u64(hash, boundary.coedges().len() as u64);
                    for &c in boundary.coedges() {
                        let Some(coedge) = body.coedge(c) else {
                            continue;
                        };
                        hash_u64(hash, u64::from(coedge.edge().get()));
                        hash_u64(hash, u64::from(coedge.sense() == Sense::Same));
                    }
                }
            }
        }
    }
}
