//! Primitive solids built with [`BodyBuilder`].

use core::f64::consts::TAU;

use crate::geom::{
    Circle, Cone, Curve, Cylinder, GeomError, Line, Plane, Sense, Sphere, Surface, Torus,
};
use crate::math::{Angle, Frame, Length, MathError, Point3, UnitVector3, Vector3};
use crate::profile::Point2;
use crate::tol;
use crate::topo::{
    Body, BodyBuilder, EdgeId, FaceOrigin, FeatureId, ParamRange, Role, TopoError, VertexId,
};

/// The role of the planar face at z = 0, facing −z.
pub const ROLE_BOTTOM: Role = Role::new("bottom");

/// The role of the planar face at the top, facing +z.
pub const ROLE_TOP: Role = Role::new("top");

/// The role of the curved face of a cylinder or cone. The flat sides of a
/// cuboid are the indexed family `side[i]`.
pub const ROLE_SIDE: Role = Role::new("side");

/// The role of the only face of a sphere or torus.
pub const ROLE_SURFACE: Role = Role::new("surface");

/// The role of the profile where a turn of less than 360° or a path starts.
pub const ROLE_START: Role = Role::new("start");

/// The role of the profile where a turn of less than 360° or a path ends.
pub const ROLE_END: Role = Role::new("end");

