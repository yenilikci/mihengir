//! Mass properties of bodies: volume, area, centre of mass and inertia
//! (plan section 3.5).
//!
//! [`mass_properties`] integrates over the exact faces of a body, not over a
//! tessellation, and returns each value with a bound on its error obtained
//! by refining the integration until the bound is within
//! [`tol::MASS_PROPERTIES_ACCURACY`] of the value's scale.
//!
//! # Method
//!
//! The divergence theorem turns each integral over the solid into one over
//! its faces, and Green's theorem turns each face integral into one along the
//! face's loops in the parameter plane of its surface, with an inner
//! integral that is exact for every surface kind. The loop integrals run
//! along the edges by adaptive Gauss–Kronrod quadrature; the difference
//! between the 15-point Kronrod and the 7-point Gauss sums of each panel
//! bounds its error. ADR 0008 records the choices.
//!
//! # Conventions
//!
//! - The density is one: the mass is the volume, in mm³, and the inertia is
//!   in mm⁵. Multiply by a density for physical units.
//! - The inertia tensor about a point *p* is
//!   ∫ (|*r*|² 𝟙 − *r* *r*ᵀ) d*V* with *r* = *x* − *p*, in world axes: its
//!   diagonal holds the moments of inertia about the axes through *p*, its
//!   other entries the negated products of inertia.
//! - Voids count negatively: the properties are those of the material.
//!
//! # What the bounds cover
//!
//! The error bounds cover the integration and the arithmetic that combines
//! the integrals (see [`Bounded`]), not the modelling tolerance: edges lie
//! on their faces' surfaces only within [`tol::LINEAR_RESOLUTION`], so the
//! solid itself is known only within [`tol::volume_resolution`] of its area.

mod bounds;
mod integrate;

use glam::DVec3;

pub use self::bounds::{BoundingBox, bounding_box, bounding_box_while};
use self::integrate::{AREA, COMPONENTS, FIRST, Integral, SECOND, VOLUME, integrate};
use crate::geom::GeomError;
use crate::math::{Area, Interval, Length, MathError, Point3, Volume};
use crate::tol;
use crate::topo::{Body, FaceId, LoopId, Shell, TopoError};

/// A computed value with a bound on its error.
///
/// The bound is the integration's converged error estimate, the summed
/// differences between Kronrod and Gauss sums, carried through the
/// arithmetic that combines the integrals by outward-rounded intervals. For
/// the smooth integrands of mass properties it exceeds the truncation error
/// by orders of magnitude; it does not count the rounding of the sums
/// themselves, about 1e-15 of the value, nor the modelling tolerance (see
/// the [module documentation](self)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounded<T, E = T> {
    /// The computed value.
    pub value: T,
    /// The bound on the distance between [`value`](Self::value) and the
    /// exact value: for a point, on the Euclidean distance; for a tensor, on
    /// each entry.
    pub error: E,
}

/// A symmetric second-moment tensor of a solid of unit density, such as an
/// inertia tensor, in mm⁵.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inertia([[f64; 3]; 3]);

impl Inertia {
    /// The tensor with entries `entries`, in mm⁵, row by row.
    #[must_use]
    pub const fn from_mm5(entries: [[f64; 3]; 3]) -> Self {
        Self(entries)
    }

    /// The entries in mm⁵, row by row, along the world axes.
    #[must_use]
    pub const fn mm5(&self) -> [[f64; 3]; 3] {
        self.0
    }
}

/// The mass properties of a body of unit density, each with an error bound.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct MassProperties {
    /// The volume, which is also the mass.
    pub volume: Bounded<Volume>,
    /// The area of the boundary, voids included.
    pub area: Bounded<Area>,
    /// The centre of mass; its error bounds the distance to the exact one.
    pub centre_of_mass: Bounded<Point3, Length>,
    /// The inertia tensor about the centre of mass.
    pub inertia: Bounded<Inertia>,
    /// The inertia tensor about the world origin.
    pub inertia_at_origin: Bounded<Inertia>,
}

