//! Parameter lines of surfaces, for seams (ADR 0006), and the singular
//! points where a parameter line shrinks to a point.

use core::f64::consts::TAU;

use glam::DVec3;

use super::{
    Circle, Curve, Domain, Line, ParametricCurve, ParametricSurface, Surface, distance_to_line,
};
use crate::math::{Angle, Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use crate::tol;

/// A parameter line of a surface as a curve: the curve's parameter is
/// `scale` times the surface parameter that runs along it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Iso {
    pub curve: Curve,
    pub scale: f64,
}

fn unit(v: DVec3) -> Option<UnitVector3> {
    UnitVector3::new(Vector3::from_mm_dvec3(v)).ok()
}

/// The circle `centre` + `radius` · (cos t · `x` + sin t · (`z` × `x`)).
fn turning_circle(centre: DVec3, z: DVec3, x: DVec3, radius: f64) -> Option<Iso> {
    let frame = Frame::new(Point3::from_mm_dvec3(centre), unit(z)?, unit(x)?).ok()?;
    let circle = Circle::new(frame, Length::from_mm(radius)).ok()?;
    Some(Iso {
        curve: Curve::Circle(circle),
        scale: 1.0,
    })
}

/// The line `origin` + t · `direction` / |`direction`|, with the scale that
/// maps the surface parameter onto t.
fn straight(origin: Point3, direction: DVec3) -> Option<Iso> {
    Some(Iso {
        curve: Curve::Line(Line::new(origin, unit(direction)?)),
        scale: direction.length(),
    })
}

impl Surface {
    /// The parameter line at fixed `u`, along which `v` runs, or `None`
    /// for a plane, which needs no seam.
    pub(crate) fn iso_u(&self, u: f64) -> Option<Iso> {
        let (_, dv) = self.derivatives(u, 0.0);
        match self {
            Self::Plane(_) => None,
            Self::Screw(_) | Self::Cylinder(_) | Self::Cone(_) | Self::Extrusion(_) => {
                straight(self.point(u, 0.0), dv.to_mm_dvec3())
            }
            Self::Sphere(s) => {
                let f = s.frame();
                let e = radial(f, u);
                turning_circle(
                    f.origin().to_mm_dvec3(),
                    e.cross(f.z_axis().to_dvec3()),
                    e,
                    s.radius().mm(),
                )
            }
            Self::Torus(t) => {
                let f = t.frame();
                let e = radial(f, u);
                let centre = f.origin().to_mm_dvec3() + e * t.major_radius().mm();
                turning_circle(
                    centre,
                    e.cross(f.z_axis().to_dvec3()),
                    e,
                    t.minor_radius().mm(),
                )
            }
            Self::Revolution(r) => {
                let axis = r.axis();
                let turn = RigidTransform::translation(Vector3::from_mm_dvec3(
                    axis.origin().to_mm_dvec3(),
                )) * RigidTransform::rotation(axis.direction(), Angle::from_radians(u))
                    * RigidTransform::translation(Vector3::from_mm_dvec3(
                        -axis.origin().to_mm_dvec3(),
                    ));
                Some(Iso {
                    curve: r.generatrix().transformed(turn),
                    scale: 1.0,
                })
            }
        }
    }

    /// The parameter line at fixed `v`, along which `u` runs, or `None`
    /// for a plane, or where the line shrinks to a point.
    pub(crate) fn iso_v(&self, v: f64) -> Option<Iso> {
        match self {
            Self::Plane(_) => None,
            Self::Screw(s) => Some(Iso {
                curve: Curve::Helix(super::Helix {
                    frame: s.frame.transformed(RigidTransform::translation(
                        s.frame.z_axis() * Length::from_mm(s.slope * (v - s.root)),
                    )),
                    radius: v,
                    rise: s.rise,
                }),
                scale: 1.,
            }),
            Self::Extrusion(e) => Some(Iso {
                curve: e.generatrix().transformed(RigidTransform::translation(
                    e.direction() * Length::from_mm(v),
                )),
                scale: 1.0,
            }),
            _ => {
                // A circle about the axis through the point at (0, v).
                let (origin, axis) = self.axis_line()?;
                let p = self.point(0.0, v).to_mm_dvec3();
                let height = (p - origin).dot(axis);
                let centre = origin + axis * height;
                let radius = (p - centre).length();
                if radius <= tol::LINEAR_RESOLUTION.mm() {
                    return None;
                }
                turning_circle(centre, axis, (p - centre) / radius, radius)
            }
        }
    }

