//! Every tolerance the kernel uses.
//!
//! This module is the only place where the kernel compares against an
//! epsilon (plan, section 2: one tolerance module). Each constant states what
//! it bounds, why it has its value and where it is used. Code elsewhere names
//! these constants; it never writes a tolerance literal. Adding a tolerance
//! means adding it here, with the same three answers.
//!
//! Lengths are in millimetres and angles in radians, carried by [`Length`] and
//! [`Angle`]. The values are calibrated together: [`LINEAR_RESOLUTION`] is
//! chosen against [`MAX_MODEL_EXTENT`] and the spacing of `f64`, and the
//! others derive from it. The `const` assertions at the end of the module
//! check the relations at compile time.
//!
//! Tessellation does not use one fixed tolerance: plan section 3.1 makes it a
//! chord deviation chosen per use, carried by [`ChordDeviation`].

use crate::math::{Angle, Area, Length, Volume};

/// Largest coordinate magnitude, in millimetres, for which the tolerances in
/// this module are calibrated: 100 m.
///
/// **Bounds** the size of a model: every coordinate is expected to lie within
/// ±`MAX_MODEL_EXTENT` of the origin.
///
/// **Why** 1e5 mm: it covers mechanical parts, assemblies and buildings with
/// room to spare, and at that magnitude the spacing of `f64` values is
/// 2⁻³⁶ mm ≈ 1.46e-11 mm, so [`LINEAR_RESOLUTION`] stays more than 6e4 units
/// in the last place above rounding noise.
///
/// **Used** to derive [`ANGULAR_RESOLUTION`].
/// [`Body::check`](crate::topo::Body::check) rejects a vertex beyond this
/// extent.
pub const MAX_MODEL_EXTENT: Length = Length::from_mm(1e5);

/// Distance below which two points are the same point: 1e-6 mm (1 nm).
///
/// **Bounds** the positional error the kernel tolerates anywhere: a vertex
/// within this distance of a surface lies on it, two vertices within this
/// distance coincide, and a vector shorter than this has no direction.
///
/// **Why** 1e-6 mm: it is far below any manufacturing tolerance, yet more
/// than 6e4 units in the last place of a coordinate at [`MAX_MODEL_EXTENT`],
/// which leaves room for the rounding error that chains of transforms and
/// intersections accumulate.
///
/// **Used** by [`UnitVector3::new`](crate::math::UnitVector3::new) to reject
/// zero vectors, and as the base of [`SURFACE_COINCIDENCE`],
/// [`NEWTON_CONVERGENCE`], [`MIN_CHORD_DEVIATION`],
/// [`CLOSED_FORM_ACCURACY`] and [`parameter_resolution`]. The boolean
/// engine's plane lookup and the torture corpus decide with it whether a
/// triangle lies on a face plane. In [`geom`](crate::geom) it is the
/// smallest radius of a curve or surface and of a polyline segment, it
/// decides whether a point sits at the apex of a cone or on the axis of a
/// revolution, and whether two curves coincide.
/// [`Body::check`](crate::topo::Body::check) compares against it whether a
/// vertex lies at its edge's end, an edge on its faces' surfaces, two
/// vertices of an edge apart, and a surface singular at a loop's point.
pub const LINEAR_RESOLUTION: Length = Length::from_mm(1e-6);

/// Angle below which two directions are parallel: 1e-11 rad.
///
/// **Bounds** the angular error the kernel tolerates between directions that
/// are meant to be equal, such as the axes of two coaxial cylinders.
///
/// **Why** [`LINEAR_RESOLUTION`] / [`MAX_MODEL_EXTENT`]: two lines through a
/// common point that differ by this angle stay within the linear resolution
/// of each other across the whole model extent, so a parallelism decision
/// never contradicts a coincidence decision.
///
/// **Used** as the base of [`SURFACE_COINCIDENCE_ANGLE`], to decide whether
/// two curves coincide and whether the generatrix line of a revolution lies
/// on its axis, and in
/// [`RigidTransform::from_rows`](crate::math::RigidTransform::from_rows) to
/// decide whether a matrix is a rotation. The search for contacts between the
/// edges of a rebuilt face (ADR 0027) uses it to decide whether two edges run
/// parallel at a sample, where rounding decides the sign of their angle.
/// Parallelism tests in the analytic intersection classification (milestone
/// M1) will compare against it.
pub const ANGULAR_RESOLUTION: Angle =
    Angle::from_radians(LINEAR_RESOLUTION.mm() / MAX_MODEL_EXTENT.mm());