/// Why mass properties could not be computed.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum PropsError {
    /// A loop that passes through two or more singular points of its
    /// surface, or whose angle span is wider than two turns: its region of
    /// the parameter plane is not determined without parameter-space curves
    /// (ADR 0006).
    #[error("loop {loop_id:?} of face {face:?} cannot be traced in the parameter plane")]
    UnsupportedLoop {
        /// The face.
        face: FaceId,
        /// The loop.
        loop_id: LoopId,
    },
    /// The densities on a face are not finite.
    #[error("the densities on face {face:?} are not finite")]
    NonFinite {
        /// The face.
        face: FaceId,
    },
    /// The error bounds did not meet their targets within the panel budget.
    #[error("the integration did not converge within {budget} panels")]
    BudgetExceeded {
        /// The number of panels allowed.
        budget: usize,
    },
    /// A volume too close to zero, within its error bound, to locate the
    /// centre of mass.
    #[error("the volume {volume} is too close to zero to locate a centre of mass")]
    ZeroVolume {
        /// The computed volume.
        volume: Volume,
    },
    /// The body has no faces, so it has no extent.
    #[error("the body is empty")]
    EmptyBody,
    /// The body refers to a missing entity.
    #[error(transparent)]
    Topology(#[from] TopoError),
    /// A projection onto a surface failed.
    #[error(transparent)]
    Geometry(#[from] GeomError),
    /// An integral or a bound is not a valid interval.
    #[error(transparent)]
    Math(#[from] MathError),
}

impl PropsError {
    /// The stable code of this error, for diagnostics and documentation.
    /// Wrapped errors report their own code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedLoop { .. } => "E_UNSUPPORTED_LOOP",
            Self::NonFinite { .. } => "E_NON_FINITE_INTEGRAND",
            Self::BudgetExceeded { .. } => "E_INTEGRATION_BUDGET_EXCEEDED",
            Self::ZeroVolume { .. } => "E_ZERO_VOLUME",
            Self::EmptyBody => "E_EMPTY_BODY",
            Self::Topology(error) => error.code(),
            Self::Geometry(error) => error.code(),
            Self::Math(error) => error.code(),
        }
    }
}

/// The mass properties of `body`, integrated exactly over its faces.
///
/// The integrals are refined until every error bound is within
/// [`tol::MASS_PROPERTIES_ACCURACY`] of its value's scale: the volume and
/// the area of themselves, the centre of mass of the radius of gyration
/// √(tr *I* / *V*) (or of [`tol::CLOSED_FORM_ACCURACY`] if that is larger,
/// below which no point is resolved), each inertia tensor's entries of its
/// trace. The bounds of the centre of mass and the inertia follow from those
/// of the integrals by interval arithmetic.
///
/// # Errors
///
/// - [`PropsError::UnsupportedLoop`] for a loop through two or more
///   singular points.
/// - [`PropsError::ZeroVolume`] for a body whose volume is not
///   distinguishable from zero, such as one without solids.
/// - [`PropsError::BudgetExceeded`] or [`PropsError::NonFinite`] if the
///   integration does not converge.
/// - [`PropsError::Geometry`] if a projection fails, and
///   [`PropsError::Topology`] for a body with missing entities.
pub fn mass_properties(body: &Body) -> Result<MassProperties, PropsError> {
    let faces: Vec<FaceId> = body.faces().map(|(id, _)| id).collect();
    let integral = integrate(body, &faces, scales, |integral| {
        assemble(integral).is_ok_and(|props| props.within(tol::MASS_PROPERTIES_ACCURACY))
    })?;
    assemble(&integral)
}

/// The volume of `body`, integrated over its faces until its error bound is
/// within [`tol::volume_resolution`] of the body's area: what the volume
/// contracts of a boolean need, and all a body thinner than
/// [`mass_properties`] can resolve still has (ADR 0015). Zero, exactly, for
/// a body without faces.
///
/// # Errors
///
/// As [`mass_properties`], except that a volume indistinguishable from zero
/// is not an error.
pub fn volume(body: &Body) -> Result<Bounded<Volume>, PropsError> {
    let faces: Vec<FaceId> = body.faces().map(|(id, _)| id).collect();
    let resolution = |values: &[f64; COMPONENTS]| {
        tol::volume_resolution(Area::from_mm2(values[AREA].abs())).mm3()
    };
    let integral = integrate(
        body,
        &faces,
        |values| {
            let mut scales = [f64::INFINITY; COMPONENTS];
            scales[VOLUME] = resolution(values);
            scales
        },
        |integral| integral.error[VOLUME] <= resolution(&integral.value),
    )?;
    Ok(Bounded {
        value: Volume::from_mm3(integral.value[VOLUME]),
        error: Volume::from_mm3(integral.error[VOLUME]),
    })
}

/// The natural size of each integral, which weighs its error bound when the
/// integration picks a panel to refine: the volume and the area themselves,
/// the polar moment ∫ |*r*|² d*V* for the second moments, and for the first
/// moments the geometric mean of the volume and the polar moment, which
/// bounds them.
fn scales(values: &[f64; COMPONENTS]) -> [f64; COMPONENTS] {
    let polar = (0..3).map(|i| values[SECOND[i][i]]).sum::<f64>().abs();
    let mut scales = [polar; COMPONENTS];
    scales[VOLUME] = values[VOLUME].abs();
    scales[FIRST..FIRST + 3].fill(libm::sqrt(values[VOLUME].abs() * polar));
    scales[AREA] = values[AREA].abs();
    scales
}