    /// The axis a surface of revolution turns `u` about, right-handed.
    fn axis_line(&self) -> Option<(DVec3, DVec3)> {
        let of = |f: Frame| Some((f.origin().to_mm_dvec3(), f.z_axis().to_dvec3()));
        match self {
            Self::Cylinder(s) => of(s.frame()),
            Self::Cone(s) => of(s.frame()),
            Self::Sphere(s) => of(s.frame()),
            Self::Torus(s) => of(s.frame()),
            Self::Revolution(r) => Some((
                r.axis().origin().to_mm_dvec3(),
                r.axis().direction().to_dvec3(),
            )),
            Self::Screw(_) | Self::Plane(_) | Self::Extrusion(_) => None,
        }
    }

    /// The singular points of the parametrization: the values of `v` at
    /// which the whole parameter line of `u` is one point, and that point.
    /// The poles of a sphere, the apex of a cone, and the points where the line
    /// or the [axial circle](super::Revolution::axial_circle) of a revolution
    /// meets its axis, or where its open generatrix ends there.
    ///
    /// `v` is periodic on a circle. Each of its poles is there three times, in
    /// the domain and one period before and after it, so that the next pole
    /// above or below any `v` of the domain is in the list.
    #[expect(
        clippy::many_single_char_names,
        reason = "the names follow the formulas"
    )]
    pub(crate) fn poles(&self) -> Vec<(f64, Point3)> {
        match self {
            Self::Sphere(s) => {
                let f = s.frame();
                let r = f.z_axis() * s.radius();
                vec![
                    (-core::f64::consts::FRAC_PI_2, f.origin() - r),
                    (core::f64::consts::FRAC_PI_2, f.origin() + r),
                ]
            }
            Self::Cone(c) => {
                let v = -c.radius().mm() / libm::tan(c.half_angle().radians());
                vec![(v, self.point(0.0, v))]
            }
            Self::Revolution(r) => {
                let axis = r.axis();
                let on_axis = |p: Point3| {
                    distance_to_line(p, axis.origin(), axis.direction()) <= tol::LINEAR_RESOLUTION
                };
                let domain = r.generatrix().domain();
                let mut poles = Vec::new();
                if let Some((circle, e)) = r.axial_circle() {
                    let frame = circle.frame();
                    let centre = frame.origin().to_mm_dvec3() - axis.origin().to_mm_dvec3();
                    // The signed distance from the axis is
                    // major + radius · cos(v - outermost).
                    let (major, radius) = (centre.dot(e), circle.radius().mm());
                    let outermost = libm::atan2(
                        frame.y_axis().to_dvec3().dot(e),
                        frame.x_axis().to_dvec3().dot(e),
                    );
                    if major.abs() <= radius + tol::LINEAR_RESOLUTION.mm() {
                        let half = libm::acos((-major / radius).clamp(-1.0, 1.0));
                        for v in [outermost - half, outermost + half] {
                            let v = Domain::TURN.wrap(v);
                            let p = self.point(0.0, v);
                            poles.extend([v - TAU, v, v + TAU].map(|v| (v, p)));
                        }
                    }
                }
                for t in [domain.start(), domain.end()] {
                    if t.is_finite() && domain.period().is_none() {
                        let p = r.generatrix().point(t);
                        if on_axis(p) {
                            poles.push((t, p));
                        }
                    }
                }
                if let Curve::Line(line) = r.generatrix() {
                    // Where an unbounded line crosses the axis.
                    let d = line.direction().to_dvec3();
                    let a = axis.direction().to_dvec3();
                    let w = line.origin().to_mm_dvec3() - axis.origin().to_mm_dvec3();
                    let cross = d.cross(a);
                    if cross.length() > tol::MIN_SPANNING_ANGLE.sin() {
                        let t = -w.cross(a).dot(cross) / cross.length_squared();
                        let p = line.point(t);
                        if on_axis(p) {
                            poles.push((t, p));
                        }
                    }
                }
                poles
            }
            _ => Vec::new(),
        }
    }
}

/// cos `u` · x + sin `u` · y of `frame`.
fn radial(frame: Frame, u: f64) -> DVec3 {
    frame.x_axis().to_dvec3() * libm::cos(u) + frame.y_axis().to_dvec3() * libm::sin(u)
}