/// Invalid parameters for a primitive or for a solid made of profiles.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum PrimitiveError {
    /// A thread without a resolved core or tooth.
    #[error("thread needs a positive core radius and a resolved tooth and gap")]
    ThreadProfile,
    /// A turn count outside the construction budget.
    #[error("thread needs between 1 and {limit} whole turns")]
    ThreadTurns {
        /// Maximum supported number of turns.
        limit: u32,
    },
    /// A length that is not finite, not longer than
    /// [`tol::LINEAR_RESOLUTION`] or longer than [`tol::MAX_MODEL_EXTENT`].
    /// A cone radius may also be exactly zero.
    #[error("{name} = {value} is not a valid dimension")]
    InvalidDimension {
        /// The name of the parameter, as in the function's signature.
        name: &'static str,
        /// The value given.
        value: Length,
    },
    /// A cone whose radii are both zero or equal within
    /// [`tol::LINEAR_RESOLUTION`]: a line or a cylinder.
    #[error("a cone needs two different radii")]
    DegenerateCone,
    /// An angle to turn by that is not finite, not more than zero or more than
    /// 360°.
    #[error("an angle of {}° is not a valid turn: it must be more than 0° and at most 360°", .angle.degrees())]
    InvalidAngle {
        /// The angle given.
        angle: Angle,
    },
    /// A turn so close to 0° or to 360° that a point of the profile is at
    /// both of its ends within [`tol::LINEAR_RESOLUTION`].
    #[error(
        "the two ends of a turn by {}° meet: they are {gap} apart at {radius} from the axis",
        .angle.degrees()
    )]
    EndsMeet {
        /// The angle given.
        angle: Angle,
        /// The distance from the axis of the point nearest to it.
        radius: Length,
        /// How far apart the ends are there.
        gap: Length,
    },
    /// A profile with a part on the side x < 0 of the axis it turns about.
    #[error(
        "the profile reaches from x = {lowest} to x = {highest}; it must lie on the side x >= 0 of the axis"
    )]
    CrossesAxis {
        /// The lowest x.
        lowest: Length,
        /// The highest x.
        highest: Length,
    },
    /// A profile that touches the axis it turns about other than along a
    /// line: at a corner, or with the side of an arc. The solid would be
    /// pinched there.
    #[error("the profile touches the axis x = 0 only at the point y = {height}{}", beside(.almost.as_ref()))]
    TouchesAxis {
        /// The y of the point.
        height: Length,
        /// The other end of a line from that point that is almost on the axis:
        /// nearly always a wrong digit.
        almost: Option<Point2>,
    },
    /// A line of a profile that is almost, but not quite, parallel or at right
    /// angles to the axis it turns about, so that [`Cone::new`] refuses what it
    /// sweeps.
    #[error(
        "side[{index}] of the profile, from {start} to {end}, is almost {}, but not quite: {}",
        if *.upright { "upright" } else { "level" },
        if *.upright { "give both ends the same x" } else { "give both ends the same y" }
    )]
    SlantedSide {
        /// The [index](crate::profile::ProfileEdge::index) of the line.
        index: u32,
        /// Where it starts.
        start: Point2,
        /// Where it ends.
        end: Point2,
        /// Whether it is almost parallel to the axis.
        upright: bool,
    },
    /// A path with fewer than two points.
    #[error("a path needs at least two points, not {points}")]
    ShortPath {
        /// The number of points.
        points: usize,
    },
    /// A point at which the path of a sweep cannot go on.
    #[error("point {point} of the path {problem}")]
    InvalidPath {
        /// The position of the point in the path, from zero.
        point: usize,
        /// What is wrong with it.
        problem: &'static str,
    },
    /// A corner of a path without a radius to bend by.
    #[error("the path has a corner at point {point}, but no radius to bend by")]
    SharpCorner {
        /// The position of the point in the path, from zero.
        point: usize,
    },
    /// Two neighbouring points of a path that are closer than the bends at
    /// them need.
    #[error(
        "the path is {length} long from point {from} to point {to}, but the bends there take {needed} of it"
    )]
    ShortSegment {
        /// The position of the first point in the path, from zero.
        from: usize,
        /// The position of the second one.
        to: usize,
        /// Their distance.
        length: Length,
        /// What the bends take of it.
        needed: Length,
    },
    /// A bend whose axis the profile reaches, so that it would fold there.
    #[error(
        "the profile reaches {reach} from the path towards the inside of the bend at point {point}, whose radius is only {radius}"
    )]
    BendTooTight {
        /// The position of the point in the path, from zero.
        point: usize,
        /// The radius of the bend.
        radius: Length,
        /// How far the profile reaches from the path towards the axis.
        reach: Length,
    },
    /// A line of a profile that is almost, but not quite, parallel or at right
    /// angles to the axis of a bend, so that [`Cone::new`] refuses what it
    /// sweeps.
    #[error(
        "side[{index}] of the profile, from {start} to {end}, is almost, but not quite, parallel or at right angles to the axis of the bend at point {point}"
    )]
    SlantedInBend {
        /// The [index](crate::profile::ProfileEdge::index) of the line.
        index: u32,
        /// Where it starts.
        start: Point2,
        /// Where it ends.
        end: Point2,
        /// The position of the point in the path, from zero.
        point: usize,
    },
    /// A path that ends where it starts, or runs a second time along itself.
    #[error("the path ends where it starts, or runs along itself")]
    ClosedPath,
    /// Two stretches of a path that pass each other with less room than the
    /// profile needs, so that the solid would run through itself.
    #[error(
        "the path runs through itself: near points {first} and {second} it passes itself at {gap}, but the profile needs at least {needed} there"
    )]
    CrossingPath {
        /// The position of the point where the first one starts, or of the
        /// corner of its bend, from zero.
        first: usize,
        /// The same for the second one.
        second: usize,
        /// Their distance, measured for the centroid of the profile.
        gap: Length,
        /// The width of the profile about its centroid.
        needed: Length,
    },
    /// A loft with fewer than two sections.
    #[error("a loft needs at least two sections, not {sections}")]
    TooFewSections {
        /// The number of sections.
        sections: usize,
    },
    /// A section of a loft that is not above the one before it.
    #[error(
        "section {section} is at the height {height}, which is not above {below}, the height of the one before it"
    )]
    SectionOrder {
        /// The position of the section, from zero.
        section: usize,
        /// Its height.
        height: Length,
        /// The height of the section before it.
        below: Length,
    },
    /// Sections of a loft with different loops or sides.
    #[error(
        "section {section} does not have the loops and sides of section 0: {found}, not {expected}"
    )]
    SectionsDiffer {
        /// The position of the section, from zero.
        section: usize,
        /// The sides of its loops.
        found: String,
        /// The sides of the loops of the first section.
        expected: String,
    },
    /// A side of two neighbouring sections between which the kernel has no
    /// exact surface.
    #[error(
        "side[{index}] of section {section} cannot be joined to the same side of the next section: {problem}"
    )]
    UnmatchedSides {
        /// The [index](crate::profile::ProfileEdge::index) of the side.
        index: u32,
        /// The position of the lower section, from zero.
        section: usize,
        /// What does not fit.
        problem: &'static str,
    },
    /// The geometry rejected the parameters, as a torus that is not a ring
    /// torus or a cone too steep or too flat for [`Cone::new`].
    #[error(transparent)]
    Geometry(#[from] GeomError),
    /// The body did not pass [`Body::check`].
    #[error(transparent)]
    Topology(#[from] TopoError),
    /// A frame or direction could not be formed.
    #[error(transparent)]
    Math(#[from] MathError),
}

/// What [`PrimitiveError::TouchesAxis`] says about a corner beside the axis.
fn beside(corner: Option<&Point2>) -> String {
    corner.map_or_else(String::new, |corner| {
        format!("; the corner {corner} beside it is almost on the axis, but not quite")
    })
}

impl PrimitiveError {
    /// The stable code of this error, for diagnostics and documentation.
    /// Wrapped errors report their own code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ThreadProfile => "E_THREAD_PROFILE",
            Self::ThreadTurns { .. } => "E_THREAD_TURNS",
            Self::InvalidDimension { .. } => "E_INVALID_DIMENSION",
            Self::DegenerateCone => "E_DEGENERATE_CONE",
            Self::InvalidAngle { .. } => "E_REVOLVE_ANGLE",
            Self::EndsMeet { .. } => "E_REVOLVE_ENDS_MEET",
            Self::CrossesAxis { .. } => "E_REVOLVE_CROSSES_AXIS",
            Self::TouchesAxis { .. } => "E_REVOLVE_TOUCHES_AXIS",
            Self::SlantedSide { .. } | Self::SlantedInBend { .. } => "E_INVALID_HALF_ANGLE",
            Self::ShortPath { .. } | Self::InvalidPath { .. } => "E_SWEEP_PATH",
            Self::SharpCorner { .. } => "E_SWEEP_SHARP_CORNER",
            Self::ShortSegment { .. } => "E_SWEEP_SHORT_SEGMENT",
            Self::BendTooTight { .. } => "E_SWEEP_BEND_TOO_TIGHT",
            Self::ClosedPath => "E_SWEEP_CLOSED",
            Self::CrossingPath { .. } => "E_SWEEP_CROSSING",
            Self::TooFewSections { .. } | Self::SectionOrder { .. } => "E_LOFT_SECTIONS",
            Self::SectionsDiffer { .. } => "E_LOFT_SECTIONS_DIFFER",
            Self::UnmatchedSides { .. } => "E_LOFT_SIDE",
            Self::Geometry(error) => error.code(),
            Self::Topology(error) => error.code(),
            Self::Math(error) => error.code(),
        }
    }
}

