//! A continuous helical ridge and shaft, with one chart per turn.
use super::primitives::{
    PrimitiveError, ROLE_BOTTOM, ROLE_END, ROLE_START, ROLE_TOP, dimension, range,
};
use crate::geom::Sense::{Opposite, Same};
use crate::geom::{Circle, Curve, Cylinder, Helix, Line, Plane, Screw, Sense, Surface};
use crate::math::{Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use crate::tol;
use crate::topo::{Body, BodyBuilder, EdgeId, FaceOrigin, FeatureId, Role, ShellId, VertexId};
use crate::work::{Halt, Work};
use core::f64::consts::TAU;

const MAX_TURNS: u32 = 256;

pub(crate) fn valid_thread_turns(turns: u32) -> bool {
    (1..=MAX_TURNS).contains(&turns)
}
const MM: fn(f64) -> Length = Length::from_mm;
type Corner = (VertexId, Point3);
type Boundary = (EdgeId, Sense);

/// A right-handed external thread on a shaft about +z. The shaft is
/// (turns + 1) pitches high. Depth is radial, diameter is measured at
/// the crest. The two planar ends of the ridge lie in the +x half-plane.
///
/// # Errors
/// Invalid dimensions, unresolved teeth, counts outside 1..=256 and
/// failures of the body checks are returned as [`PrimitiveError`].
pub fn thread(
    feature: FeatureId,
    diameter: Length,
    pitch: Length,
    depth: Length,
    turns: u32,
) -> Result<Body, PrimitiveError> {
    thread_within(feature, diameter, pitch, depth, turns, &Work::UNBOUNDED)
        .map_err(Halt::into_failed)
}

pub(crate) fn thread_within<E>(
    feature: FeatureId,
    diameter: Length,
    pitch: Length,
    depth: Length,
    turns: u32,
    work: &Work<'_, E>,
) -> Result<Body, Halt<PrimitiveError, E>> {
    if !valid_thread_turns(turns) {
        return Err(PrimitiveError::ThreadTurns { limit: MAX_TURNS }.into());
    }
    let outer = dimension("diameter", diameter)?.mm() / 2.;
    let pitch = dimension("pitch", pitch)?.mm();
    let depth = dimension("depth", depth)?.mm();
    let height = dimension("height", MM((f64::from(turns) + 1.) * pitch))?.mm();
    let root = outer - depth;
    // The narrowest axial separation is the crest width, also the
    // distance to either cap. The gap at the root is twice that.
    // Subtraction can round a valid input depth down to the distance
    // at which the registry identifies the two cylinders.
    if MM(outer - root) <= tol::SURFACE_COINCIDENCE
        || MM(root) <= tol::LINEAR_RESOLUTION
        || MM(pitch / 8.) <= tol::LINEAR_RESOLUTION
    {
        return Err(PrimitiveError::ThreadProfile.into());
    }
    let mut build = Build::new(feature, root, outer, pitch)?;
    let (base, mut lower) = build.cap(0., ROLE_BOTTOM, Opposite)?;
    let mut section = build.section(0)?;
    let mut gap = build.line(base, section.corners[0])?;
    let start = build.end(&section, ROLE_START, Same)?;
    for i in 0..turns {
        work.check()?;
        let next = build.section(i + 1)?;
        let [bottom, top] = build.tooth(&section, &next, i)?;
        let next_gap = build.line(section.corners[3], next.corners[0])?;
        let mut edges = vec![(lower, Same)];
        if i == 0 {
            edges.extend([(gap, Same), (start, Same)]);
        }
        edges.extend([(next_gap, Same), (bottom, Opposite), (gap, Opposite)]);
        build.root_face(i, &edges)?;
        lower = top;
        gap = next_gap;
        section = next;
    }
    let (tip, upper) = build.cap(height, ROLE_TOP, Same)?;
    let end = build.end(&section, ROLE_END, Opposite)?;
    let last = build.line(section.corners[3], tip)?;
    build.root_face(
        turns,
        &[
            (lower, Same),
            (last, Same),
            (upper, Opposite),
            (last, Opposite),
            (end, Opposite),
            (gap, Opposite),
        ],
    )?;
    build
        .body
        .build_within(work)
        .map_err(|halt| halt.map_failed(PrimitiveError::from))
}

fn level(z: f64) -> Frame {
    Frame::WORLD.transformed(RigidTransform::translation(Vector3::from_mm(0., 0., z)))
}

struct Section {
    corners: [Corner; 4],
    sides: [EdgeId; 3],
}

struct Build {
    body: BodyBuilder,
    feature: FeatureId,
    shell: ShellId,
    root: f64,
    outer: f64,
    pitch: f64,
}

impl Build {
    fn new(feature: FeatureId, root: f64, outer: f64, pitch: f64) -> Result<Self, PrimitiveError> {
        let mut body = BodyBuilder::new();
        let solid = body.add_solid()?;
        let shell = body.add_shell(solid)?;
        Ok(Self {
            body,
            feature,
            shell,
            root,
            outer,
            pitch,
        })
    }

    fn corner(&mut self, r: f64, z: f64) -> Result<Corner, PrimitiveError> {
        let point = Point3::from_mm(r, 0., z);
        Ok((self.body.add_vertex(point)?, point))
    }

    fn line(&mut self, (a, p): Corner, (b, q): Corner) -> Result<EdgeId, PrimitiveError> {
        let line = Line::new(p, UnitVector3::new(q - p)?);
        Ok(self
            .body
            .add_edge(Curve::Line(line), range(0., p.distance(q).mm()), a, b)?)
    }

    fn face(
        &mut self,
        surface: Surface,
        sense: Sense,
        role: Role,
        ordinal: u32,
        edges: &[Boundary],
    ) -> Result<(), PrimitiveError> {
        let face = self.body.add_face(
            self.shell,
            surface,
            sense,
            FaceOrigin {
                feature: self.feature,
                role,
                ordinal,
            },
        )?;
        self.body.add_loop(face, edges)?;
        Ok(())
    }

    fn root_face(&mut self, i: u32, edges: &[Boundary]) -> Result<(), PrimitiveError> {
        let wall = Cylinder::new(Frame::WORLD, MM(self.root))?;
        self.face(Surface::Cylinder(wall), Same, Role::new("root"), i, edges)
    }

    fn cap(
        &mut self,
        z: f64,
        role: Role,
        sense: Sense,
    ) -> Result<(Corner, EdgeId), PrimitiveError> {
        let corner = self.corner(self.root, z)?;
        let circle = Circle::new(level(z), MM(self.root))?;
        let rim = self
            .body
            .add_edge(Curve::Circle(circle), range(0., TAU), corner.0, corner.0)?;
        self.face(
            Surface::Plane(Plane::new(level(z))),
            sense,
            role,
            0,
            &[(rim, sense)],
        )?;
        Ok((corner, rim))
    }

    fn section(&mut self, turn: u32) -> Result<Section, PrimitiveError> {
        let base = f64::from(turn) * self.pitch;
        let unit = self.pitch / 8.;
        let a = self.corner(self.root, base + 2. * unit)?;
        let b = self.corner(self.outer, base + 3. * unit)?;
        let c = self.corner(self.outer, base + 5. * unit)?;
        let d = self.corner(self.root, base + 6. * unit)?;
        Ok(Section {
            corners: [a, b, c, d],
            sides: [self.line(a, b)?, self.line(b, c)?, self.line(c, d)?],
        })
    }

    fn end(
        &mut self,
        section: &Section,
        role: Role,
        sense: Sense,
    ) -> Result<EdgeId, PrimitiveError> {
        let base = self.line(section.corners[0], section.corners[3])?;
        let plane = Plane::new(Frame::new(Point3::ORIGIN, -UnitVector3::Y, UnitVector3::X)?);
        let [a, b, c] = section.sides;
        let mut edges = [
            (a, sense),
            (b, sense),
            (c, sense),
            (base, sense.then(Opposite)),
        ];
        if sense == Opposite {
            edges.reverse();
        }
        self.face(Surface::Plane(plane), sense, role, 0, &edges)?;
        Ok(base)
    }

    fn tooth(
        &mut self,
        from: &Section,
        to: &Section,
        i: u32,
    ) -> Result<[EdgeId; 2], PrimitiveError> {
        let rise = self.pitch / TAU;
        let mut rails = Vec::new();
        for ((a, p), (b, _)) in from.corners.into_iter().zip(to.corners) {
            let point = p.to_mm_dvec3();
            let helix = Helix {
                frame: level(point.z),
                radius: point.x,
                rise,
            };
            rails.push(
                self.body
                    .add_edge(Curve::Helix(helix), range(0., TAU), a, b)?,
            );
        }
        let flank = |k: usize, sign: f64| {
            Surface::Screw(Screw {
                frame: level(from.corners[k].1.to_mm_dvec3().z),
                root: self.root,
                outer: self.outer,
                rise,
                slope: sign * self.pitch / (8. * (self.outer - self.root)),
            })
        };
        let crest = Surface::Cylinder(Cylinder::new(Frame::WORLD, MM(self.outer))?);
        let faces = [
            (flank(0, 1.), Same, "lower"),
            (crest, Same, "crest"),
            (flank(3, -1.), Opposite, "upper"),
        ];
        for (k, (surface, sense, name)) in faces.into_iter().enumerate() {
            self.face(
                surface,
                sense,
                Role::new(name),
                i,
                &[
                    (rails[k], Same),
                    (to.sides[k], Same),
                    (rails[k + 1], Opposite),
                    (from.sides[k], Opposite),
                ],
            )?;
        }
        Ok([rails[0], rails[3]])
    }
}
