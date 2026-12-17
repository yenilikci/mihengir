//! Rigid transforms and orthonormal frames.

use core::ops::Mul;

use glam::{DAffine3, DMat3, DMat4, DVec3};

use super::{Angle, MathError, Point3, UnitVector3, Vector3};
use crate::tol;

/// A proper rigid motion: a rotation followed by a translation.
///
/// The inverse is computed in closed form when the transform is built (the
/// transposed rotation and the back-rotated, negated translation) and kept
/// alongside it. [`RigidTransform::inverse`] swaps the two, so inversion is
/// exact: `t.inverse().inverse() == t` and
/// `(a * b).inverse() == b.inverse() * a.inverse()` hold bit for bit.
/// Applying a transform and then its inverse returns a point to within
/// rounding error, a few units in the last place of its coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigidTransform {
    forward: DAffine3,
    inverse: DAffine3,
}

impl RigidTransform {
    /// The transform that changes nothing.
    pub const IDENTITY: Self = Self {
        forward: DAffine3::IDENTITY,
        inverse: DAffine3::IDENTITY,
    };

    /// The translation by `offset`.
    #[must_use]
    pub fn translation(offset: Vector3) -> Self {
        let offset = offset.to_mm_dvec3();
        Self {
            forward: DAffine3::from_translation(offset),
            inverse: DAffine3::from_translation(-offset),
        }
    }

    /// The rotation by `angle` about the line through the origin along
    /// `axis`, counter-clockwise when the axis points at the viewer.
    #[must_use]
    pub fn rotation(axis: UnitVector3, angle: Angle) -> Self {
        Self::from_rotation_translation(
            DMat3::from_axis_angle(axis.to_dvec3(), angle.radians()),
            DVec3::ZERO,
        )
    }

    /// The transform `x ↦ rotation · x + translation`, for an orthonormal
    /// `rotation` with determinant one.
    fn from_rotation_translation(rotation: DMat3, translation: DVec3) -> Self {
        let inverse_rotation = rotation.transpose();
        Self {
            forward: DAffine3::from_mat3_translation(rotation, translation),
            inverse: DAffine3::from_mat3_translation(
                inverse_rotation,
                -(inverse_rotation * translation),
            ),
        }
    }

    /// The transform with the given matrix: each row holds three entries of
    /// the rotation and, last, one of the translation in millimetres, so
    /// that coordinate *i* of the image of *p* is
    /// `rows[i][0]·x + rows[i][1]·y + rows[i][2]·z + rows[i][3]`. The
    /// entries are kept bit for bit; [`to_rows`](Self::to_rows) returns
    /// them.
    ///
    /// # Errors
    ///
    /// [`MathError::NotRigid`] if an entry is not finite, or if the rotation
    /// deviates from an orthonormal matrix with determinant one by more than
    /// [`tol::ANGULAR_RESOLUTION`].
    pub fn from_rows(rows: [[f64; 4]; 3]) -> Result<Self, MathError> {
        let [r0, r1, r2] = rows;
        let columns: [DVec3; 4] = core::array::from_fn(|i| DVec3::new(r0[i], r1[i], r2[i]));
        let [x, y, z, translation] = columns;
        if !columns.iter().all(|column| column.is_finite()) {
            return Err(MathError::NotRigid {
                deviation: f64::NAN,
            });
        }
        let deviation = [
            x.dot(x) - 1.0,
            y.dot(y) - 1.0,
            z.dot(z) - 1.0,
            x.dot(y),
            y.dot(z),
            z.dot(x),
            x.cross(y).dot(z) - 1.0,
        ]
        .into_iter()
        .fold(0.0, |max: f64, d| max.max(d.abs()));
        if deviation <= tol::ANGULAR_RESOLUTION.radians() {
            Ok(Self::from_rotation_translation(
                DMat3::from_cols(x, y, z),
                translation,
            ))
        } else {
            Err(MathError::NotRigid { deviation })
        }
    }

    /// The matrix by rows, as [`from_rows`](Self::from_rows) takes it.
    #[must_use]
    pub fn to_rows(self) -> [[f64; 4]; 3] {
        let DAffine3 {
            matrix3: m,
            translation: t,
        } = self.forward;
        core::array::from_fn(|i| [m.x_axis[i], m.y_axis[i], m.z_axis[i], t[i]])
    }

    /// The transform with its rotation replaced by the nearest one that is
    /// orthonormal up to rounding.
    ///
    /// [`from_rows`](Self::from_rows) keeps a matrix that is off by as much
    /// as [`tol::ANGULAR_RESOLUTION`], and along a chain of motions such
    /// errors add up. This is one step of Newton's method for the polar
    /// decomposition, which squares the error.
    pub(crate) fn orthonormalized(self) -> Self {
        let m = self.forward.matrix3;
        let rotation = m * (DMat3::from_diagonal(DVec3::splat(3.0)) - m.transpose() * m) * 0.5;
        Self::from_rotation_translation(rotation, self.forward.translation)
    }