/// Smallest angle between two directions for them to span a plane: 1e-4 rad.
///
/// **Bounds** how close to parallel two directions may be when the kernel
/// derives a perpendicular direction from them by Gram–Schmidt or a cross
/// product, as when it builds a frame from a normal and a reference
/// direction.
///
/// **Why** 1e-4 rad: the derived direction carries a relative error of about
/// four units in the last place divided by the sine of the angle, so at
/// 1e-4 rad it is accurate to about 4 × 2.2e-16 / 1e-4 ≈ 9e-12 rad, inside
/// [`ANGULAR_RESOLUTION`]. Closer to parallel, the result would be less
/// accurate than the kernel promises, so construction fails instead.
///
/// **Used** by [`Frame::new`](crate::math::Frame::new), and in
/// [`geom`](crate::geom) to bound the half angle of a cone away from 0 and
/// π/2, to keep an extrusion direction away from the tangents of its
/// generatrix, and to decide where the derivatives of a revolution span no
/// tangent plane.
pub const MIN_SPANNING_ANGLE: Angle = Angle::from_radians(1e-4);

/// Residual at which Newton iteration on a geometric problem has converged:
/// 1e-8 mm.
///
/// **Bounds** the distance, in millimetres, between a refined point and the
/// exact surfaces or curves it is solved onto.
///
/// **Why** [`LINEAR_RESOLUTION`] / 100: re-anchored vertices (plan section
/// 3.2, step 4) must land well inside the linear resolution so that validity
/// checks pass with margin and errors do not accumulate across successive
/// booleans. At [`MAX_MODEL_EXTENT`] it is still about 700 units in the last
/// place, so the iteration can reach it.
///
/// **Used** by
/// [`NewtonSettings::GEOMETRIC`](crate::math::NewtonSettings::GEOMETRIC).
pub const NEWTON_CONVERGENCE: Length = Length::from_mm(LINEAR_RESOLUTION.mm() / 100.0);

/// Distance within which two surfaces are interned as one: equal to
/// [`LINEAR_RESOLUTION`].
///
/// **Bounds** the difference in a distance-valued defining parameter (plane
/// offset, axis position, radius) of two surfaces that the surface registry
/// (plan section 3.1) unifies into one canonical instance.
///
/// **Why** equal to the linear resolution: a looser value would unify
/// surfaces whose vertices then lie off the canonical surface by more than
/// the resolution; a tighter value would leave pairs of surfaces that every
/// validity check treats as coincident but the registry treats as distinct.
///
/// **Used** by [`Surface::coincidence`](crate::geom::Surface::coincidence),
/// hence by the [`SurfaceRegistry`](crate::geom::SurfaceRegistry).
pub const SURFACE_COINCIDENCE: Length = LINEAR_RESOLUTION;

/// Angle within which two surfaces are interned as one: equal to
/// [`ANGULAR_RESOLUTION`].
///
/// **Bounds** the difference in a direction-valued defining parameter (plane
/// normal, cylinder or cone axis) of two surfaces that the surface registry
/// unifies.
///
/// **Why** equal to the angular resolution, for the reason given at
/// [`SURFACE_COINCIDENCE`]: within it, the two surfaces stay within the
/// linear resolution of each other across the model extent.
///
/// **Used** by [`Surface::coincidence`](crate::geom::Surface::coincidence),
/// hence by the [`SurfaceRegistry`](crate::geom::SurfaceRegistry).
pub const SURFACE_COINCIDENCE_ANGLE: Angle = ANGULAR_RESOLUTION;

