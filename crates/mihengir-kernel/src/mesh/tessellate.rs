//! Tessellation of a body into a closed triangle mesh (plan section 3.1).

use core::cell::Cell;
use core::f64::consts::TAU;
use std::collections::{BTreeMap, BTreeSet};

use spade::{
    ConstrainedDelaunayTriangulation, HasPosition, Point2, PositionInTriangulation, Triangulation,
};

use super::{MeshError, SourceTag, TriMesh};
use crate::geom::{Curve, GeomError, ParametricCurve, ParametricSurface, Sense, Surface};
use crate::math::{Length, Point3, UnitVector3};
use crate::tol::{self, ChordDeviation};
use crate::topo::outline::{self, Outline, Sample};
use crate::topo::pieces::{Cuts, Loops};
use crate::topo::{Body, Edge, Face, FaceId, LoopId, TopoError};
use crate::work::Halt;

/// How many proxy edges fit along the extent of the operands: the boolean
/// proxy bounds edges by the extent divided by this number.
///
/// Not a tolerance: it decides triangle size, not coincidence. ADR 0004
/// requires bounded proxy triangles because the engine's cost grows faster
/// than linearly with the number of features cutting one triangle. Twenty
/// gives 10 mm edges on the 200 mm plate of the decision-gate benchmark,
/// the fastest layout measured there (0.2 s for 400 holes against the
/// 0.5 s budget).
pub const PROXY_EDGES_PER_EXTENT: u32 = 20;

/// The triangle budget of [`TessellationSettings::new`]: 2²⁴ triangles.
///
/// Not a tolerance: a resource bound (plan section 2, bounded), about 1 GB
/// of mesh and parameter-plane data at worst.
pub const DEFAULT_TRIANGLE_BUDGET: u32 = 1 << 24;

/// The fewest segments a closed edge curve or a full turn is cut into, so
/// that consecutive samples are less than half a period apart and a closed
/// boundary is never a degenerate polygon. Not a tolerance.
const MIN_SEGMENTS_PER_TURN: u32 = 3;

/// How finely to tessellate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TessellationSettings {
    chord: ChordDeviation,
    max_edge: Option<Length>,
    triangle_budget: u32,
}

impl TessellationSettings {
    /// Tessellation within `chord`, without a size bound and with
    /// [`DEFAULT_TRIANGLE_BUDGET`].
    #[must_use]
    pub const fn new(chord: ChordDeviation) -> Self {
        Self {
            chord,
            max_edge: None,
            triangle_budget: DEFAULT_TRIANGLE_BUDGET,
        }
    }

    /// The settings of the boolean proxy (ADR 0004) for operands whose
    /// largest extent along any axis is `extent`:
    /// [`ChordDeviation::BOOLEAN_PROXY`], and edges no longer than `extent`
    /// / [`PROXY_EDGES_PER_EXTENT`].
    ///
    /// # Errors
    ///
    /// [`TessellationError::InvalidMaxEdge`] if that length is not finite
    /// or not longer than [`tol::LINEAR_RESOLUTION`].
    pub fn boolean_proxy(extent: Length) -> Result<Self, TessellationError> {
        Self::new(ChordDeviation::BOOLEAN_PROXY)
            .with_max_edge(extent / f64::from(PROXY_EDGES_PER_EXTENT))
    }

    /// These settings with no triangle edge longer than `length`.
    ///
    /// # Errors
    ///
    /// [`TessellationError::InvalidMaxEdge`] if `length` is not finite or
    /// not longer than [`tol::LINEAR_RESOLUTION`].
    pub fn with_max_edge(self, length: Length) -> Result<Self, TessellationError> {
        if length.mm().is_finite() && length > tol::LINEAR_RESOLUTION {
            Ok(Self {
                max_edge: Some(length),
                ..self
            })
        } else {
            Err(TessellationError::InvalidMaxEdge { length })
        }
    }

    /// These settings with at most `budget` triangles in the parameter
    /// planes of all faces together.
    #[must_use]
    pub const fn with_triangle_budget(self, budget: u32) -> Self {
        Self {
            triangle_budget: budget,
            ..self
        }
    }

    /// The chord deviation.
    #[must_use]
    pub const fn chord(&self) -> ChordDeviation {
        self.chord
    }

    /// The longest triangle edge allowed, if bounded.
    #[must_use]
    pub const fn max_edge(&self) -> Option<Length> {
        self.max_edge
    }

    /// The largest number of triangles.
    #[must_use]
    pub const fn triangle_budget(&self) -> u32 {
        self.triangle_budget
    }
}

/// A body's tessellation: a closed triangle mesh whose source tags are face
/// ids ([`FaceId::get`]), with the exact face normal at every triangle
/// corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Tessellation {
    mesh: TriMesh,
    normals: Vec<[Option<UnitVector3>; 3]>,
}

impl Tessellation {
    /// The mesh. Triangles wind counter-clockwise seen from outside.
    #[must_use]
    pub const fn mesh(&self) -> &TriMesh {
        &self.mesh
    }

    /// The mesh, dropping the normals: the boolean proxy.
    #[must_use]
    pub fn into_mesh(self) -> TriMesh {
        self.mesh
    }

    /// The outward face normal at each corner of each triangle, in the
    /// order of [`TriMesh::triangles`]. A vertex shared by two faces has a
    /// normal for each. `None` where the surface has no normal, at the apex
    /// of a cone.
    #[must_use]
    pub fn normals(&self) -> &[[Option<UnitVector3>; 3]] {
        &self.normals
    }
}

/// A body that cannot be tessellated, or settings that are invalid.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum TessellationError {
    /// A size bound that is not finite or not longer than
    /// [`tol::LINEAR_RESOLUTION`].
    #[error("maximum edge length {length} is not valid")]
    InvalidMaxEdge {
        /// The length given.
        length: Length,
    },
    /// The tessellation needs more triangles than the budget allows.
    #[error("the tessellation needs more than {budget} triangles")]
    TriangleBudgetExceeded {
        /// The budget.
        budget: u32,
    },
    /// A loop that cannot be traced in its face's parameter plane: one that
    /// winds around a periodic direction, or passes through two or more
    /// singular points.
    #[error("loop {loop_id:?} of face {face:?} cannot be traced in the parameter plane")]
    UnsupportedLoop {
        /// The face.
        face: FaceId,
        /// The loop.
        loop_id: LoopId,
    },
    /// A face without loops on a surface that is not closed in the way a
    /// sphere or a torus is.
    #[error("face {face:?} has no loops and its surface is not closed")]
    UnsupportedFace {
        /// The face.
        face: FaceId,
    },
    /// The parameter-plane triangulation of a face failed: its boundary
    /// crosses itself, meets itself without a shared vertex or refers to a
    /// missing entity, or refinement reached the resolution of `f64`.
    #[error("the triangulation of face {face:?} failed")]
    TriangulationFailed {
        /// The face.
        face: FaceId,
    },
    /// The body refers to a missing entity.
    #[error(transparent)]
    Topology(#[from] TopoError),
    /// A projection onto a surface failed.
    #[error(transparent)]
    Geometry(#[from] GeomError),
    /// The resulting mesh is not a closed manifold, or not a valid mesh.
    #[error(transparent)]
    Mesh(#[from] MeshError),
}

impl TessellationError {
    /// The stable code of this error, for diagnostics and documentation.
    /// Wrapped errors report their own code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidMaxEdge { .. } => "E_INVALID_MAX_EDGE",
            Self::TriangleBudgetExceeded { .. } => "E_TRIANGLE_BUDGET_EXCEEDED",
            Self::UnsupportedLoop { .. } => "E_UNSUPPORTED_LOOP",
            Self::UnsupportedFace { .. } => "E_UNSUPPORTED_FACE",
            Self::TriangulationFailed { .. } => "E_TRIANGULATION_FAILED",
            Self::Topology(error) => error.code(),
            Self::Geometry(error) => error.code(),
            Self::Mesh(error) => error.code(),
        }
    }
}