/// A box with one corner at the origin and the opposite corner at
/// (`x`, `y`, `z`): eight vertices, twelve line edges and six planar faces,
/// in the order `bottom`, `top`, `side[0]` (y = 0), `side[1]` (x = `x`),
/// `side[2]` (y = `y`) and `side[3]` (x = 0).
///
/// # Errors
///
/// [`PrimitiveError::InvalidDimension`] for `x`, `y` or `z`.
pub fn cuboid(feature: FeatureId, x: Length, y: Length, z: Length) -> Result<Body, PrimitiveError> {
    let x = dimension("x", x)?.mm();
    let y = dimension("y", y)?.mm();
    let z = dimension("z", z)?.mm();
    let points = [
        [0.0, 0.0, 0.0],
        [x, 0.0, 0.0],
        [x, y, 0.0],
        [0.0, y, 0.0],
        [0.0, 0.0, z],
        [x, 0.0, z],
        [x, y, z],
        [0.0, y, z],
    ]
    .map(|[px, py, pz]| Point3::from_mm(px, py, pz));
    let side = |i| Role::indexed("side", i);
    polyhedron(
        feature,
        &points,
        &[
            (ROLE_BOTTOM, [0, 3, 2, 1]),
            (ROLE_TOP, [4, 5, 6, 7]),
            (side(0), [0, 1, 5, 4]),
            (side(1), [1, 2, 6, 5]),
            (side(2), [2, 3, 7, 6]),
            (side(3), [3, 0, 4, 7]),
        ],
    )
}

/// A cylinder of `radius` about the z axis, from z = 0 to z = `height`:
/// faces `side`, `bottom` and `top`, two vertices on the seam, and three
/// edges (the two circles and the seam).
///
/// # Errors
///
/// [`PrimitiveError::InvalidDimension`] for `radius` or `height`.
pub fn cylinder(
    feature: FeatureId,
    radius: Length,
    height: Length,
) -> Result<Body, PrimitiveError> {
    let radius = dimension("radius", radius)?;
    let height = dimension("height", height)?;
    let side = Surface::Cylinder(Cylinder::new(Frame::WORLD, radius)?);
    revolved(feature, radius, radius, height, side)
}