/// Largest error of a point the kernel computes in closed form: 1e-9 mm.
///
/// **Bounds** how far a point evaluated on an analytic curve or surface, or
/// found by a closed-form projection onto one, may lie from the exact point,
/// for coordinates within [`MAX_MODEL_EXTENT`].
///
/// **Why** [`LINEAR_RESOLUTION`] / 1000: the plan accepts milestone M1 when
/// primitive facts match closed forms to 1e-9 (section 9). At the model
/// extent the spacing of `f64` values is about 1.46e-11 mm, so the bound
/// leaves about 68 units in the last place for the dozen or so rounded
/// operations of an evaluation or a projection; a formula that misses it is
/// wrong, not imprecise.
///
/// **Used** by the closed-form and property tests of [`geom`](crate::geom),
/// and by the planar boolean as the accuracy of a re-anchored vertex: a
/// loop narrower on average than this has no orientation (ADR 0015). Also by
/// the check of a [`profile`](crate::profile), as the distance from which on
/// two segments that leave one point have parted.
pub const CLOSED_FORM_ACCURACY: Length = Length::from_mm(LINEAR_RESOLUTION.mm() / 1000.0);

/// Relative accuracy to which mass properties are integrated: 1e-9.
///
/// **Bounds** the error bound of each mass property, relative to its own
/// scale: the volume and the area relative to themselves, the centre of mass
/// relative to the radius of gyration √(tr *I* / *V*) (but never below
/// [`CLOSED_FORM_ACCURACY`]), and each entry of an inertia tensor relative
/// to the tensor's trace. Refinement stops once every bound is within this
/// fraction of its scale.
///
/// **Why** 1e-9: the plan accepts milestone M1 when primitive facts match
/// closed forms to 1e-9 (section 9). The rounding error of the `f64` sums
/// stays near 1e-15 relative, a million times smaller, so the target is
/// reached in a few refinements and is never lost in rounding.
///
/// **Used** by [`props::mass_properties`](crate::props::mass_properties)
/// and by its property tests, which compare the primitives with their
/// closed forms.
pub const MASS_PROPERTIES_ACCURACY: f64 = 1e-9;

/// Smallest accepted [`ChordDeviation`]: 1e-4 mm.
///
/// **Bounds** how fine a tessellation may be requested.
///
/// **Why** 100 × [`LINEAR_RESOLUTION`]: tessellation vertices are accurate
/// to the linear resolution, so below this value their position error would
/// be more than 1% of the deviation being asked for, and the triangle count
/// grows without improving the result.
///
/// **Used** by [`ChordDeviation::new`], and by scripts for the error above
/// which a bounding box gives the warning `E_LOOSE_BOX`.
pub const MIN_CHORD_DEVIATION: Length = Length::from_mm(100.0 * LINEAR_RESOLUTION.mm());

/// Distance by which the boolean pre-pass moves a proxy face off a face of
/// the other operand that lies on the same plane: 1e-4 mm.
///
/// **Bounds** how far the pre-pass (plan section 3.2, step 1) offsets the
/// proxy mesh of a face of the second operand whose plane is interned with
/// a plane of the first, so that the engine never sees two faces that are
/// coplanar only to rounding. The offset exists only in the proxy:
/// re-anchoring puts every vertex back on the exact planes. The pre-pass
/// uses less where a distinct parallel plane is closer (ADR 0011).
///
/// **Why** 100 × [`LINEAR_RESOLUTION`]: two planes that intern lie within
/// [`SURFACE_COINCIDENCE`] of each other, so after the offset their proxies
/// are at least 99% of it apart, about 7e6 units in the last place of a
/// coordinate at [`MAX_MODEL_EXTENT`], far beyond the rounding that made
/// them only nearly coplanar. It stays a hundred times below
/// [`ChordDeviation::BOOLEAN_PROXY`], the accuracy the proxy promises
/// anyway, so it never resolves a feature the proxy could not.
///
/// **Used** by [`boolean::boolean`](crate::boolean::boolean).
pub const PROXY_OFFSET: Length = Length::from_mm(100.0 * LINEAR_RESOLUTION.mm());