/// Tessellates `body` within `settings` into a closed triangle mesh (plan
/// section 3.1).
///
/// # Method
///
/// 1. **Edges first.** Each edge is sampled once, at parameter steps chosen
///    from its curvature so that every chord stays within
///    [`ChordDeviation::midpoint_target`] of the curve and, with a size
///    bound, no chord is longer than [`TessellationSettings::max_edge`]. A
///    vertex becomes one mesh vertex and an edge sample another, shared by
///    every face that uses it, so the mesh is watertight by construction.
///    If a later step fails because these chords are too coarse for the
///    body, such as the one chord of a flat arc that falls on the line
///    opposite, the edges of every face are cut until its chords lie apart
///    as its loops do, and the steps run once more (ADR 0037). Where that
///    cannot be done, as for loops that touch, the failure stands.
/// 2. **Loops in the parameter plane.** Each loop is traced in its face's
///    parameter plane the way the validity check traces it: its edge
///    samples are projected onto the surface and periodic parameters are
///    unwrapped by continuity. A seam's two uses land a period apart but
///    keep their shared mesh vertices. Where a loop reaches a singular
///    point (a cone apex), the trace closes along the singular line, whose
///    ends both stand for the one vertex there. A face without
///    loops (a sphere, a torus) gets the boundary of its whole parameter
///    rectangle, with sides that the periods identify sharing their mesh
///    vertices and singular rows (the poles) collapsing onto one vertex.
/// 3. **Constrained Delaunay.** The boundary is triangulated with `spade`
///    in the parameter plane, stretched along each parameter by the
///    surface's speed over the longest edge the rules allow in that
///    direction, so that the triangulation follows directions of low
///    curvature, such as the rulings of a cylinder.
///    Triangles inside the face are told from the rest by the parity of the
///    boundary segments crossed to reach them.
/// 4. **Refinement.** Rounds of splitting run until nothing fails. A
///    triangle whose centroid lies farther than the chord deviation from
///    the surface, or whose facet turns away from the surface normal at a
///    corner, has its longest interior edge split (or, with only boundary
///    edges, gets a vertex at its parameter centroid). An interior edge
///    whose chord midpoint lies farther than
///    [`ChordDeviation::midpoint_target`] from the surface is cut into
///    ⌈√(gap / target)⌉ equal pieces in the parameter plane, since the gap
///    shrinks with the square of the piece length; an edge longer than the size
///    bound is cut to fit it; an edge that spans more than a third of a
///    period, or along which the surface normal turns by more than 120°,
///    is halved, so that small solids do not fold. Each triangle is split
///    at most once per round, at its longest failing edge. A vertex joined
///    to a singular line gets its own copy of the singular point at its u,
///    so that the fan there winds in the parameter plane as on the surface.
///    New vertices are evaluated on the exact surface. Boundary segments
///    are never split: their deviation was settled by the edge sampling.
/// 5. **Shared diagonals.** Two faces that meet at two corners of each
///    other, such as the walls of a wedge thinner than the chord deviation,
///    can both take the chord between those corners as a diagonal; the
///    mesh would then use it in four triangles. Each such face is
///    triangulated again with that chord split at a vertex of its own, as
///    often as new shared diagonals appear. A face that shares no diagonal
///    keeps its triangles.
/// 6. **Output.** Triangles whose corners collapse onto one mesh vertex (at
///    a singular line) are dropped; the rest are wound counter-clockwise
///    around the face normal, tagged with their face's id, and given the
///    exact face normal at each corner (none at a singular point, where the
///    surface has no normal). The result is checked to be a closed
///    manifold.
///
/// The midpoint test bounds the gap between each flat triangle and its
/// patch of surface by the chord deviation where that gap is quadratic (see
/// [`ChordDeviation::midpoint_target`]); the centroid test catches the
/// higher-order excess of strongly curved patches. Along a boundary, the
/// face's surface follows the edge curve within the same order for the analytic
/// surfaces, where boundary curves are lines or parameter lines; for
/// general trimmed faces this is a second-order estimate.
///
/// # Limitations
///
/// A loop through two or more singular points (such as a lune from pole to
/// pole) cannot be traced without parameter-space curves (ADR 0006) and is
/// reported as [`TessellationError::UnsupportedLoop`]. A sphere gets about
/// five times the triangles of an ideal tessellation, because its
/// latitude-longitude parameters crowd the poles. ADR 0007 records the
/// design.
///
/// # Errors
///
/// - [`TessellationError::TriangleBudgetExceeded`] past the budget, as soon
///   as the triangles made so far, those outside the faces included, pass
///   it.
/// - [`TessellationError::UnsupportedLoop`],
///   [`TessellationError::UnsupportedFace`] or
///   [`TessellationError::TriangulationFailed`] for faces the method does
///   not handle; a body that passes [`Body::check`] and has no loop through
///   two singular points does not cause them.
/// - [`TessellationError::Mesh`] if the result is not a closed manifold.
/// - [`TessellationError::Topology`] or [`TessellationError::Geometry`]
///   for a body with missing entities or a failing projection.
pub fn tessellate(
    body: &Body,
    settings: &TessellationSettings,
) -> Result<Tessellation, TessellationError> {
    tessellate_while(body, settings, &|| Ok(()))
}

/// How many triangles are visited or vertices inserted between two calls of
/// the check of [`tessellate_while`]: rare enough to cost nothing.
pub(crate) const WORK_PER_CHECK: u32 = 1 << 10;

