//! Surface interning: one canonical instance per surface (plan section 3.1).

use super::{
    Cone, Curve, Extrusion, GeomError, ParametricSurface, Plane, Revolution, Sense, Surface,
    distance_to_line, parallel,
};
use crate::math::{Angle, Frame, Length, Point3, RigidTransform, UnitVector3};
use crate::tol;

/// The id of a canonical surface in a [`SurfaceRegistry`]: its position in
/// registration order, from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SurfaceId(pub(super) u32);

impl SurfaceId {
    /// The id as a number.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// The result of interning a surface: the canonical surface it is equal to,
/// and whether its normal agrees with the canonical surface's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Interned {
    /// The canonical surface.
    pub id: SurfaceId,
    /// [`Sense::Same`] if the interned surface's normal points the way the
    /// canonical surface's does, [`Sense::Opposite`] if it points the other
    /// way, as for the touching faces of two stacked boxes.
    pub sense: Sense,
}

/// A registry that unifies surfaces equal within tolerance into one
/// canonical instance, so that coincidence is decided once, on a few
/// parameters, instead of triangle by triangle (plan section 3.1).
///
/// [`intern`](Self::intern) compares a surface with the registered ones in
/// registration order and returns the first that coincides with it, as
/// decided by [`Surface::coincidence`]; otherwise it registers the surface
/// as a new canonical instance. Coincidence within a tolerance is not
/// transitive, so the result depends on the order of interning, and only on
/// it: the registry holds its surfaces in a `Vec` and never iterates a hash
/// map.
///
/// The canonical surface keeps its own parametrization. A face moved onto it
/// must take its parameters from the canonical surface, for example by
/// projecting onto it.
///
/// shortcut: `intern` scans every registered surface, O(n) per call; index
/// the registry by kind and defining parameters if models reach tens of
/// thousands of distinct surfaces.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceRegistry {
    surfaces: Vec<Surface>,
}

impl SurfaceRegistry {
    /// An empty registry.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            surfaces: Vec::new(),
        }
    }

    /// The canonical surface equal to `surface`, registering `surface` as a
    /// new one if no registered surface coincides with it.
    ///
    /// # Errors
    ///
    /// [`GeomError::RegistryFull`] if `surface` is new and the registry
    /// already holds as many surfaces as a [`SurfaceId`] can number.
    pub fn intern(&mut self, surface: Surface) -> Result<Interned, GeomError> {
        for (id, canonical) in (0..).zip(&self.surfaces) {
            if let Some(sense) = canonical.coincidence(&surface) {
                return Ok(Interned {
                    id: SurfaceId(id),
                    sense,
                });
            }
        }
        let id = u32::try_from(self.surfaces.len()).map_err(|_| GeomError::RegistryFull)?;
        self.surfaces.push(surface);
        Ok(Interned {
            id: SurfaceId(id),
            sense: Sense::Same,
        })
    }

    /// The canonical surface with `id`, if this registry issued it.
    #[must_use]
    pub fn get(&self, id: SurfaceId) -> Option<&Surface> {
        self.surfaces.get(usize::try_from(id.0).ok()?)
    }

    /// The number of canonical surfaces.
    #[must_use]
    pub fn len(&self) -> usize {
        self.surfaces.len()
    }

    /// Whether the registry holds no surface.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.surfaces.is_empty()
    }

    /// The canonical surfaces with their ids, in registration order.
    pub fn iter(&self) -> impl Iterator<Item = (SurfaceId, &Surface)> {
        (0..).map(SurfaceId).zip(&self.surfaces)
    }

    /// This registry with every surface moved by `transform`, under the same
    /// ids and in the same order.
    ///
    /// A rigid motion preserves distances and angles up to rounding, so
    /// surfaces that did not coincide still do not, unless they sat within
    /// rounding of the coincidence tolerances.
    #[must_use]
    pub fn transformed(&self, transform: RigidTransform) -> Self {
        Self {
            surfaces: self
                .surfaces
                .iter()
                .map(|surface| surface.transformed(transform))
                .collect(),
        }
    }

    /// This registry with the mirror image of every surface at the plane
    /// x = 0, under the same ids and in the same order. Two images coincide,
    /// with the same sense, just where the surfaces do.
    #[must_use]
    pub fn mirrored(&self) -> Self {
        Self {
            surfaces: self.surfaces.iter().map(Surface::mirrored).collect(),
        }
    }
}

/// Whether two lengths agree within [`tol::SURFACE_COINCIDENCE`].
fn same_length(a: Length, b: Length) -> bool {
    (a - b).abs() <= tol::SURFACE_COINCIDENCE
}

/// Whether two angles agree within [`tol::SURFACE_COINCIDENCE_ANGLE`].
fn same_angle(a: Angle, b: Angle) -> bool {
    (a - b).radians().abs() <= tol::SURFACE_COINCIDENCE_ANGLE.radians()
}