/// Distance from the boundary of a solid within which a point is not
/// classified: equal to [`LINEAR_RESOLUTION`].
///
/// **Bounds** the membership test of a boolean (plan section 3.2, step 5):
/// a sample point closer than this to the boundary of an operand or of the
/// result is ambiguous, and another point is chosen.
///
/// **Why** equal to the linear resolution: a point farther than that from
/// every boundary lies inside or outside each solid whatever the geometry
/// does within its tolerance, so the classification is certain. A slab
/// thinner than 2 × [`LINEAR_RESOLUTION`], which
/// [`Body::check`](crate::topo::Body::check) rejects as flat, holds no
/// unambiguous point at all, so the test cannot tell it from nothing; a
/// slab the check accepts holds unambiguous points from 3 ×
/// [`LINEAR_RESOLUTION`] up. It is independent of [`PROXY_OFFSET`] and a
/// hundred times finer.
///
/// **Used** by [`boolean::boolean`](crate::boolean::boolean).
pub const MEMBERSHIP_TOLERANCE: Length = LINEAR_RESOLUTION;

/// Depth to which faces of a body may reach into one another and still
/// only touch: equal to [`LINEAR_RESOLUTION`].
///
/// **Bounds** the self-intersection and containment steps of
/// [`Body::check`](crate::topo::Body::check) (ADR 0017): two facets that the
/// exact predicates find crossing intersect only if each reaches farther
/// than this past the other's plane on both sides and the two, each shrunk
/// by this, still cross; a vertex closer than this to a shell does not
/// classify against it.
///
/// **Why** equal to the linear resolution: faces that touch, as operands
/// that touch leave them in a boolean result, meet only to the rounding of
/// their vertices, a few units in the last place, which exact predicates on
/// those vertices read as a crossing or as one side. A crossing deeper than
/// the resolution is real whatever the geometry does within its tolerance.
///
/// **Used** by `topo::intersection`.
pub const CONTACT_DEPTH: Length = LINEAR_RESOLUTION;

/// How far the polygon that stands for the loops of a face may leave them
/// where they touch: a tenth of [`CONTACT_DEPTH`].
///
/// **Bounds** how finely `topo::pieces` cuts the edges of a face (ADR 0037).
/// Two pieces that stay farther apart than their chords leave them need no
/// more cuts; two that do not are cut until their chords are within this.
///
/// **Why** a tenth: whether loops cross or only touch is decided on the
/// polygons at [`CONTACT_DEPTH`], so the polygons must be much closer to the
/// loops than that. The number of pieces grows with the square root of the
/// fineness, so a smaller value would cost time and decide nothing.
///
/// **Used** by `topo::pieces`.
pub const LOOP_DEVIATION: Length = Length::from_mm(CONTACT_DEPTH.mm() / 10.0);

/// Smallest conditioning of three planes for their intersection to be a
/// vertex: equal to [`ANGULAR_RESOLUTION`] in radians, 1e-11.
///
/// **Bounds** the absolute value of the determinant of the unit normals of
/// three planes, the volume of the parallelepiped they span, below which
/// re-anchoring (plan section 3.2, step 4) does not compute a vertex as
/// their intersection.
///
/// **Why** equal to the angular resolution: two planes closer than that in
/// angle are parallel to the kernel, and planes that stay within
/// [`SURFACE_COINCIDENCE`] of each other across the operands are interned
/// as one before (ADR 0011), so a smaller determinant has no meaning. Above
/// it, nearly parallel planes still meet, and their intersection moves by
/// the planes' rounding divided by the determinant, along the planes
/// themselves: the vertex stays within [`LINEAR_RESOLUTION`] of each of
/// them, which re-anchoring checks, together with its distance from the
/// proxy vertex.
///
/// **Used** by [`boolean::boolean`](crate::boolean::boolean), to re-anchor
/// vertices, and in its membership test.
pub const MIN_VERTEX_CONDITIONING: f64 = ANGULAR_RESOLUTION.radians();