/// A cone about the z axis with `bottom_radius` at z = 0 and `top_radius`
/// at z = `height`. Faces `side`, then `bottom` and `top` where the radius
/// is not zero. Either radius may be zero for a pointed cone, which then
/// has a vertex at its apex.
///
/// # Errors
///
/// - [`PrimitiveError::InvalidDimension`] for `height`, or for a radius
///   that is neither zero nor a valid dimension.
/// - [`PrimitiveError::DegenerateCone`] if the radii are equal within
///   [`tol::LINEAR_RESOLUTION`].
/// - [`PrimitiveError::Geometry`] with [`GeomError::InvalidHalfAngle`] if
///   the side is too steep or too flat for [`Cone::new`].
pub fn cone(
    feature: FeatureId,
    bottom_radius: Length,
    top_radius: Length,
    height: Length,
) -> Result<Body, PrimitiveError> {
    let bottom = radius_or_zero("bottom_radius", bottom_radius)?;
    let top = radius_or_zero("top_radius", top_radius)?;
    let height = dimension("height", height)?;
    let difference = (bottom - top).mm().abs();
    if difference <= tol::LINEAR_RESOLUTION.mm() {
        return Err(PrimitiveError::DegenerateCone);
    }
    let half_angle = Angle::from_radians(libm::atan(difference / height.mm()));
    // The surface widens towards +z of its frame, from the smaller radius.
    let surface = if bottom > top {
        let frame = Frame::new(
            Point3::from_mm(0.0, 0.0, height.mm()),
            -UnitVector3::Z,
            UnitVector3::X,
        )?;
        Cone::new(frame, top, half_angle)?
    } else {
        Cone::new(Frame::WORLD, bottom, half_angle)?
    };
    revolved(feature, bottom, top, height, Surface::Cone(surface))
}

/// A ball of `radius` about the origin: one face `surface` without loops.
///
/// # Errors
///
/// [`PrimitiveError::InvalidDimension`] for `radius`.
pub fn sphere(feature: FeatureId, radius: Length) -> Result<Body, PrimitiveError> {
    let radius = dimension("radius", radius)?;
    closed(feature, Surface::Sphere(Sphere::new(Frame::WORLD, radius)?))
}

/// A ring torus about the z axis whose core circle of `major_radius` lies
/// in the plane z = 0 and whose tube has `minor_radius`: one face `surface`
/// without loops.
///
/// # Errors
///
/// - [`PrimitiveError::InvalidDimension`] for either radius.
/// - [`PrimitiveError::Geometry`] with [`GeomError::NotRingTorus`] unless
///   `major_radius` exceeds `minor_radius`.
pub fn torus(
    feature: FeatureId,
    major_radius: Length,
    minor_radius: Length,
) -> Result<Body, PrimitiveError> {
    let major = dimension("major_radius", major_radius)?;
    let minor = dimension("minor_radius", minor_radius)?;
    closed(
        feature,
        Surface::Torus(Torus::new(Frame::WORLD, major, minor)?),
    )
}

/// `value` if it is a valid dimension.
pub(super) fn dimension(name: &'static str, value: Length) -> Result<Length, PrimitiveError> {
    if value.mm().is_finite() && value > tol::LINEAR_RESOLUTION && value <= tol::MAX_MODEL_EXTENT {
        Ok(value)
    } else {
        Err(PrimitiveError::InvalidDimension { name, value })
    }
}

/// `value` if it is exactly zero or a valid dimension.
fn radius_or_zero(name: &'static str, value: Length) -> Result<Length, PrimitiveError> {
    if value == Length::ZERO {
        Ok(value)
    } else {
        dimension(name, value)
    }
}

pub(super) fn origin(feature: FeatureId, role: Role) -> FaceOrigin {
    FaceOrigin {
        feature,
        role,
        ordinal: 0,
    }
}

pub(super) fn range(start: f64, end: f64) -> ParamRange {
    ParamRange { start, end }
}