/// The sense in which two axis lines coincide, if they do: parallel within
/// [`tol::SURFACE_COINCIDENCE_ANGLE`] and the second origin within
/// [`tol::SURFACE_COINCIDENCE`] of the first line.
fn same_axis(
    origin: Point3,
    direction: UnitVector3,
    other_origin: Point3,
    other_direction: UnitVector3,
) -> Option<Sense> {
    let sense = parallel(direction, other_direction, tol::SURFACE_COINCIDENCE_ANGLE)?;
    (distance_to_line(other_origin, origin, direction) <= tol::SURFACE_COINCIDENCE).then_some(sense)
}

/// An unbounded screw motion is unchanged by a whole turn of axial
/// advance. Measure axial displacement after accounting for the change
/// of the reference ray. Even a small difference in signed rise would
/// accumulate without bound, so require the same pitch and hand.
fn same_motion(a: Frame, rise: f64, b: Frame, other_rise: f64) -> Option<Sense> {
    if rise.to_bits() != other_rise.to_bits() {
        return None;
    }
    let axis = a.z_axis();
    let sense = same_axis(a.origin(), axis, b.origin(), b.z_axis())?;
    let phase = super::signed_angle(
        a.x_axis().to_dvec3(),
        b.x_axis().to_dvec3(),
        axis.to_dvec3(),
    );
    let offset = (b.origin() - a.origin()).dot(axis).mm() - rise * phase;
    let pitch = core::f64::consts::TAU * rise;
    let error = offset - pitch * libm::round(offset / pitch);
    (error.abs() <= tol::SURFACE_COINCIDENCE.mm()).then_some(sense)
}

impl Surface {
    /// Whether `self` and `other` are the same surface within
    /// [`tol::SURFACE_COINCIDENCE`] and [`tol::SURFACE_COINCIDENCE_ANGLE`],
    /// and if so whether their normals agree.
    ///
    /// Surfaces of different kinds never coincide. Within a kind the
    /// decision rests on the defining parameters, whatever the frames:
    ///
    /// - planes: the normal lines are parallel and the second origin lies on
    ///   the first plane; the sense compares the normals;
    /// - cylinders: the axes are the same line, in either direction, and the
    ///   radii agree;
    /// - cones: the axes are the same line in the same direction, the half
    ///   angles agree, and the first cone's radius at the height of the
    ///   second origin is the second radius. The two nappes of one double
    ///   cone, described with opposite axes, stay apart;
    /// - spheres: the centres and radii agree;
    /// - tori: the centres agree, the axes are parallel in either direction,
    ///   and both radii agree;
    /// - screw flanks: the signed rise, axis, phase, radial interval and
    ///   axial change across the interval agree after aligning the axes;
    /// - extrusions and revolutions: the directions or axes coincide and the
    ///   generatrices coincide curve for curve, as decided by
    ///   [`Curve::coincidence`]. One swept surface described by two different
    ///   generatrices, such as a circle and a translated copy, stays apart.
    ///
    /// Cylinders, spheres and tori always have the same sense: their normals
    /// point away from the axis or centre whatever the frame.
    #[must_use]
    pub fn coincidence(&self, other: &Self) -> Option<Sense> {
        match (self, other) {
            (Self::Plane(a), Self::Plane(b)) => plane_coincidence(a, b),
            (Self::Cylinder(a), Self::Cylinder(b)) => {
                let (fa, fb) = (a.frame(), b.frame());
                same_axis(fa.origin(), fa.z_axis(), fb.origin(), fb.z_axis())?;
                same_length(a.radius(), b.radius()).then_some(Sense::Same)
            }
            (Self::Cone(a), Self::Cone(b)) => cone_coincidence(a, b),
            (Self::Sphere(a), Self::Sphere(b)) => {
                let close =
                    a.frame().origin().distance(b.frame().origin()) <= tol::SURFACE_COINCIDENCE;
                (close && same_length(a.radius(), b.radius())).then_some(Sense::Same)
            }
            (Self::Torus(a), Self::Torus(b)) => {
                let (fa, fb) = (a.frame(), b.frame());
                parallel(fa.z_axis(), fb.z_axis(), tol::SURFACE_COINCIDENCE_ANGLE)?;
                let close = fa.origin().distance(fb.origin()) <= tol::SURFACE_COINCIDENCE;
                let radii = same_length(a.major_radius(), b.major_radius())
                    && same_length(a.minor_radius(), b.minor_radius());
                (close && radii).then_some(Sense::Same)
            }
            (Self::Extrusion(a), Self::Extrusion(b)) => extrusion_coincidence(a, b),
            (Self::Screw(a), Self::Screw(b)) => {
                let sense = same_motion(a.frame, a.rise, b.frame, b.rise)?;
                let slope = if sense == Sense::Same {
                    b.slope
                } else {
                    -b.slope
                };
                let close = |x: f64, y: f64| same_length(Length::from_mm(x), Length::from_mm(y));
                (close(a.root, b.root)
                    && close(a.outer, b.outer)
                    && close(a.slope * (a.outer - a.root), slope * (b.outer - b.root)))
                .then_some(sense)
            }
            (Self::Revolution(a), Self::Revolution(b)) => revolution_coincidence(a, b),
            _ => None,
        }
    }
}