/// Parameter-space tolerance for a curve or surface parameter.
///
/// `speed` is how far the point moves per unit of the parameter, the norm of
/// the partial derivative: the radius for an angle parameter, 1 mm per mm for
/// an arc-length parameter. The result, [`LINEAR_RESOLUTION`] / `speed`, is
/// the parameter difference below which two parameter values name the same
/// point, in the parameter's own unit.
///
/// **Bounds** coincidence decisions made in parameter space, such as merging
/// boundary samples before triangulating a face or wrapping a value across
/// the seam of a periodic surface.
///
/// **Why** derived, not fixed: parameters of the analytic surfaces mix
/// lengths and angles, so no single number is right for all of them. Mapping
/// the linear resolution through the speed keeps parameter-space and
/// model-space decisions consistent.
///
/// **Used** by tessellation in parameter space (milestone M1), by
/// [`topo`](crate::topo) to decide whether an edge spans one period of a
/// periodic curve, and by the property tests of [`geom`](crate::geom) to
/// compare recovered parameters.
///
/// # Errors
///
/// [`ToleranceError::DegenerateParametrization`] if `speed` is not a positive
/// finite length: the parametrization does not move the point, so no
/// parameter difference is meaningful.
pub fn parameter_resolution(speed: Length) -> Result<f64, ToleranceError> {
    if speed.mm().is_finite() && speed > Length::ZERO {
        Ok(LINEAR_RESOLUTION / speed)
    } else {
        Err(ToleranceError::DegenerateParametrization { speed })
    }
}

/// Volume below which two solids bounded by `area` are the same solid.
///
/// **Bounds** the volume difference between two solids whose boundaries
/// agree everywhere within [`LINEAR_RESOLUTION`]: the boundary of area
/// `area`, moved by at most that distance, sweeps at most
/// [`LINEAR_RESOLUTION`] × `area`.
///
/// **Why** derived, not fixed: a fixed volume would be too strict for large
/// solids and too loose for small ones. Tying it to the linear resolution
/// keeps volume decisions consistent with coincidence decisions.
///
/// **Used** by the boolean torture corpus to compare the volume of a result
/// with its reference, where `area` is the summed area of both operands, and
/// by [`Body::check`](crate::topo::Body::check), which requires each shell's
/// signed volume to lie beyond it, `area` being the shell's own.
#[must_use]
pub fn volume_resolution(area: Area) -> Volume {
    LINEAR_RESOLUTION * area
}

/// Largest distance between a tessellation and the exact geometry it
/// approximates, in millimetres, chosen per use (plan section 3.1).
///
/// The presets cover the three uses the plan names; [`ChordDeviation::new`]
/// accepts any other value from [`MIN_CHORD_DEVIATION`] up.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct ChordDeviation(Length);

impl ChordDeviation {
    /// For previews and rendered views: 0.05 mm.
    ///
    /// Below the size of a pixel for a 200 mm part shown 2000 pixels wide, so
    /// facets are not visible, while curved faces stay cheap to draw.
    pub const PREVIEW: Self = Self(Length::from_mm(0.05));

    /// For the proxy mesh of the boolean engine: 0.01 mm.
    ///
    /// The proxy decides topology only; its vertices are re-anchored on the
    /// exact surfaces afterwards (plan section 3.2). It must resolve features
    /// a few tenths of a millimetre wide and stay cheap enough for hundreds
    /// of holes in one plate.
    pub const BOOLEAN_PROXY: Self = Self(Length::from_mm(0.01));