/// [`tessellate`], which asks `check` every [`WORK_PER_CHECK`] steps, before
/// every face and before the final check of the mesh whether to go on, and
/// ends with its error if not.
pub(crate) fn tessellate_while<E: From<TessellationError>>(
    body: &Body,
    settings: &TessellationSettings,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<Tessellation, E> {
    let mut cuts: Cuts = Vec::new();
    let ended = |halt| match halt {
        Halt::Failed(error) => E::from(error),
        Halt::Stopped(error) => error,
    };
    let check = || check().map_err(Halt::Stopped);
    match tessellate_at(body, settings, &mut cuts, &check) {
        Err(Halt::Failed(
            error @ (TessellationError::TriangulationFailed { .. } | TessellationError::Mesh(_)),
        )) => {
            let before: usize = cuts.iter().map(Vec::len).sum();
            for (_, face) in body.faces() {
                if let Some(surface) = body.surfaces().get(face.surface()) {
                    let loops = Loops {
                        body,
                        face,
                        surface,
                    };
                    let (_, apart) = loops
                        .separate(&mut cuts, true, settings.triangle_budget, &check)
                        .map_err(ended)?;
                    if !apart {
                        return Err(error.into());
                    }
                }
            }
            if cuts.iter().map(Vec::len).sum::<usize>() == before {
                return Err(error.into());
            }
            match tessellate_at(body, settings, &mut cuts, &check) {
                // The cuts did not help, and the error without them is about
                // the body as the caller knows it.
                Err(Halt::Failed(
                    TessellationError::TriangulationFailed { .. } | TessellationError::Mesh(_),
                )) => Err(error.into()),
                result => result.map_err(ended),
            }
        }
        result => result.map_err(ended),
    }
}

/// Tessellates `body` with its edges cut at `cuts`, which is filled in as the
/// settings say for the edges that it does not hold yet.
fn tessellate_at<E: From<TessellationError>>(
    body: &Body,
    settings: &TessellationSettings,
    cuts: &mut Cuts,
    check: &dyn Fn() -> Result<(), E>,
) -> Result<Tessellation, E> {
    let mut out = Output {
        check,
        work: Cell::new(0),
        settings: *settings,
        positions: body.vertices().map(|(_, v)| v.point()).collect(),
        triangles: Vec::new(),
        tags: Vec::new(),
        normals: Vec::new(),
    };
    // Both rails of a ruled flank need the same angular bound. A coarse
    // root chord cannot be refined once its neighbouring faces share it.
    let screw_radius = body
        .surfaces()
        .iter()
        .filter_map(|(_, s)| match s {
            Surface::Screw(flank) => Some(flank.outer),
            _ => None,
        })
        .fold(0.0, f64::max);
    let mut edge_samples = Vec::new();
    for (id, edge) in body.edges() {
        if cuts.len() <= id.get() as usize {
            cuts.push(out.edge_cuts(edge, screw_radius)?);
        }
        let samples = out.sample_edge(edge, &cuts[id.get() as usize])?;
        edge_samples.push(samples);
    }
    let mut faces = Vec::new();
    let none = BTreeSet::new();
    for (id, face) in body.faces() {
        let surface = body.surfaces().get(face.surface()).ok_or_else(|| {
            TessellationError::from(TopoError::UnknownSurface {
                surface: face.surface(),
            })
        })?;
        let loops = if face.loops().is_empty() {
            out.closed_boundary(id, surface)?
        } else {
            out.loop_boundaries(body, id, face, surface, &edge_samples)?
        };
        out.triangulate(id, face.sense(), surface, &loops, &none)?;
        faces.push((id, face.sense(), surface, loops));
    }
    // Faces that meet at two corners of each other can both take the
    // chord between them as a diagonal, as the walls of a wedge thinner
    // than the chord deviation do: the mesh would use it four times. Each
    // such face is triangulated again with the chord split at a vertex of
    // its own, until no face shares a diagonal.
    let mut chords: BTreeMap<u32, BTreeSet<(u32, u32)>> = BTreeMap::new();
    loop {
        let shared = out.shared_diagonals()?;
        if shared.is_empty() {
            break;
        }
        let mut again = BTreeSet::new();
        for (tag, chord) in shared {
            if chords.entry(tag).or_default().insert(chord) {
                again.insert(tag);
            }
        }
        if again.is_empty() {
            break;
        }
        out.drop_faces(&again);
        for (id, sense, surface, loops) in &faces {
            if again.contains(&id.get()) {
                out.triangulate(*id, *sense, surface, loops, &chords[&id.get()])?;
            }
        }
    }
    check()?;
    let mesh = TriMesh::new(out.positions, out.triangles, out.tags)
        .and_then(|mesh| mesh.check_closed_manifold().map(|()| mesh))
        .map_err(TessellationError::from)?;
    Ok(Tessellation {
        mesh,
        normals: out.normals,
    })
}

/// A point of a face's boundary in the parameter plane.
#[derive(Clone, Copy, Debug)]
struct Boundary {
    /// The unwrapped parameters.
    uv: [f64; 2],
    /// The mesh vertex.
    index: u32,
    /// Whether the point lies on a singular line, where every point is the
    /// same mesh vertex.
    singular: bool,
}

/// The points that cut the edge from `a` to `b` into equal `pieces` in the
/// parameter plane.
fn between(a: PlaneVertex, b: PlaneVertex, pieces: u32) -> impl Iterator<Item = [f64; 2]> {
    (1..pieces).map(move |k| {
        let t = f64::from(k) / f64::from(pieces);
        [0, 1].map(|i| a.uv[i] + (b.uv[i] - a.uv[i]) * t)
    })
}

/// A vertex of the parameter-plane triangulation.
#[derive(Clone, Copy, Debug)]
struct PlaneVertex {
    /// The scaled position the triangulation works on.
    position: Point2<f64>,
    /// The surface parameters.
    uv: [f64; 2],
    /// The mesh vertex.
    index: u32,
    /// Whether the vertex is a copy of a singular point.
    singular: bool,
}

impl HasPosition for PlaneVertex {
    type Scalar = f64;

    fn position(&self) -> Point2<f64> {
        self.position
    }
}

type Plane = ConstrainedDelaunayTriangulation<PlaneVertex>;

/// A diagonal between two mesh vertices, with the tag of its face.
type Diagonal = (u32, (u32, u32));

/// The mesh under construction.
struct Output<'a, E> {
    check: &'a dyn Fn() -> Result<(), E>,
    /// The steps so far, wrapping.
    work: Cell<u32>,
    settings: TessellationSettings,
    positions: Vec<Point3>,
    triangles: Vec<[u32; 3]>,
    tags: Vec<SourceTag>,
    normals: Vec<[Option<UnitVector3>; 3]>,
}