fn plane_coincidence(a: &Plane, b: &Plane) -> Option<Sense> {
    let (fa, fb) = (a.frame(), b.frame());
    let sense = parallel(fa.z_axis(), fb.z_axis(), tol::SURFACE_COINCIDENCE_ANGLE)?;
    let offset = (fb.origin() - fa.origin()).dot(fa.z_axis()).abs();
    (offset <= tol::SURFACE_COINCIDENCE).then_some(sense)
}

fn cone_coincidence(a: &Cone, b: &Cone) -> Option<Sense> {
    let (fa, fb) = (a.frame(), b.frame());
    if same_axis(fa.origin(), fa.z_axis(), fb.origin(), fb.z_axis())? != Sense::Same
        || !same_angle(a.half_angle(), b.half_angle())
    {
        return None;
    }
    // Comparing radii at a common height, rather than apices, stays accurate
    // when the apex is far away.
    let height = (fb.origin() - fa.origin()).dot(fa.z_axis());
    let radius = a.radius() + height * libm::tan(a.half_angle().radians());
    same_length(radius, b.radius()).then_some(Sense::Same)
}

fn extrusion_coincidence(a: &Extrusion, b: &Extrusion) -> Option<Sense> {
    let direction = parallel(a.direction(), b.direction(), tol::SURFACE_COINCIDENCE_ANGLE)?;
    let curve = a.generatrix().coincidence(b.generatrix())?;
    // The normal is the generatrix tangent crossed with the direction.
    Some(direction.then(curve))
}

fn revolution_coincidence(a: &Revolution, b: &Revolution) -> Option<Sense> {
    let (axis, other) = (a.axis(), b.axis());
    let turning = same_axis(
        axis.origin(),
        axis.direction(),
        other.origin(),
        other.direction(),
    )?;
    let curve = a.generatrix().coincidence(b.generatrix())?;
    // The normal is the turning direction crossed with the generatrix tangent.
    Some(turning.then(curve))
}

/// Whether two lengths agree within [`tol::LINEAR_RESOLUTION`].
fn same_curve_length(a: Length, b: Length) -> bool {
    (a - b).abs() <= tol::LINEAR_RESOLUTION
}

impl Curve {
    /// Whether `self` and `other` are the same curve within
    /// [`tol::LINEAR_RESOLUTION`] and [`tol::ANGULAR_RESOLUTION`], and if so
    /// whether their tangents agree.
    ///
    /// Curves of different kinds never coincide. Lines coincide as lines;
    /// circles by centre, plane and radius; ellipses by centre, plane, major
    /// axis line (unless the ellipse is round within the resolution) and
    /// radii. Helices compare radius and screw motion, allowing whole
    /// turns of axial offset. Polylines compare points in order.
    #[must_use]
    pub fn coincidence(&self, other: &Self) -> Option<Sense> {
        let near = |a: Point3, b: Point3| a.distance(b) <= tol::LINEAR_RESOLUTION;
        match (self, other) {
            (Self::Line(a), Self::Line(b)) => {
                let sense = parallel(a.direction(), b.direction(), tol::ANGULAR_RESOLUTION)?;
                (distance_to_line(b.origin(), a.origin(), a.direction()) <= tol::LINEAR_RESOLUTION)
                    .then_some(sense)
            }
            (Self::Circle(a), Self::Circle(b)) => {
                let (fa, fb) = (a.frame(), b.frame());
                let sense = parallel(fa.z_axis(), fb.z_axis(), tol::ANGULAR_RESOLUTION)?;
                (near(fa.origin(), fb.origin()) && same_curve_length(a.radius(), b.radius()))
                    .then_some(sense)
            }
            (Self::Helix(a), Self::Helix(b)) => {
                let sense = same_motion(a.frame, a.rise, b.frame, b.rise)?;
                same_curve_length(Length::from_mm(a.radius), Length::from_mm(b.radius))
                    .then_some(sense)
            }
            (Self::Ellipse(a), Self::Ellipse(b)) => {
                let (fa, fb) = (a.frame(), b.frame());
                let sense = parallel(fa.z_axis(), fb.z_axis(), tol::ANGULAR_RESOLUTION)?;
                let round = a.major_radius() - a.minor_radius() <= tol::LINEAR_RESOLUTION;
                let axes =
                    round || parallel(fa.x_axis(), fb.x_axis(), tol::ANGULAR_RESOLUTION).is_some();
                let radii = same_curve_length(a.major_radius(), b.major_radius())
                    && same_curve_length(a.minor_radius(), b.minor_radius());
                (near(fa.origin(), fb.origin()) && axes && radii).then_some(sense)
            }
            (Self::Polyline(a), Self::Polyline(b)) => {
                let same = a.points().len() == b.points().len()
                    && a.points().iter().zip(b.points()).all(|(&p, &q)| near(p, q));
                same.then_some(Sense::Same)
            }
            _ => None,
        }
    }
}