    /// The inverse transform.
    #[must_use]
    pub const fn inverse(self) -> Self {
        Self {
            forward: self.inverse,
            inverse: self.forward,
        }
    }

    /// The image of `point`.
    #[must_use]
    pub fn transform_point(self, point: Point3) -> Point3 {
        Point3::from_mm_dvec3(self.forward.transform_point3(point.to_mm_dvec3()))
    }

    /// The image of `vector`: rotated, not translated.
    #[must_use]
    pub fn transform_vector(self, vector: Vector3) -> Vector3 {
        Vector3::from_mm_dvec3(self.forward.transform_vector3(vector.to_mm_dvec3()))
    }

    /// The image of `direction`: rotated, not translated.
    #[must_use]
    pub fn transform_direction(self, direction: UnitVector3) -> UnitVector3 {
        // A rotation preserves length up to rounding, so the result is a unit vector.
        UnitVector3::new_unchecked(self.forward.transform_vector3(direction.to_dvec3()))
    }

    /// The transform as a homogeneous 4 × 4 matrix in millimetres, for
    /// renderers and exporters.
    #[must_use]
    pub fn to_mat4(self) -> DMat4 {
        DMat4::from(self.forward)
    }
}

/// Composition: `a * b` applies `b` first, then `a`, as matrix products do.
impl Mul for RigidTransform {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        Self {
            forward: self.forward * rhs.forward,
            inverse: rhs.inverse * self.inverse,
        }
    }
}

/// A right-handed orthonormal frame: an origin and three mutually
/// perpendicular unit axes with `x × y = z`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    origin: Point3,
    x: UnitVector3,
    y: UnitVector3,
    z: UnitVector3,
}

impl Frame {
    /// The world frame: the origin and the coordinate axes.
    pub const WORLD: Self = Self {
        origin: Point3::ORIGIN,
        x: UnitVector3::X,
        y: UnitVector3::Y,
        z: UnitVector3::Z,
    };

    /// The frame at `origin` with z axis `z` and x axis the component of
    /// `x_reference` perpendicular to `z`.
    ///
    /// # Errors
    ///
    /// [`MathError::DegenerateFrame`] if `x_reference` is within
    /// [`tol::MIN_SPANNING_ANGLE`] of `z` or of its opposite, where the x
    /// axis could not be derived to the kernel's angular accuracy.
    pub fn new(
        origin: Point3,
        z: UnitVector3,
        x_reference: UnitVector3,
    ) -> Result<Self, MathError> {
        let z_dvec = z.to_dvec3();
        let cosine = x_reference.dot(z);
        // The rejection of the reference from z; its length is the sine of
        // the angle between them.
        let rejection = x_reference.to_dvec3() - z_dvec * cosine;
        let sine = rejection.length();
        if sine < tol::MIN_SPANNING_ANGLE.sin() {
            let angle = Angle::from_radians(libm::atan2(sine, cosine.abs()));
            return Err(MathError::DegenerateFrame { angle });
        }
        let x = rejection / sine;
        Ok(Self {
            origin,
            x: UnitVector3::new_unchecked(x),
            y: UnitVector3::new_unchecked(z_dvec.cross(x)),
            z,
        })
    }

    /// The origin.
    #[must_use]
    pub const fn origin(self) -> Point3 {
        self.origin
    }

    /// The x axis.
    #[must_use]
    pub const fn x_axis(self) -> UnitVector3 {
        self.x
    }

    /// The y axis.
    #[must_use]
    pub const fn y_axis(self) -> UnitVector3 {
        self.y
    }

    /// The z axis.
    #[must_use]
    pub const fn z_axis(self) -> UnitVector3 {
        self.z
    }

    /// The transform from coordinates in this frame to world coordinates.
    /// Its inverse maps world coordinates into the frame.
    #[must_use]
    pub fn to_world(self) -> RigidTransform {
        RigidTransform::from_rotation_translation(
            DMat3::from_cols(self.x.to_dvec3(), self.y.to_dvec3(), self.z.to_dvec3()),
            self.origin.to_mm_dvec3(),
        )
    }

    /// This frame moved by `transform`.
    #[must_use]
    pub fn transformed(self, transform: RigidTransform) -> Self {
        Self {
            origin: transform.transform_point(self.origin),
            x: transform.transform_direction(self.x),
            y: transform.transform_direction(self.y),
            z: transform.transform_direction(self.z),
        }
    }