impl<E: From<TessellationError>> Output<'_, E> {
    /// Counts a step of the work and asks now and then whether to go
    /// on.
    fn step(&self) -> Result<(), E> {
        self.work.set(self.work.get().wrapping_add(1));
        if self.work.get().is_multiple_of(WORK_PER_CHECK) {
            (self.check)()?;
        }
        Ok(())
    }

    fn budget_error(&self) -> TessellationError {
        TessellationError::TriangleBudgetExceeded {
            budget: self.settings.triangle_budget,
        }
    }

    /// Compares the mesh vertices, with `more` to come, with the budget. A
    /// closed mesh has at least as many triangles as vertices. Only before
    /// any face is triangulated again, which leaves unused vertices behind.
    fn check_samples(&self, more: usize) -> Result<(), TessellationError> {
        if self.positions.len() + more > self.settings.triangle_budget as usize {
            return Err(self.budget_error());
        }
        Ok(())
    }

    /// Adds a mesh vertex.
    fn push(&mut self, point: Point3) -> Result<u32, TessellationError> {
        let index = u32::try_from(self.positions.len()).map_err(|_| self.budget_error())?;
        self.positions.push(point);
        Ok(index)
    }

    fn point(&self, index: u32) -> Point3 {
        self.positions[index as usize]
    }

    /// `count` rounded up to a whole number of steps, at least one.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is checked to be finite and within 1..=budget first"
    )]
    fn steps(&self, count: f64) -> Result<u32, TessellationError> {
        let rounded = libm::ceil(count);
        if !rounded.is_finite() || rounded > f64::from(self.settings.triangle_budget) {
            return Err(self.budget_error());
        }
        Ok((rounded as u32).max(1))
    }

    /// Steps along a curve whose radius of curvature is at least `radius`
    /// and whose speed is at most `speed`, over a parameter span of `span`.
    fn arc_steps(
        &self,
        radius: f64,
        speed: f64,
        span: f64,
        closed: bool,
    ) -> Result<u32, TessellationError> {
        let target = self.settings.chord.midpoint_target().mm();
        let largest = TAU / f64::from(MIN_SEGMENTS_PER_TURN);
        // The turning angle whose chord on a circle of `radius` has sagitta
        // `target`.
        let angle = if target < radius {
            (2.0 * libm::acos(1.0 - target / radius)).min(largest)
        } else {
            largest
        };
        let mut steps = self.steps(span * speed / (angle * radius))?;
        if let Some(max) = self.settings.max_edge {
            steps = steps.max(self.steps(span * speed / max.mm())?);
        }
        if closed {
            steps = steps.max(MIN_SEGMENTS_PER_TURN);
        }
        Ok(steps)
    }

    /// Steps along a straight segment of `length`.
    fn line_steps(&self, length: f64) -> Result<u32, TessellationError> {
        match self.settings.max_edge {
            Some(max) => self.steps(length / max.mm()),
            None => Ok(1),
        }
    }

    /// The parameters at which the settings cut `edge`, with both ends.
    fn edge_cuts(&self, edge: &Edge, screw_radius: f64) -> Result<Vec<f64>, TessellationError> {
        let range = edge.range();
        let (start, end) = (range.start, range.end);
        let span = end - start;
        let closed = edge.start() == edge.end();
        Ok(match edge.curve() {
            Curve::Helix(h) => {
                let angle =
                    libm::sqrt(4. * self.settings.chord.length().mm() / h.radius.max(screw_radius))
                        .min(TAU / f64::from(MIN_SEGMENTS_PER_TURN));
                let steps = self
                    .steps(span / angle)?
                    .max(self.line_steps(span * libm::hypot(h.radius, h.rise))?);
                uniform(start, end, steps)
            }
            Curve::Line(_) => uniform(start, end, self.line_steps(span)?),
            Curve::Circle(circle) => {
                let r = circle.radius().mm();
                uniform(start, end, self.arc_steps(r, r, span, closed)?)
            }
            Curve::Ellipse(ellipse) => {
                let (a, b) = (ellipse.major_radius().mm(), ellipse.minor_radius().mm());
                uniform(start, end, self.arc_steps(b * b / a, a, span, closed)?)
            }
            Curve::Polyline(polyline) => {
                // Sample every corner, and split each segment for the size
                // bound.
                let mut breaks = vec![start];
                breaks.extend(
                    (0..polyline.points().len())
                        .filter_map(|i| u32::try_from(i).ok())
                        .map(f64::from)
                        .filter(|&t| t > start && t < end),
                );
                breaks.push(end);
                let mut parameters = vec![start];
                for pair in breaks.windows(2) {
                    let length = edge
                        .curve()
                        .point(pair[0])
                        .distance(edge.curve().point(pair[1]));
                    let piece = uniform(pair[0], pair[1], self.line_steps(length.mm())?);
                    parameters.extend_from_slice(&piece[1..]);
                    self.check_samples(parameters.len() - 2)?;
                }
                parameters
            }
            Curve::Intersection(curve) => {
                // Sample every point of the curve, and split each segment
                // for the chord deviation, taking the radius of curvature
                // from the segment's sagitta, and for the size bound.
                // A closed curve's range may run past its domain's end:
                // its points recur every period.
                let mut breaks = vec![start];
                let mut corner = start.floor() + 1.0;
                while corner < end {
                    breaks.push(corner);
                    corner += 1.0;
                }
                breaks.push(end);
                let mut parameters = vec![start];
                for pair in breaks.windows(2) {
                    let (a, b) = (curve.point(pair[0]), curve.point(pair[1]));
                    let length = a.distance(b).mm();
                    let middle = (a.to_mm_dvec3() + b.to_mm_dvec3()) / 2.0;
                    let sagitta = curve
                        .point(f64::midpoint(pair[0], pair[1]))
                        .to_mm_dvec3()
                        .distance(middle);
                    let span = pair[1] - pair[0];
                    let steps = if sagitta > 0.0 {
                        let radius = length * length / (8.0 * sagitta);
                        self.arc_steps(radius, length / span, span, false)?
                            .max(self.line_steps(length)?)
                    } else {
                        self.line_steps(length)?
                    };
                    let piece = uniform(pair[0], pair[1], steps);
                    parameters.extend_from_slice(&piece[1..]);
                    self.check_samples(parameters.len() - 2)?;
                }
                parameters
            }
        })
    }

    /// The mesh vertices along `edge`, cut at `parameters`, from its start
    /// vertex to its end vertex.
    fn sample_edge(
        &mut self,
        edge: &Edge,
        parameters: &[f64],
    ) -> Result<Vec<u32>, TessellationError> {
        let first = edge.start().get();
        let last = edge.end().get();
        self.check_samples(parameters.len() - 2)?;
        let mut indices = vec![first];
        for &t in &parameters[1..parameters.len() - 1] {
            indices.push(self.push(edge.curve().point(t))?);
        }
        indices.push(last);
        Ok(indices)
    }

    /// The boundary of a face with loops, one polygon per loop, outer
    /// first.
    fn loop_boundaries(
        &mut self,
        body: &Body,
        id: FaceId,
        face: &Face,
        surface: &Surface,
        edge_samples: &[Vec<u32>],
    ) -> Result<Vec<Vec<Boundary>>, TessellationError> {
        let periods = outline::periods(surface);
        let mut loops: Vec<Vec<Boundary>> = Vec::new();
        for &loop_id in face.loops() {
            let missing = TessellationError::TriangulationFailed { face: id };
            let lp = body.boundary(loop_id).ok_or(missing.clone())?;
            let mut indices = Vec::new();
            for &coedge_id in lp.coedges() {
                let coedge = body.coedge(coedge_id).ok_or(missing.clone())?;
                let samples = edge_samples
                    .get(coedge.edge().get() as usize)
                    .ok_or(missing.clone())?;
                // The end of a coedge is the start of the next one.
                match coedge.sense() {
                    Sense::Same => indices.extend_from_slice(&samples[..samples.len() - 1]),
                    Sense::Opposite => indices.extend(samples[1..].iter().rev()),
                }
            }
            let mut samples = Vec::with_capacity(indices.len());
            for &index in &indices {
                let projection = surface.project(self.point(index))?;
                samples.push(Sample::on(surface, projection.u, projection.v));
            }
            let corners = match outline::outline(&samples, periods) {
                Outline::Polygon(corners) => corners,
                Outline::Winds | Outline::Undetermined => {
                    return Err(TessellationError::UnsupportedLoop { face: id, loop_id });
                }
            };
            loops.push(
                corners
                    .iter()
                    .map(|c| Boundary {
                        uv: c.at,
                        index: indices[c.sample],
                        singular: samples[c.sample].singular,
                    })
                    .collect(),
            );
        }
        if let Some((outer, holes)) = loops.split_first_mut() {
            for hole in holes {
                align(outer, hole, periods);
            }
        }
        Ok(loops)
    }

    /// The boundary of a face without loops: the rectangle of the whole
    /// parameter domain. Sides that a period identifies share their mesh
    /// vertices; a side on a singular line collapses onto one vertex.
    fn closed_boundary(
        &mut self,
        id: FaceId,
        surface: &Surface,
    ) -> Result<Vec<Vec<Boundary>>, TessellationError> {
        let (du, dv) = (surface.domain_u(), surface.domain_v());
        let Some(period_u) = du.period() else {
            return Err(TessellationError::UnsupportedFace { face: id });
        };
        let (u0, v0, v1) = (du.start(), dv.start(), dv.end());
        let periodic_v = dv.period().is_some();
        let singular_ends =
            Sample::on(surface, u0, v0).singular && Sample::on(surface, u0, v1).singular;
        if !(periodic_v || singular_ends) || !(v1 - v0).is_finite() {
            return Err(TessellationError::UnsupportedFace { face: id });
        }
        let [speed_u, speed_v] = max_speeds(surface, [u0, u0 + period_u], [v0, v1]);
        let nu = self.arc_steps(speed_u, speed_u, period_u, true)?;
        let nv = self.arc_steps(speed_v, speed_v, v1 - v0, periodic_v)?;
        let at = |ku: u32, kv: u32| {
            [
                u0 + period_u * f64::from(ku) / f64::from(nu),
                v0 + (v1 - v0) * f64::from(kv) / f64::from(nv),
            ]
        };
        // Mesh vertices of the identified boundary: one row along v0 (also
        // v1 when v is periodic), one column along u0 (also u0 + period).
        let (bottom, top) = if periodic_v {
            let corner = self.push(surface.point(u0, v0))?;
            (corner, corner)
        } else {
            (
                self.push(surface.point(u0, v0))?,
                self.push(surface.point(u0, v1))?,
            )
        };
        let mut row = vec![bottom];
        if periodic_v {
            for ku in 1..nu {
                let [u, v] = at(ku, 0);
                row.push(self.push(surface.point(u, v))?);
            }
        }
        let mut column = vec![bottom];
        for kv in 1..nv {
            let [u, v] = at(0, kv);
            column.push(self.push(surface.point(u, v))?);
        }
        column.push(top);
        let row_index = |ku: u32, kv: u32| {
            if periodic_v {
                row[(ku % nu) as usize]
            } else if kv == 0 {
                bottom
            } else {
                top
            }
        };
        let mut points = Vec::new();
        let mut add = |ku: u32, kv: u32, index: u32| {
            points.push(Boundary {
                uv: at(ku, kv),
                index,
                singular: !periodic_v && (kv == 0 || kv == nv),
            });
        };
        // Counter-clockwise: along v0, up u0 + period, back along v1, down u0.
        for ku in 0..nu {
            add(ku, 0, row_index(ku, 0));
        }
        for kv in 0..nv {
            add(nu, kv, column[kv as usize]);
        }
        for ku in (1..=nu).rev() {
            add(ku, nv, row_index(ku, nv));
        }
        for kv in (1..=nv).rev() {
            add(0, kv, column[kv as usize]);
        }
        Ok(vec![points])
    }

    /// How to split a triangle that folds over against the surface, or whose
    /// centroid lies farther than `deviation` from it, given its edges in
    /// order with their keys and whether each is on the boundary: at its
    /// longest interior edge, or at its parameter centroid if every edge is
    /// on the boundary. The midpoint test alone bounds the gap where it is
    /// quadratic; the centroid catches the higher-order excess of strongly
    /// curved patches, which peaks there, and the fold test catches coarse
    /// triangles on small solids whose facet turns away from the surface.
    /// Collapsed triangles are left alone: they are dropped from the output.
    fn centroid_split(
        &self,
        surface: &Surface,
        edges: &[([PlaneVertex; 2], usize, bool); 3],
        rules: &Rules,
    ) -> Result<Option<CentroidSplit>, TessellationError> {
        let corners = edges.map(|(ends, _, _)| ends[0]);
        let [a, b, c] = corners.map(|v| v.index);
        if a == b || b == c || c == a {
            return Ok(None);
        }
        let points = corners.map(|v| self.point(v.index).to_mm_dvec3());
        let centroid = Point3::from_mm_dvec3((points[0] + points[1] + points[2]) / 3.0);
        // The corners run counter-clockwise in the parameter plane, so the
        // facet faces the way of the surface's own normal, turned by less
        // than the angle of a segment of a curve. A facet may stand
        // perpendicular to the surface at a corner of a coarse boundary
        // chord; one turned further is folded over.
        // Where the triangle is lower than the resolution, the direction of
        // the facet is only rounding, and no split would ever mend it.
        let facet = (points[1] - points[0]).cross(points[2] - points[0]);
        let base = (0..3).fold(0.0_f64, |most, i| {
            most.max(points[i].distance(points[(i + 1) % 3]))
        });
        let folded = facet.length() > base * tol::LINEAR_RESOLUTION.mm()
            && corners.iter().any(|v| {
                surface
                    .normal(v.uv[0], v.uv[1])
                    .is_ok_and(|n| n.to_dvec3().dot(facet) < rules.min_turn_cos * facet.length())
            });
        let close = surface.project(centroid)?.point.distance(centroid).mm() <= rules.deviation;
        if close && !folded {
            return Ok(None);
        }
        let length =
            |[p, q]: [PlaneVertex; 2]| self.point(p.index).distance(self.point(q.index)).mm();
        let longest = edges
            .iter()
            .filter(|&&(_, _, boundary)| !boundary)
            .max_by(|x, y| length(x.0).total_cmp(&length(y.0)));
        Ok(Some(match longest {
            Some(&(_, key, _)) if close => CentroidSplit::Unfold(key),
            Some(&(_, key, _)) => CentroidSplit::Edge(key),
            None => CentroidSplit::Centroid(
                [0, 1].map(|i| (corners[0].uv[i] + corners[1].uv[i] + corners[2].uv[i]) / 3.0),
            ),
        }))
    }

    /// Triangulates the face bounded by `loops` and appends its triangles.
    fn triangulate(
        &mut self,
        id: FaceId,
        sense: Sense,
        surface: &Surface,
        loops: &[Vec<Boundary>],
        chords: &BTreeSet<(u32, u32)>,
    ) -> Result<(), E> {
        (self.check)()?;
        let rules = Rules::new(&self.settings, surface);
        let mut face = FacePlane::new(id, surface, loops, &rules, self)?;
        while self.refine(&mut face, &rules, chords)? {}
        self.emit(&face, sense)
    }

    /// The diagonals that a face shares with another, as `(face tag, chord)`
    /// with the chord's mesh vertices in increasing order: a directed edge
    /// of more than one triangle that runs inside the face, where its
    /// triangles also use it the other way.
    fn shared_diagonals(&self) -> Result<Vec<Diagonal>, E> {
        let mut uses: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
        for (&[a, b, c], tag) in self.triangles.iter().zip(&self.tags) {
            self.step()?;
            for edge in [(a, b), (b, c), (c, a)] {
                uses.entry(edge).or_default().push(tag.get());
            }
        }
        let mut shared = BTreeSet::new();
        for (&(a, b), tags) in &uses {
            if tags.len() < 2 {
                continue;
            }
            let back = uses.get(&(b, a)).map_or(&[][..], Vec::as_slice);
            for &tag in tags {
                if back.contains(&tag) {
                    shared.insert((tag, (a.min(b), a.max(b))));
                }
            }
        }
        Ok(shared.into_iter().collect())
    }

    /// Removes the triangles of the faces tagged `tags`.
    fn drop_faces(&mut self, tags: &BTreeSet<u32>) {
        let keep: Vec<bool> = self.tags.iter().map(|t| !tags.contains(&t.get())).collect();
        let kept = |k: &usize| keep[*k];
        self.triangles = (0..keep.len())
            .filter(kept)
            .map(|k| self.triangles[k])
            .collect();
        self.normals = (0..keep.len())
            .filter(kept)
            .map(|k| self.normals[k])
            .collect();
        self.tags = (0..keep.len()).filter(kept).map(|k| self.tags[k]).collect();
    }

    /// Compares the triangles so far, with those of `face`, with the budget.
    fn check_size(&self, face: &FacePlane) -> Result<(), TessellationError> {
        let triangles = self.triangles.len() + face.plane.num_inner_faces();
        if triangles > self.settings.triangle_budget as usize {
            return Err(self.budget_error());
        }
        Ok(())
    }

    /// Runs one round of refinement over the triangles inside the face:
    /// splits every triangle and edge that fails a rule and aligns the fans
    /// at singular points. Returns whether it added anything.
    fn refine(
        &mut self,
        face: &mut FacePlane,
        rules: &Rules,
        chords: &BTreeSet<(u32, u32)>,
    ) -> Result<bool, E> {
        let surface = face.surface;
        self.check_size(face)?;
        let inside = interior(&face.plane);
        let mut visited = vec![false; face.plane.num_undirected_edges()];
        let mut forced = vec![false; face.plane.num_undirected_edges()];
        let mut folded = forced.clone();
        let mut splits = Vec::new();
        let mut aligned = Vec::new();
        let mut failing = Vec::new();
        for triangle in face.plane.inner_faces() {
            if !inside[triangle.fix().index()] {
                continue;
            }
            self.step()?;
            let edges = triangle.adjacent_edges().map(|edge| {
                let ends = [edge.from(), edge.to()].map(|v| *v.data());
                let key = edge.as_undirected().fix();
                (ends, key.index(), face.plane.is_constraint_edge(key))
            });
            match self.centroid_split(surface, &edges, rules)? {
                Some(CentroidSplit::Edge(key)) => forced[key] = true,
                Some(CentroidSplit::Unfold(key)) => folded[key] = true,
                Some(CentroidSplit::Centroid(uv)) => splits.push(uv),
                None => {}
            }
        }
        for triangle in face.plane.inner_faces() {
            if !inside[triangle.fix().index()] {
                continue;
            }
            self.step()?;
            for edge in triangle.adjacent_edges() {
                let undirected = edge.as_undirected();
                let key = undirected.fix().index();
                if visited[key] || face.plane.is_constraint_edge(undirected.fix()) {
                    continue;
                }
                visited[key] = true;
                let [a, b] = [edge.from(), edge.to()].map(|v| *v.data());
                // A vertex joined to a singular line gets a copy of the
                // singular point at its own u, so that the triangles of the
                // fan there wind in the parameter plane as they do on the
                // surface.
                for (pole, other) in [(a, b), (b, a)] {
                    if pole.singular
                        && !other.singular
                        && let Some(v) = face.rows.at(pole.index, other.uv[0])
                        && face.copies.insert((pole.index, other.uv[0].to_bits()))
                    {
                        aligned.push(face.vertex([other.uv[0], v], pole.index, true));
                    }
                }
                let chord = chords.contains(&(a.index.min(b.index), a.index.max(b.index)));
                let mut pieces = self.pieces(surface, rules, [a, b], forced[key] || chord)?;
                // Between triangles that are flat in the parameter plane, the
                // middle of an edge can already be a vertex. A cut there
                // unfolds nothing, in any round.
                if pieces == 1 && folded[key] && !between(a, b, 2).all(|uv| face.has(uv)) {
                    pieces = 2;
                }
                if pieces > 1 {
                    let length = self.point(a.index).distance(self.point(b.index)).mm();
                    let sides = [edge.face(), edge.rev().face()].map(|f| f.fix().index());
                    failing.push((length, key, sides, [a, b], pieces));
                }
            }
        }
        // Each triangle is split at most once per round, at its longest
        // failing edge: splitting all of them at once would also split the
        // diagonals between edges that the next triangulation drops anyway.
        failing.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
        let mut touched = vec![false; inside.len()];
        let mut cuts = Vec::new();
        for (_, _, sides, [a, b], pieces) in failing {
            if sides.iter().any(|&f| inside[f] && touched[f]) {
                continue;
            }
            for f in sides {
                touched[f] = true;
            }
            cuts.push(([a, b], pieces));
        }
        if splits.is_empty() && cuts.is_empty() && aligned.is_empty() {
            return Ok(false);
        }
        let before = face.plane.num_vertices();
        // Each copy lands on its singular line and splits one boundary
        // segment there, which is harmless: both halves collapse onto the
        // same vertex.
        for copy in aligned {
            face.plane.insert(copy).map_err(|_| face.failed())?;
            self.check_size(face)?;
        }
        // A copy may coincide with a point already on the line, which spade
        // keeps once.
        let with_copies = face.plane.num_vertices();
        face.constraints += with_copies - before;
        let stalled = !(splits.is_empty() && cuts.is_empty());
        // Made one at a time: a round can cut few edges into very many
        // pieces. No insertion removes a triangle, so a face that is too
        // large now would also be at the start of the next round.
        let along = cuts
            .into_iter()
            .flat_map(|([a, b], pieces)| between(a, b, pieces));
        for uv in splits.into_iter().chain(along) {
            self.step()?;
            let point = surface.point(uv[0], uv[1]);
            let index = self.push(point)?;
            let vertex = face.vertex(uv, index, false);
            face.plane.insert(vertex).map_err(|_| face.failed())?;
            self.check_size(face)?;
        }
        // Splits that land on the boundary, or add nothing, mean the
        // triangulation has reached the resolution of `f64`.
        if (stalled && face.plane.num_vertices() == with_copies)
            || face.plane.num_constraints() != face.constraints
        {
            return Err(face.failed().into());
        }
        Ok(true)
    }

    /// Into how many equal pieces in the parameter plane to cut the interior
    /// edge `ends`, one if it passes every rule.
    fn pieces(
        &self,
        surface: &Surface,
        rules: &Rules,
        [a, b]: [PlaneVertex; 2],
        forced: bool,
    ) -> Result<u32, TessellationError> {
        let (pa, pb) = (self.point(a.index), self.point(b.index));
        let chord_mid = Point3::from_mm_dvec3(0.5 * (pa.to_mm_dvec3() + pb.to_mm_dvec3()));
        let gap = if let Surface::Screw(screw) = surface {
            // Taylor remainder in barycentric coordinates. Each vertex
            // pair contributes at most R du²/2 + |du dv| times the product
            // of its weights. The three products sum to at most 1/3.
            let du = (a.uv[0] - b.uv[0]).abs();
            let dv = (a.uv[1] - b.uv[1]).abs();
            (screw.outer * du * du / 2. + du * dv) / 3.
        } else {
            surface.project(chord_mid)?.point.distance(chord_mid).mm()
        };
        let length = pa.distance(pb).mm();
        // No edge spans more than a segment's share of a period, so none
        // joins two copies of one seam vertex or wraps the long way around.
        // At a singular copy u is arbitrary.
        let wraps = (0..2).any(|i| {
            rules.periods[i].is_some_and(|period| {
                (i == 1 || !(a.singular || b.singular))
                    && (a.uv[i] - b.uv[i]).abs() * f64::from(MIN_SEGMENTS_PER_TURN) > period
            })
        });
        // However large the deviation, the surface turns by at most the
        // angle of a segment of a curve per edge, so that no edge cuts
        // across a small solid.
        let bent = match (
            surface.normal(a.uv[0], a.uv[1]),
            surface.normal(b.uv[0], b.uv[1]),
        ) {
            (Ok(na), Ok(nb)) => na.dot(nb) < rules.min_turn_cos,
            _ => false,
        };
        // The gap grows with the square of the length: cut a failing edge
        // into pieces short enough at once.
        let mut pieces = if gap > rules.target {
            self.steps(libm::sqrt(gap / rules.target))?.max(2)
        } else if wraps || bent || forced {
            2
        } else {
            1
        };
        if let Some(max) = rules.max_edge {
            pieces = pieces.max(self.steps(length / max)?);
        }
        Ok(pieces)
    }

    /// Appends the triangles inside the face, wound and with normals as the
    /// face's sense says, dropping the ones collapsed onto a singular point.
    fn emit(&mut self, face: &FacePlane, sense: Sense) -> Result<(), E> {
        let inside = interior(&face.plane);
        let tag = SourceTag::new(face.id.get());
        for triangle in face.plane.inner_faces() {
            if !inside[triangle.fix().index()] {
                continue;
            }
            self.step()?;
            let corners = triangle.vertices().map(|v| *v.data());
            let [a, b, c] = corners.map(|v| v.index);
            if a == b || b == c || c == a {
                continue;
            }
            let ordered = match sense {
                Sense::Same => corners,
                Sense::Opposite => [corners[0], corners[2], corners[1]],
            };
            let mut normals = [None; 3];
            for (normal, vertex) in normals.iter_mut().zip(&ordered) {
                *normal = match face.surface.normal(vertex.uv[0], vertex.uv[1]) {
                    Ok(n) => Some(if sense == Sense::Same { n } else { -n }),
                    Err(GeomError::SingularPoint { .. }) => None,
                    Err(error) => return Err(TessellationError::from(error).into()),
                };
            }
            self.triangles.push(ordered.map(|v| v.index));
            self.tags.push(tag);
            self.normals.push(normals);
        }
        Ok(())
    }
}