/// A solid bounded by planar faces, each given by its corners
/// counter-clockwise seen from outside. Each edge is a line from its
/// lower-numbered vertex to its higher one, created in the order the faces
/// first use it.
fn polyhedron(
    feature: FeatureId,
    points: &[Point3],
    faces: &[(Role, [usize; 4])],
) -> Result<Body, PrimitiveError> {
    let mut b = BodyBuilder::new();
    let solid = b.add_solid()?;
    let shell = b.add_shell(solid)?;
    let vertices = points
        .iter()
        .map(|&point| b.add_vertex(point))
        .collect::<Result<Vec<VertexId>, _>>()?;
    let mut edges: Vec<((usize, usize), EdgeId)> = Vec::new();
    for &(role, corners) in faces {
        let [a, q, c] = [corners[0], corners[1], corners[2]].map(|k| points[k]);
        let normal = (q - a).to_mm_dvec3().cross((c - q).to_mm_dvec3());
        let frame = Frame::new(
            a,
            UnitVector3::new(Vector3::from_mm_dvec3(normal))?,
            UnitVector3::new(q - a)?,
        )?;
        let face = b.add_face(
            shell,
            Surface::Plane(Plane::new(frame)),
            Sense::Same,
            origin(feature, role),
        )?;
        let mut coedges = Vec::with_capacity(corners.len());
        for k in 0..corners.len() {
            let (from, to) = (corners[k], corners[(k + 1) % corners.len()]);
            let key = (from.min(to), from.max(to));
            let edge = if let Some(&(_, edge)) = edges.iter().find(|(known, _)| *known == key) {
                edge
            } else {
                let (start, end) = (points[key.0], points[key.1]);
                let line = Line::new(start, UnitVector3::new(end - start)?);
                let length = start.distance(end).mm();
                let edge = b.add_edge(
                    Curve::Line(line),
                    range(0.0, length),
                    vertices[key.0],
                    vertices[key.1],
                )?;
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
        b.add_loop(face, &coedges)?;
    }
    Ok(b.build()?)
}

/// A cylinder or cone about the z axis on `side`, with radius `bottom` at
/// z = 0 and `top` at z = `height`, either of which may be zero. The side
/// is cut by a seam line at y = 0, x ≥ 0 from its bottom vertex to its top
/// vertex; its loop runs along the bottom circle, up the seam, back along
/// the top circle and down the seam, leaving out a circle of radius zero.
fn revolved(
    feature: FeatureId,
    bottom: Length,
    top: Length,
    height: Length,
    side: Surface,
) -> Result<Body, PrimitiveError> {
    let h = height.mm();
    let top_frame = Frame::new(Point3::from_mm(0.0, 0.0, h), UnitVector3::Z, UnitVector3::X)?;
    let bottom_frame = Frame::new(Point3::ORIGIN, -UnitVector3::Z, UnitVector3::X)?;
    let low = Point3::from_mm(bottom.mm(), 0.0, 0.0);
    let high = Point3::from_mm(top.mm(), 0.0, h);

    let mut b = BodyBuilder::new();
    let solid = b.add_solid()?;
    let shell = b.add_shell(solid)?;
    let low_vertex = b.add_vertex(low)?;
    let high_vertex = b.add_vertex(high)?;
    let mut circle = |frame, radius: Length, vertex| -> Result<Option<EdgeId>, PrimitiveError> {
        if radius == Length::ZERO {
            return Ok(None);
        }
        let curve = Curve::Circle(Circle::new(frame, radius)?);
        Ok(Some(b.add_edge(curve, range(0.0, TAU), vertex, vertex)?))
    };
    let bottom_circle = circle(Frame::WORLD, bottom, low_vertex)?;
    let top_circle = circle(top_frame, top, high_vertex)?;
    let seam = b.add_edge(
        Curve::Line(Line::new(low, UnitVector3::new(high - low)?)),
        range(0.0, low.distance(high).mm()),
        low_vertex,
        high_vertex,
    )?;

    let side_face = b.add_face(shell, side, Sense::Same, origin(feature, ROLE_SIDE))?;
    let mut side_loop = Vec::with_capacity(4);
    side_loop.extend(bottom_circle.map(|edge| (edge, Sense::Same)));
    side_loop.push((seam, Sense::Same));
    side_loop.extend(top_circle.map(|edge| (edge, Sense::Opposite)));
    side_loop.push((seam, Sense::Opposite));
    b.add_loop(side_face, &side_loop)?;

    if let Some(edge) = bottom_circle {
        let plane = Surface::Plane(Plane::new(bottom_frame));
        let face = b.add_face(shell, plane, Sense::Same, origin(feature, ROLE_BOTTOM))?;
        b.add_loop(face, &[(edge, Sense::Opposite)])?;
    }
    if let Some(edge) = top_circle {
        let plane = Surface::Plane(Plane::new(top_frame));
        let face = b.add_face(shell, plane, Sense::Same, origin(feature, ROLE_TOP))?;
        b.add_loop(face, &[(edge, Sense::Same)])?;
    }
    Ok(b.build()?)
}

/// A solid bounded by one face covering all of the closed `surface`.
fn closed(feature: FeatureId, surface: Surface) -> Result<Body, PrimitiveError> {
    let mut b = BodyBuilder::new();
    let solid = b.add_solid()?;
    let shell = b.add_shell(solid)?;
    b.add_face(shell, surface, Sense::Same, origin(feature, ROLE_SURFACE))?;
    Ok(b.build()?)
}