    /// The mirror image at the plane x = 0 with its z axis reversed. The image
    /// of a right-handed frame is left-handed, so one axis has to turn round.
    /// What lies in the xy plane, such as a circle, keeps its coordinates.
    #[must_use]
    pub(crate) fn mirrored_in_plane(self) -> Self {
        Self {
            origin: self.origin.mirrored(),
            x: self.x.mirrored(),
            y: self.y.mirrored(),
            z: -self.z.mirrored(),
        }
    }

    /// As [`mirrored_in_plane`](Self::mirrored_in_plane), but with the y axis
    /// reversed and the z axis kept: for a surface, whose normal or axis z is.
    #[must_use]
    pub(crate) fn mirrored_about_axis(self) -> Self {
        Self {
            origin: self.origin.mirrored(),
            x: self.x.mirrored(),
            y: -self.y.mirrored(),
            z: self.z.mirrored(),
        }
    }
}

#[cfg(test)]
mod tests {
    use core::f64::consts::FRAC_PI_2;

    use super::*;

    fn assert_near(actual: Point3, expected: Point3) {
        let distance = actual.distance(expected);
        assert!(
            distance <= tol::LINEAR_RESOLUTION,
            "{actual:?} is {distance} from {expected:?}"
        );
    }

    #[test]
    fn quarter_turn_about_z_maps_x_to_y() {
        let turn = RigidTransform::rotation(UnitVector3::Z, Angle::from_radians(FRAC_PI_2));
        assert_near(
            turn.transform_point(Point3::from_mm(1.0, 0.0, 0.0)),
            Point3::from_mm(0.0, 1.0, 0.0),
        );
        assert_near(
            turn.transform_point(Point3::from_mm(0.0, 1.0, 5.0)),
            Point3::from_mm(-1.0, 0.0, 5.0),
        );
    }

    #[test]
    fn translation_moves_points_but_not_vectors() {
        let offset = Vector3::from_mm(1.0, 2.0, 3.0);
        let shift = RigidTransform::translation(offset);
        assert_eq!(
            shift.transform_point(Point3::ORIGIN),
            Point3::from_mm(1.0, 2.0, 3.0)
        );
        assert_eq!(shift.transform_vector(offset), offset);
        assert_eq!(shift.transform_direction(UnitVector3::X), UnitVector3::X);
        assert_eq!(
            shift
                .inverse()
                .transform_point(Point3::from_mm(1.0, 2.0, 3.0)),
            Point3::ORIGIN
        );
    }

    #[test]
    fn composition_applies_the_right_operand_first() {
        let turn = RigidTransform::rotation(UnitVector3::Z, Angle::from_degrees(90.0));
        let shift = RigidTransform::translation(Vector3::from_mm(10.0, 0.0, 0.0));
        // Rotate (1, 0, 0) to (0, 1, 0), then shift to (10, 1, 0).
        assert_near(
            (shift * turn).transform_point(Point3::from_mm(1.0, 0.0, 0.0)),
            Point3::from_mm(10.0, 1.0, 0.0),
        );
        // Shift to (11, 0, 0), then rotate to (0, 11, 0).
        assert_near(
            (turn * shift).transform_point(Point3::from_mm(1.0, 0.0, 0.0)),
            Point3::from_mm(0.0, 11.0, 0.0),
        );
    }

    #[test]
    fn rows_round_trip_and_only_rigid_ones_are_accepted() {
        let t = RigidTransform::translation(Vector3::from_mm(1.0, 2.0, 3.0))
            * RigidTransform::rotation(UnitVector3::Z, Angle::from_radians(FRAC_PI_2));
        let rows = t.to_rows();
        assert_eq!(rows.map(|row| row[3]), [1.0, 2.0, 3.0]);
        assert_eq!((rows[0][1], rows[1][0]), (-1.0, 1.0));
        let read = RigidTransform::from_rows(rows);
        assert_eq!(read.map(RigidTransform::to_rows), Ok(rows));
        assert_eq!(
            read.map(|read| read.transform_point(Point3::from_mm(4.0, 5.0, 6.0))),
            Ok(t.transform_point(Point3::from_mm(4.0, 5.0, 6.0)))
        );

        let code = |row: usize, column: usize, value: f64| {
            let mut rows = RigidTransform::IDENTITY.to_rows();
            rows[row][column] = value;
            RigidTransform::from_rows(rows).map_err(|e| e.code())
        };
        for value in [2.0, -1.0, 0.0, f64::NAN, f64::INFINITY] {
            assert_eq!(code(2, 2, value), Err("E_NOT_RIGID"));
        }
        assert_eq!(code(0, 1, 0.1), Err("E_NOT_RIGID"));
        for value in [f64::NAN, f64::NEG_INFINITY] {
            assert_eq!(code(0, 3, value), Err("E_NOT_RIGID"));
        }
        assert!(code(0, 3, 1e5).is_ok());
    }