/// The refinement rules of one face, from the settings and its surface.
struct Rules {
    /// Largest distance from the midpoint of an edge to the surface.
    target: f64,
    /// Largest distance from the centroid of a triangle to the surface.
    deviation: f64,
    /// Longest edge, if bounded.
    max_edge: Option<f64>,
    /// Cosine of the largest turn of the normal along one edge.
    min_turn_cos: f64,
    /// Periods of the surface in u and v.
    periods: [Option<f64>; 2],
}

impl Rules {
    fn new(settings: &TessellationSettings, surface: &Surface) -> Self {
        Self {
            target: settings.chord.midpoint_target().mm(),
            deviation: settings.chord.length().mm(),
            max_edge: settings.max_edge.map(Length::mm),
            min_turn_cos: libm::cos(TAU / f64::from(MIN_SEGMENTS_PER_TURN)),
            periods: outline::periods(surface),
        }
    }
}

/// A face's constrained triangulation in its parameter plane, stretched so
/// that unit lengths there roughly match the longest edges the rules allow
/// in each direction on the surface (see [`plane_scale`]).
struct FacePlane<'a> {
    id: FaceId,
    surface: &'a Surface,
    /// The factors by which u and v are scaled in the plane.
    scale: [f64; 2],
    plane: Plane,
    /// The number of boundary segments the plane must keep constrained.
    constraints: usize,
    rows: SingularRows,
    /// The singular points already placed, by vertex and the bits of u.
    copies: BTreeSet<(u32, u64)>,
}