    /// For the refined proxy a curved boolean retries with: 0.0025 mm, a
    /// quarter of [`Self::BOOLEAN_PROXY`] (ADR 0014).
    ///
    /// A proxy closer to the exact faces separates features the first
    /// proxy merged, at about four times the triangles of each curved face.
    pub const BOOLEAN_PROXY_REFINED: Self = Self(Length::from_mm(0.0025));

    /// For mesh export (STL, 3MF, glTF): 0.005 mm.
    ///
    /// The exported triangles are the final geometry, so the deviation is
    /// an order of magnitude below the resolution of common 3D printers and
    /// below the proxy deviation.
    pub const EXPORT: Self = Self(Length::from_mm(0.005));

    /// The finest deviation allowed: [`MIN_CHORD_DEVIATION`].
    ///
    /// Bounds: equal to the floor [`ChordDeviation::new`] accepts.
    /// Why: the self-intersection check (ADR 0013) confirms an intersection
    /// of facets on curved faces at this deviation before reporting it, so
    /// that only faces closer than it are taken for intersecting.
    /// Used: `topo::intersection`.
    pub const FINEST: Self = Self(MIN_CHORD_DEVIATION);

    /// A chord deviation of `deviation`.
    ///
    /// # Errors
    ///
    /// [`ToleranceError::ChordDeviationOutOfRange`] if `deviation` is below
    /// [`MIN_CHORD_DEVIATION`] or not finite.
    pub fn new(deviation: Length) -> Result<Self, ToleranceError> {
        if deviation.mm().is_finite() && deviation >= MIN_CHORD_DEVIATION {
            Ok(Self(deviation))
        } else {
            Err(ToleranceError::ChordDeviationOutOfRange { given: deviation })
        }
    }

    /// The deviation as a length.
    #[must_use]
    pub const fn length(self) -> Length {
        self.0
    }

    /// Largest distance allowed at the midpoint of a tessellation edge,
    /// between the chord and the exact geometry: 3/4 of the deviation.
    ///
    /// **Bounds** the distance from the midpoint of a triangle edge to the
    /// surface, and from the midpoint of a chord of an edge curve to the
    /// curve.
    ///
    /// **Why** 3/4: where the gap between a flat triangle and its patch of
    /// surface is quadratic, it vanishes at the corners and equals
    /// 4 (*m*₁ λ₂ λ₃ + *m*₂ λ₃ λ₁ + *m*₃ λ₁ λ₂) in barycentric coordinates,
    /// with *m*ᵢ its value at the midpoint of the edge opposite corner *i*.
    /// The products sum to at most 1/3, so the gap stays within 4/3 of the
    /// largest midpoint value, and within the deviation when that value is
    /// within 3/4 of it. Third-order terms are not covered; they shrink
    /// faster than the deviation.
    ///
    /// **Used** by [`mesh::tessellate`](crate::mesh::tessellate) to sample
    /// edges and to refine triangles.
    #[must_use]
    pub fn midpoint_target(self) -> Length {
        self.0 * 0.75
    }
}

/// An invalid tolerance request.
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ToleranceError {
    /// A chord deviation below [`MIN_CHORD_DEVIATION`] or not finite.
    #[error("chord deviation {given} is out of range: it must be finite and at least {min}", min = MIN_CHORD_DEVIATION)]
    ChordDeviationOutOfRange {
        /// The deviation that was asked for.
        given: Length,
    },
    /// A parametrization whose speed is zero, negative or not finite.
    #[error("parametric speed {speed} is not a positive finite length")]
    DegenerateParametrization {
        /// The speed that was given.
        speed: Length,
    },
}

impl ToleranceError {
    /// The stable code of this error, for diagnostics and documentation.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ChordDeviationOutOfRange { .. } => "E_CHORD_DEVIATION_OUT_OF_RANGE",
            Self::DegenerateParametrization { .. } => "E_DEGENERATE_PARAMETRIZATION",
        }
    }
}