    #[test]
    fn inverse_is_exact() {
        let t = RigidTransform::translation(Vector3::from_mm(0.1, 0.2, 0.3))
            * RigidTransform::rotation(UnitVector3::Y, Angle::from_radians(0.7));
        assert_eq!(t.inverse().inverse(), t);
        assert_eq!(RigidTransform::IDENTITY.inverse(), RigidTransform::IDENTITY);
    }

    #[test]
    fn matrix_form_matches_point_transform() {
        let t = RigidTransform::translation(Vector3::from_mm(1.0, 2.0, 3.0))
            * RigidTransform::rotation(UnitVector3::X, Angle::from_radians(0.3));
        let p = Point3::from_mm(4.0, -5.0, 6.0);
        assert_eq!(
            t.to_mat4().transform_point3(p.to_mm_dvec3()),
            t.transform_point(p).to_mm_dvec3()
        );
    }

    #[test]
    fn frame_is_orthonormal_and_right_handed() -> Result<(), MathError> {
        let z = UnitVector3::new(Vector3::from_mm(0.0, 0.0, 2.0))?;
        let reference = UnitVector3::new(Vector3::from_mm(1.0, 0.0, 1.0))?;
        let frame = Frame::new(Point3::from_mm(1.0, 2.0, 3.0), z, reference)?;
        assert_eq!(frame.x_axis(), UnitVector3::X);
        assert_eq!(frame.y_axis(), UnitVector3::Y);
        assert_eq!(frame.z_axis(), UnitVector3::Z);
        assert_eq!(frame.origin(), Point3::from_mm(1.0, 2.0, 3.0));
        Ok(())
    }

    #[test]
    fn frame_maps_local_coordinates_to_world() -> Result<(), MathError> {
        // A frame at (0, 0, 5) whose x axis is world y and z axis world x.
        let frame = Frame::new(
            Point3::from_mm(0.0, 0.0, 5.0),
            UnitVector3::X,
            UnitVector3::Y,
        )?;
        assert_eq!(frame.y_axis(), UnitVector3::Z);
        let to_world = frame.to_world();
        assert_near(
            to_world.transform_point(Point3::from_mm(1.0, 2.0, 3.0)),
            Point3::from_mm(3.0, 1.0, 7.0),
        );
        assert_near(
            to_world
                .inverse()
                .transform_point(Point3::from_mm(3.0, 1.0, 7.0)),
            Point3::from_mm(1.0, 2.0, 3.0),
        );
        assert_eq!(
            Frame::WORLD.to_world().transform_point(Point3::ORIGIN),
            Point3::ORIGIN
        );
        Ok(())
    }

    #[test]
    fn frame_rejects_a_reference_along_the_axis() -> Result<(), MathError> {
        for reference in [UnitVector3::Z, -UnitVector3::Z] {
            assert_eq!(
                Frame::new(Point3::ORIGIN, UnitVector3::Z, reference),
                Err(MathError::DegenerateFrame { angle: Angle::ZERO })
            );
        }
        // Just inside the minimum spanning angle.
        let tilt = tol::MIN_SPANNING_ANGLE * 0.5;
        let reference = UnitVector3::new(Vector3::from_mm(tilt.sin(), 0.0, tilt.cos()))?;
        assert!(Frame::new(Point3::ORIGIN, UnitVector3::Z, reference).is_err());
        // Just outside it.
        let tilt = tol::MIN_SPANNING_ANGLE * 2.0;
        let reference = UnitVector3::new(Vector3::from_mm(tilt.sin(), 0.0, tilt.cos()))?;
        let frame = Frame::new(Point3::ORIGIN, UnitVector3::Z, reference)?;
        let error = frame.x_axis().angle_to(UnitVector3::X);
        assert!(error <= tol::ANGULAR_RESOLUTION);
        Ok(())
    }

    #[test]
    fn moving_a_frame_moves_its_transform() -> Result<(), MathError> {
        let frame = Frame::new(
            Point3::from_mm(1.0, 0.0, 0.0),
            UnitVector3::Y,
            UnitVector3::Z,
        )?;
        let motion = RigidTransform::rotation(UnitVector3::Z, Angle::from_degrees(30.0))
            * RigidTransform::translation(Vector3::from_mm(0.0, 0.0, 2.0));
        let moved = frame.transformed(motion);
        let local = Point3::from_mm(1.0, 2.0, 3.0);
        assert_near(
            moved.to_world().transform_point(local),
            (motion * frame.to_world()).transform_point(local),
        );
        assert_eq!(moved.origin(), motion.transform_point(frame.origin()));
        Ok(())
    }
}