impl<'a> FacePlane<'a> {
    /// Inserts the boundary of the face bounded by `loops` and constrains its
    /// segments, within the budget and the check of `out`.
    fn new<E: From<TessellationError>>(
        id: FaceId,
        surface: &'a Surface,
        loops: &[Vec<Boundary>],
        rules: &Rules,
        out: &Output<'_, E>,
    ) -> Result<Self, E> {
        let uvs: Vec<[f64; 2]> = loops.iter().flatten().map(|b| b.uv).collect();
        let scale = plane_scale(surface, &uvs, rules);
        let mut face = Self {
            id,
            surface,
            scale,
            plane: Plane::new(),
            constraints: 0,
            rows: SingularRows::new(loops),
            copies: loops
                .iter()
                .flatten()
                .filter(|b| b.singular)
                .map(|b| (b.index, b.uv[0].to_bits()))
                .collect(),
        };
        if !(scale[0] > 0.0 && scale[1] > 0.0) {
            return Err(face.failed().into());
        }
        // The mesh vertex at each vertex of the plane, by handle index.
        let mut placed: Vec<u32> = Vec::with_capacity(uvs.len());
        for points in loops {
            let mut handles = Vec::with_capacity(points.len());
            for b in points {
                let before = face.plane.num_vertices();
                let vertex = face.vertex(b.uv, b.index, b.singular);
                let handle = face.plane.insert(vertex).map_err(|_| face.failed())?;
                if face.plane.num_vertices() > before {
                    placed.push(b.index);
                } else if placed.get(handle.index()) != Some(&b.index) {
                    // The same parameters at two vertices of the body. One
                    // vertex may come twice: there the boundary touches
                    // itself.
                    return Err(face.failed().into());
                }
                out.step()?;
                out.check_size(&face)?;
                handles.push(handle);
            }
            for (k, &from) in handles.iter().enumerate() {
                let to = handles[(k + 1) % handles.len()];
                let added = face.plane.try_add_constraint(from, to);
                if added.is_empty() {
                    return Err(face.failed().into());
                }
                face.constraints += added.len();
            }
        }
        if face.plane.num_constraints() != face.constraints {
            return Err(face.failed().into());
        }
        Ok(face)
    }