impl MassProperties {
    /// Whether every error bound is within `accuracy` of its value's scale,
    /// as [`mass_properties`] promises.
    fn within(&self, accuracy: f64) -> bool {
        let volume = self.volume.value.mm3().abs();
        let largest =
            |inertia: Inertia| inertia.0.iter().flatten().fold(0.0, |m: f64, e| m.max(*e));
        let trace = |inertia: Inertia| (0..3).map(|i| inertia.0[i][i]).sum::<f64>().abs();
        let central = trace(self.inertia.value);
        let gyration = libm::sqrt(central / volume);
        let centre = (accuracy * gyration).max(tol::CLOSED_FORM_ACCURACY.mm());
        self.volume.error.mm3() <= accuracy * volume
            && self.area.error.mm2() <= accuracy * self.area.value.mm2()
            && self.centre_of_mass.error.mm() <= centre
            && largest(self.inertia.error) <= accuracy * central
            && largest(self.inertia_at_origin.error)
                <= accuracy * trace(self.inertia_at_origin.value)
    }
}

/// The signed volume of `shell` and its area, the volume refined until its
/// error bound is within [`tol::volume_resolution`] of the area: enough to
/// tell which way the shell faces. `None` if a loop of the shell passes
/// through two or more singular points.
pub(crate) fn shell_volume(
    body: &Body,
    shell: &Shell,
) -> Result<Option<(Volume, Area)>, PropsError> {
    let resolution = |values: &[f64; COMPONENTS]| {
        tol::volume_resolution(Area::from_mm2(values[AREA].abs())).mm3()
    };
    let integral = integrate(
        body,
        shell.faces(),
        |values| {
            let mut scales = [f64::INFINITY; COMPONENTS];
            scales[VOLUME] = resolution(values);
            scales
        },
        |integral| integral.error[VOLUME] <= resolution(&integral.value),
    );
    match integral {
        Ok(integral) => Ok(Some((
            Volume::from_mm3(integral.value[VOLUME]),
            Area::from_mm2(integral.value[AREA]),
        ))),
        Err(PropsError::UnsupportedLoop { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The value and the error bound of an interval: its midpoint and the
/// larger distance from it to an end, rounded up.
fn split(interval: Interval) -> (f64, f64) {
    let middle = interval.midpoint();
    let error = (interval.hi() - middle)
        .max(middle - interval.lo())
        .next_up();
    (middle, error)
}

/// The inertia tensor of second moments `moments` about the same point:
/// tr(*J*) 𝟙 − *J*.
fn inertia(moments: &[[Interval; 3]; 3]) -> Bounded<Inertia> {
    let trace = moments[0][0] + moments[1][1] + moments[2][2];
    let (mut value, mut error) = ([[0.0; 3]; 3], [[0.0; 3]; 3]);
    for i in 0..3 {
        for j in 0..3 {
            let entry = if i == j {
                trace - moments[i][j]
            } else {
                -moments[i][j]
            };
            (value[i][j], error[i][j]) = split(entry);
        }
    }
    Bounded {
        value: Inertia(value),
        error: Inertia(error),
    }
}

/// The mass properties from the integrals about the reference point.
fn assemble(integral: &Integral) -> Result<MassProperties, PropsError> {
    let get = |c: usize| Interval::around(integral.value[c], integral.error[c]);
    let volume = get(VOLUME)?;
    if volume.contains(0.0) {
        return Err(PropsError::ZeroVolume {
            volume: Volume::from_mm3(integral.value[VOLUME]),
        });
    }
    let origin = integral.origin.to_array();
    let (mut first, mut offset, mut centre) = ([volume; 3], [volume; 3], [volume; 3]);
    for i in 0..3 {
        first[i] = get(FIRST + i)?;
        offset[i] = first[i].checked_div(volume)?;
        centre[i] = offset[i] + Interval::point(origin[i])?;
    }
    // About the centre of mass, J − m mᵀ / V; about the world origin, that
    // plus V c cᵀ. Each pair is computed once so that the tensors stay
    // symmetric.
    let (mut central, mut world) = ([[volume; 3]; 3], [[volume; 3]; 3]);
    for i in 0..3 {
        for j in i..3 {
            let moment = get(SECOND[i][j])? - offset[i] * first[j];
            central[i][j] = moment;
            central[j][i] = moment;
            let moment = moment + volume * centre[i] * centre[j];
            world[i][j] = moment;
            world[j][i] = moment;
        }
    }
    let (volume, volume_error) = split(volume);
    let (area, area_error) = split(get(AREA)?);
    let mut position = [0.0; 3];
    let mut squared = 0.0;
    for (p, c) in position.iter_mut().zip(centre) {
        let (value, error) = split(c);
        *p = value;
        squared += error * error;
    }
    Ok(MassProperties {
        volume: Bounded {
            value: Volume::from_mm3(volume),
            error: Volume::from_mm3(volume_error),
        },
        area: Bounded {
            value: Area::from_mm2(area),
            error: Area::from_mm2(area_error),
        },
        centre_of_mass: Bounded {
            value: Point3::from_mm_dvec3(DVec3::from_array(position)),
            error: Length::from_mm(libm::sqrt(squared).next_up()),
        },
        inertia: inertia(&central),
        inertia_at_origin: inertia(&world),
    })
}