// The relations the documentation above relies on, checked at compile time.
const _: () = {
    assert!(CLOSED_FORM_ACCURACY.mm() < NEWTON_CONVERGENCE.mm());
    assert!(NEWTON_CONVERGENCE.mm() < LINEAR_RESOLUTION.mm());
    assert!(LINEAR_RESOLUTION.mm() < MIN_CHORD_DEVIATION.mm());
    assert!(MIN_CHORD_DEVIATION.mm() <= ChordDeviation::EXPORT.0.mm());
    assert!(ChordDeviation::EXPORT.0.mm() <= ChordDeviation::BOOLEAN_PROXY.0.mm());
    assert!(ChordDeviation::BOOLEAN_PROXY.0.mm() <= ChordDeviation::PREVIEW.0.mm());
    assert!(ANGULAR_RESOLUTION.radians() < MIN_SPANNING_ANGLE.radians());
    assert!(1e4 * f64::EPSILON < MASS_PROPERTIES_ACCURACY);
    assert!(SURFACE_COINCIDENCE.mm() < PROXY_OFFSET.mm());
    assert!(PROXY_OFFSET.mm() < ChordDeviation::BOOLEAN_PROXY.0.mm());
    assert!(PROXY_OFFSET.mm() < ChordDeviation::BOOLEAN_PROXY_REFINED.0.mm());
    assert!(MIN_CHORD_DEVIATION.mm() <= ChordDeviation::BOOLEAN_PROXY_REFINED.0.mm());
    assert!(MEMBERSHIP_TOLERANCE.mm() <= LINEAR_RESOLUTION.mm());
    assert!(MEMBERSHIP_TOLERANCE.mm() < PROXY_OFFSET.mm());
    assert!(ANGULAR_RESOLUTION.radians() <= MIN_VERTEX_CONDITIONING);
    assert!(MIN_VERTEX_CONDITIONING < 1.0);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angular_resolution_keeps_lines_within_linear_resolution_across_the_extent() {
        let drift = MAX_MODEL_EXTENT * ANGULAR_RESOLUTION.radians();
        assert!(drift <= LINEAR_RESOLUTION * (1.0 + f64::EPSILON));
    }

    #[test]
    fn chord_deviation_accepts_the_minimum_and_rejects_less() {
        assert_eq!(
            ChordDeviation::new(MIN_CHORD_DEVIATION).map(ChordDeviation::length),
            Ok(MIN_CHORD_DEVIATION)
        );
        let below = MIN_CHORD_DEVIATION * 0.5;
        assert_eq!(
            ChordDeviation::new(below),
            Err(ToleranceError::ChordDeviationOutOfRange { given: below })
        );
        assert!(ChordDeviation::new(Length::from_mm(f64::NAN)).is_err());
        assert!(ChordDeviation::new(Length::from_mm(f64::INFINITY)).is_err());
    }

    #[test]
    fn parameter_resolution_maps_linear_resolution_through_the_speed() {
        // An angle parameter on a circle of radius 10 mm.
        assert_eq!(
            parameter_resolution(Length::from_mm(10.0)),
            Ok(LINEAR_RESOLUTION.mm() / 10.0)
        );
        // An arc-length parameter.
        assert_eq!(
            parameter_resolution(Length::from_mm(1.0)),
            Ok(LINEAR_RESOLUTION.mm())
        );
        for speed in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let speed = Length::from_mm(speed);
            assert!(parameter_resolution(speed).is_err());
        }
    }

    #[test]
    fn volume_resolution_is_the_boundary_swept_by_the_linear_resolution() {
        let area = Area::from_mm2(600.0);
        assert_eq!(
            volume_resolution(area).mm3(),
            LINEAR_RESOLUTION.mm() * 600.0
        );
    }

    #[test]
    fn error_codes_are_stable() {
        let given = Length::ZERO;
        assert_eq!(
            ToleranceError::ChordDeviationOutOfRange { given }.code(),
            "E_CHORD_DEVIATION_OUT_OF_RANGE"
        );
        assert_eq!(
            ToleranceError::DegenerateParametrization { speed: given }.code(),
            "E_DEGENERATE_PARAMETRIZATION"
        );
    }
}