    fn failed(&self) -> TessellationError {
        TessellationError::TriangulationFailed { face: self.id }
    }

    /// Whether the plane has a vertex at `uv`.
    fn has(&self, uv: [f64; 2]) -> bool {
        let at = self.vertex(uv, 0, false).position;
        matches!(self.plane.locate(at), PositionInTriangulation::OnVertex(_))
    }

    /// A vertex of the plane. Underflow mitigation only zeroes scaled
    /// coordinates below 2^-142; the parameters evaluated on the surface are
    /// kept as they are.
    fn vertex(&self, uv: [f64; 2], index: u32, singular: bool) -> PlaneVertex {
        PlaneVertex {
            position: spade::mitigate_underflow(Point2::new(
                uv[0] * self.scale[0],
                uv[1] * self.scale[1],
            )),
            uv,
            index,
            singular,
        }
    }
}

/// Where [`Output::centroid_split`] splits a triangle.
enum CentroidSplit {
    /// At the midpoint of the interior edge with this key.
    Edge(usize),
    /// At the same place, for a triangle that only folds over: its centroid
    /// is close to the surface.
    Unfold(usize),
    /// At these parameters, inside the triangle.
    Centroid([f64; 2]),
}

/// The singular lines of a face's boundary: for each singular vertex, the
/// v of its line and the range of u its boundary segments cover.
struct SingularRows(Vec<(u32, f64, f64, f64)>);

impl SingularRows {
    fn new(loops: &[Vec<Boundary>]) -> Self {
        let mut rows: Vec<(u32, f64, f64, f64)> = Vec::new();
        for b in loops.iter().flatten().filter(|b| b.singular) {
            let u = b.uv[0];
            match rows.iter_mut().find(|row| row.0 == b.index) {
                Some(row) => {
                    row.2 = row.2.min(u);
                    row.3 = row.3.max(u);
                }
                None => rows.push((b.index, b.uv[1], u, u)),
            }
        }
        Self(rows)
    }

    /// The v of the singular line of vertex `index`, if that line covers
    /// `u` strictly inside its range.
    fn at(&self, index: u32, u: f64) -> Option<f64> {
        self.0
            .iter()
            .find(|row| row.0 == index && row.2 < u && u < row.3)
            .map(|row| row.1)
    }
}

/// `steps` + 1 parameters from `start` to `end`, equally spaced, ending
/// exactly at `end`.
fn uniform(start: f64, end: f64, steps: u32) -> Vec<f64> {
    let mut parameters: Vec<f64> = (0..steps)
        .map(|k| start + (end - start) * f64::from(k) / f64::from(steps))
        .collect();
    parameters.push(end);
    parameters
}

/// `hole` shifted by whole periods so that its parameter box is centred
/// within half a period of `outer`'s.
fn align(outer: &[Boundary], hole: &mut [Boundary], periods: [Option<f64>; 2]) {
    let centre = |points: &[Boundary], i: usize| {
        let (low, high) = points
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), b| {
                (l.min(b.uv[i]), h.max(b.uv[i]))
            });
        f64::midpoint(low, high)
    };
    for (i, period) in periods.iter().enumerate() {
        if let Some(period) = *period {
            let shift = period * ((centre(outer, i) - centre(hole, i)) / period).round();
            for b in hole.iter_mut() {
                b.uv[i] += shift;
            }
        }
    }
}

/// The factors by which a face's parameters are scaled in its plane,
/// estimated at its boundary parameters `uvs`.
///
/// Along each parameter the surface allows edges up to the size bound and
/// up to the chord whose gap reaches the midpoint target, about
/// √(8 · target / κ) for normal curvature κ. Scaling each parameter by its
/// speed over that length makes the Delaunay triangulation prefer edges the
/// rules accept, such as the rulings of a cylinder, instead of diagonals
/// across its curvature that refinement would cut again and again. The
/// curvature comes from a central difference over an eighth of the
/// boundary's parameter range. A direction with no limit (a ruling without
/// a size bound) falls back to the face's size, so that the plane stays
/// bounded.
fn plane_scale(surface: &Surface, uvs: &[[f64; 2]], rules: &Rules) -> [f64; 2] {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for uv in uvs {
        for i in 0..2 {
            low[i] = low[i].min(uv[i]);
            high[i] = high[i].max(uv[i]);
        }
    }
    let range = [0, 1].map(|i| high[i] - low[i]);
    let delta = range.map(|r| r / 8.0);
    let per_edge = rules.max_edge.map_or(0.0, |max| 1.0 / max);
    let mut scale = [0.0_f64; 2];
    let mut speeds = [0.0_f64; 2];
    for &[u, v] in uvs {
        let (du, dv) = surface.derivatives(u, v);
        let speed = [du.length().mm(), dv.length().mm()];
        let normal = surface.normal(u, v).ok();
        for i in 0..2 {
            speeds[i] = speeds[i].max(speed[i]);
            let curvature = match normal {
                Some(n) if speed[i] > 0.0 && delta[i] > 0.0 => {
                    let at = |t: f64| {
                        let mut p = [u, v];
                        p[i] += t;
                        surface.point(p[0], p[1]).to_mm_dvec3()
                    };
                    let second = (at(delta[i]) + at(-delta[i]) - 2.0 * at(0.0)).dot(n.to_dvec3());
                    let run = speed[i] * delta[i];
                    second.abs() / (run * run)
                }
                _ => 0.0,
            };
            let limit = per_edge.max(libm::sqrt(curvature / (8.0 * rules.target)));
            scale[i] = scale[i].max(speed[i] * limit);
        }
    }
    let size = (0..2).fold(0.0_f64, |size, i| size.max(speeds[i] * range[i]));
    if size > 0.0 {
        for i in 0..2 {
            scale[i] = scale[i].max(speeds[i] / size);
        }
    }
    scale
}

/// The largest speeds |∂S/∂u| and |∂S/∂v| at the given parameters.
fn max_speeds_at(surface: &Surface, uvs: &[[f64; 2]]) -> [f64; 2] {
    uvs.iter().fold([0.0, 0.0], |[su, sv], &[u, v]| {
        let (du, dv) = surface.derivatives(u, v);
        [su.max(du.length().mm()), sv.max(dv.length().mm())]
    })
}

/// The largest speeds over a grid of the parameter box `u` × `v`, nine by
/// nine points: for the analytic closed surfaces the speeds peak on the
/// grid (at v = 0 for a sphere and a torus).
fn max_speeds(surface: &Surface, u: [f64; 2], v: [f64; 2]) -> [f64; 2] {
    let grid: Vec<[f64; 2]> = (0..=8)
        .flat_map(|i| {
            (0..=8).map(move |j| {
                [
                    u[0] + (u[1] - u[0]) * f64::from(i) / 8.0,
                    v[0] + (v[1] - v[0]) * f64::from(j) / 8.0,
                ]
            })
        })
        .collect();
    max_speeds_at(surface, &grid)
}

/// Whether each face of `plane`, by index, lies inside the boundary: an odd
/// number of boundary segments separates it from the outer face.
fn interior(plane: &Plane) -> Vec<bool> {
    let mut inside: Vec<Option<bool>> = vec![None; plane.num_all_faces()];
    let mut stack = Vec::new();
    for face in plane.inner_faces() {
        for edge in face.adjacent_edges() {
            if edge.rev().face().as_inner().is_none() {
                let crossing = plane.is_constraint_edge(edge.as_undirected().fix());
                if inside[face.fix().index()].is_none() {
                    inside[face.fix().index()] = Some(crossing);
                    stack.push(face.fix());
                }
            }
        }
    }
    while let Some(fixed) = stack.pop() {
        let parity = inside[fixed.index()].unwrap_or(false);
        for edge in plane.face(fixed).adjacent_edges() {
            let Some(next) = edge.rev().face().as_inner() else {
                continue;
            };
            if inside[next.fix().index()].is_none() {
                let crossing = plane.is_constraint_edge(edge.as_undirected().fix());
                inside[next.fix().index()] = Some(parity != crossing);
                stack.push(next.fix());
            }
        }
    }
    inside.into_iter().map(|i| i.unwrap_or(false)).collect()
}
