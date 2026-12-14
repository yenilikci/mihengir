//! Mass properties of the primitives against their closed forms: volume,
//! area, centre of mass and inertia within `tol::MASS_PROPERTIES_ACCURACY`
//! (the M1 exit criterion), at the origin and placed anywhere, with the
//! tessellation as a cross-check.

use core::f64::consts::{PI, TAU};
use std::error::Error;

use glam::{DMat3, DVec3};
use mihengir_kernel::math::{Angle, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::ops;
use mihengir_kernel::props::{Inertia, MassProperties, PropsError, mass_properties};
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, BodyBuilder, FeatureId};
use proptest::prelude::*;

type Fallible<T> = Result<T, Box<dyn Error>>;

const FEATURE: FeatureId = FeatureId::new(5);

const ACCURACY: f64 = tol::MASS_PROPERTIES_ACCURACY;

/// A primitive with its closed-form facts, in its own placement.
#[derive(Clone, Copy, Debug)]
enum Primitive {
    Cuboid(f64, f64, f64),
    Cylinder { radius: f64, height: f64 },
    Cone { bottom: f64, top: f64, height: f64 },
    Sphere(f64),
    Torus { major: f64, minor: f64 },
}

/// The closed-form facts of a solid of unit density.
struct Facts {
    volume: f64,
    area: f64,
    centre: DVec3,
    /// The inertia tensor about the centre of mass.
    inertia: DMat3,
}

impl Facts {
    /// The facts of the solid moved by `motion`.
    fn moved(&self, motion: RigidTransform) -> Self {
        let [x, y, z] = [DVec3::X, DVec3::Y, DVec3::Z].map(|axis| {
            motion
                .transform_vector(Vector3::from_mm_dvec3(axis))
                .to_mm_dvec3()
        });
        let rotation = DMat3::from_cols(x, y, z);
        let centre = motion
            .transform_point(Point3::from_mm_dvec3(self.centre))
            .to_mm_dvec3();
        Self {
            volume: self.volume,
            area: self.area,
            centre,
            inertia: rotation * self.inertia * rotation.transpose(),
        }
    }

    /// The inertia tensor about the world origin.
    fn inertia_at_origin(&self) -> DMat3 {
        let c = self.centre;
        let parallel = DMat3::from_diagonal(DVec3::splat(c.dot(c)))
            - DMat3::from_cols(c * c.x, c * c.y, c * c.z);
        self.inertia + parallel * self.volume
    }
}

/// ∫₀ʰ (r + s z)ⁿ zᵐ dz with h = `height`, r = `radius` and s = `slope`,
/// expanded so that a small slope loses nothing.
fn disc_integral(radius: f64, slope: f64, height: f64, n: u32, m: u32) -> f64 {
    let power = |x: f64, e: u32| (0..e).fold(1.0, |p, _| p * x);
    let mut sum = 0.0;
    let mut binomial = 1.0;
    for k in 0..=n {
        sum += binomial * power(radius, n - k) * power(slope, k) * power(height, k + m + 1)
            / f64::from(k + m + 1);
        binomial = binomial * f64::from(n - k) / f64::from(k + 1);
    }
    sum
}

/// The facts of a solid of revolution about the z axis whose radius runs
/// linearly from `bottom` at z = 0 to `top` at z = `height`, stacked from
/// discs.
fn revolved(bottom: f64, top: f64, height: f64, area: f64) -> Facts {
    let b = (top - bottom) / height;
    let integral = |n, m| disc_integral(bottom, b, height, n, m);
    let volume = PI * integral(2, 0);
    let z = PI * integral(2, 1) / volume;
    let axial = PI / 2.0 * integral(4, 0);
    // About the x axis through the origin, then through the centre.
    let transverse = PI / 4.0 * integral(4, 0) + PI * integral(2, 2) - volume * z * z;
    Facts {
        volume,
        area,
        centre: DVec3::new(0.0, 0.0, z),
        inertia: DMat3::from_diagonal(DVec3::new(transverse, transverse, axial)),
    }
}

impl Primitive {
    fn build(self) -> Fallible<Body> {
        let mm = Length::from_mm;
        Ok(match self {
            Self::Cuboid(x, y, z) => ops::cuboid(FEATURE, mm(x), mm(y), mm(z))?,
            Self::Cylinder { radius, height } => ops::cylinder(FEATURE, mm(radius), mm(height))?,
            Self::Cone {
                bottom,
                top,
                height,
            } => ops::cone(FEATURE, mm(bottom), mm(top), mm(height))?,
            Self::Sphere(radius) => ops::sphere(FEATURE, mm(radius))?,
            Self::Torus { major, minor } => ops::torus(FEATURE, mm(major), mm(minor))?,
        })
    }

    fn facts(self) -> Facts {
        match self {
            Self::Cuboid(x, y, z) => {
                let volume = x * y * z;
                Facts {
                    volume,
                    area: 2.0 * (x * y + y * z + z * x),
                    centre: DVec3::new(x, y, z) / 2.0,
                    inertia: DMat3::from_diagonal(
                        DVec3::new(y * y + z * z, x * x + z * z, x * x + y * y) * (volume / 12.0),
                    ),
                }
            }
            Self::Cylinder { radius, height } => {
                revolved(radius, radius, height, TAU * radius * (radius + height))
            }
            Self::Cone {
                bottom,
                top,
                height,
            } => {
                let slant = libm::hypot(bottom - top, height);
                let area = PI * (bottom + top) * slant + PI * (bottom * bottom + top * top);
                revolved(bottom, top, height, area)
            }
            Self::Sphere(r) => {
                let volume = 4.0 / 3.0 * PI * r * r * r;
                Facts {
                    volume,
                    area: 4.0 * PI * r * r,
                    centre: DVec3::ZERO,
                    inertia: DMat3::from_diagonal(DVec3::splat(0.4 * volume * r * r)),
                }
            }
            Self::Torus { major, minor } => {
                let volume = 2.0 * PI * PI * major * minor * minor;
                let (rr, aa) = (major * major, minor * minor);
                let transverse = volume * (4.0 * rr + 5.0 * aa) / 8.0;
                let axial = volume * (4.0 * rr + 3.0 * aa) / 4.0;
                Facts {
                    volume,
                    area: 4.0 * PI * PI * major * minor,
                    centre: DVec3::ZERO,
                    inertia: DMat3::from_diagonal(DVec3::new(transverse, transverse, axial)),
                }
            }
        }
    }
}

fn samples() -> [Primitive; 8] {
    [
        Primitive::Cuboid(3.0, 4.0, 5.0),
        Primitive::Cylinder {
            radius: 2.0,
            height: 5.0,
        },
        Primitive::Cone {
            bottom: 3.0,
            top: 1.0,
            height: 4.0,
        },
        Primitive::Cone {
            bottom: 1.0,
            top: 3.0,
            height: 4.0,
        },
        Primitive::Cone {
            bottom: 3.0,
            top: 0.0,
            height: 4.0,
        },
        Primitive::Cone {
            bottom: 0.0,
            top: 3.0,
            height: 4.0,
        },
        Primitive::Sphere(2.0),
        Primitive::Torus {
            major: 5.0,
            minor: 1.5,
        },
    ]
}

fn matrix(inertia: Inertia) -> DMat3 {
    DMat3::from_cols_array_2d(&inertia.mm5()).transpose()
}

/// The largest entry of `m` by magnitude.
fn largest(m: DMat3) -> f64 {
    m.to_cols_array()
        .iter()
        .fold(0.0, |max, x| x.abs().max(max))
}

/// Checks `props` against `facts`, each value and each error bound within
/// [`ACCURACY`] of its scale: the volume and the area of themselves, the
/// centre of mass of the radius of gyration √(tr *I* / *V*) or of
/// `tol::CLOSED_FORM_ACCURACY` if that is larger, each inertia tensor of
/// its trace.
fn check(props: &MassProperties, facts: &Facts) -> Result<(), TestCaseError> {
    let volume = props.volume;
    prop_assert!(
        (volume.value.mm3() - facts.volume).abs() <= ACCURACY * facts.volume,
        "volume {} against {}",
        volume.value,
        facts.volume
    );
    prop_assert!(
        volume.error.mm3() <= ACCURACY * facts.volume,
        "volume error {}",
        volume.error
    );

    let area = props.area;
    prop_assert!(
        (area.value.mm2() - facts.area).abs() <= ACCURACY * facts.area,
        "area {} against {}",
        area.value,
        facts.area
    );
    prop_assert!(
        area.error.mm2() <= ACCURACY * facts.area,
        "area error {}",
        area.error
    );

    let trace = facts.inertia.diagonal().element_sum();
    let gyration = libm::sqrt(trace / facts.volume);
    let resolved = (ACCURACY * gyration).max(tol::CLOSED_FORM_ACCURACY.mm());
    let centre = props.centre_of_mass;
    let off = centre.value.to_mm_dvec3().distance(facts.centre);
    prop_assert!(off <= resolved, "centre {:?} off by {}", centre.value, off);
    prop_assert!(
        centre.error.mm() <= resolved,
        "centre error {} against gyration radius {}",
        centre.error,
        gyration
    );

    for (computed, expected) in [
        (props.inertia, facts.inertia),
        (props.inertia_at_origin, facts.inertia_at_origin()),
    ] {
        let scale = expected.diagonal().element_sum();
        let off = largest(matrix(computed.value) - expected);
        prop_assert!(
            off <= ACCURACY * scale,
            "inertia off by {} of {}",
            off,
            scale
        );
        let error = largest(matrix(computed.error));
        prop_assert!(
            error <= ACCURACY * scale,
            "inertia error {} of {}",
            error,
            scale
        );
    }
    Ok(())
}

#[test]
fn primitive_facts_match_closed_forms() {
    for primitive in samples() {
        let body = primitive.build().unwrap();
        let props = mass_properties(&body).unwrap();
        check(&props, &primitive.facts()).unwrap_or_else(|e| panic!("{primitive:?}: {e}"));
    }
}

/// A nearly cylindrical cone, whose apex lies about 4740 mm away, placed
/// far from the origin: its inner integrals once started at the apex and
/// cancelled to below rounding, so the integration ran out of panels.
#[test]
fn a_nearly_cylindrical_cone_far_away_converges() {
    let primitive = Primitive::Cone {
        bottom: 0.992_749_204_336_286,
        top: 1.0,
        height: 34.631_459_067_146_85,
    };
    let motion = RigidTransform::translation(Vector3::from_mm(0.0, 848.150_345_610_224, 0.0));
    let body = primitive.build().unwrap().transformed(motion);
    let props = mass_properties(&body).unwrap();
    check(&props, &primitive.facts().moved(motion)).unwrap();
}

#[test]
fn mass_properties_are_deterministic() {
    for primitive in samples() {
        let body = primitive.build().unwrap();
        assert_eq!(mass_properties(&body), mass_properties(&body));
    }
}

#[test]
fn the_tessellation_agrees_within_its_chord_deviation() {
    // M1.5 measured |ΔV| ≤ d · A and |ΔA| ≤ 4 d / ρ · A for a chord
    // deviation d and a smallest radius of curvature ρ.
    let d = 0.01;
    let settings = TessellationSettings::new(ChordDeviation::new(Length::from_mm(d)).unwrap());
    for primitive in samples() {
        let body = primitive.build().unwrap();
        let props = mass_properties(&body).unwrap();
        let mesh = tessellate(&body, &settings).unwrap().into_mesh();
        let (volume, area) = (props.volume.value.mm3(), props.area.value.mm2());
        let radius = match primitive {
            Primitive::Cuboid(..) => f64::INFINITY,
            Primitive::Cylinder { radius, .. } => radius,
            Primitive::Cone { bottom, top, .. } => bottom.max(top),
            Primitive::Sphere(r) => r,
            Primitive::Torus { major, minor } => minor.min(major - minor),
        };
        assert!(
            (mesh.signed_volume().mm3() - volume).abs() <= d * area,
            "{primitive:?}: mesh volume {}",
            mesh.signed_volume()
        );
        assert!(
            (mesh.area().mm2() - area).abs() <= 4.0 * d / radius * area,
            "{primitive:?}: mesh area {}",
            mesh.area()
        );
    }
}

#[test]
fn a_body_without_solids_has_no_centre_of_mass() {
    let body = BodyBuilder::new().build().unwrap();
    let error = mass_properties(&body).unwrap_err();
    assert!(matches!(error, PropsError::ZeroVolume { .. }), "{error:?}");
    assert_eq!(error.code(), "E_ZERO_VOLUME");
}

#[test]
fn errors_have_stable_codes() {
    let cases = [
        (
            PropsError::BudgetExceeded { budget: 1 },
            "E_INTEGRATION_BUDGET_EXCEEDED",
        ),
        (
            PropsError::ZeroVolume {
                volume: mihengir_kernel::math::Volume::ZERO,
            },
            "E_ZERO_VOLUME",
        ),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), code);
    }
}

fn direction() -> impl Strategy<Value = UnitVector3> {
    (-1.0..=1.0_f64, -1.0..=1.0_f64, -1.0..=1.0_f64)
        .prop_filter_map("too short for a direction", |(x, y, z)| {
            UnitVector3::new(Vector3::from_mm(x, y, z)).ok()
        })
}

fn transform() -> impl Strategy<Value = RigidTransform> {
    let offset = -1000.0..1000.0_f64;
    (
        direction(),
        -TAU..=TAU,
        offset.clone(),
        offset.clone(),
        offset,
    )
        .prop_map(|(axis, angle, x, y, z)| {
            RigidTransform::translation(Vector3::from_mm(x, y, z))
                * RigidTransform::rotation(axis, Angle::from_radians(angle))
        })
}

fn primitive() -> impl Strategy<Value = Primitive> {
    let size = || 1.0..50.0_f64;
    prop_oneof![
        (size(), size(), size()).prop_map(|(x, y, z)| Primitive::Cuboid(x, y, z)),
        (size(), size()).prop_map(|(radius, height)| Primitive::Cylinder { radius, height }),
        (size(), 0.0..1.0_f64, size()).prop_map(|(bottom, ratio, height)| Primitive::Cone {
            bottom,
            top: if ratio < 0.2 { 0.0 } else { bottom * ratio },
            height
        }),
        (size(), 0.0..1.0_f64, size()).prop_map(|(top, ratio, height)| Primitive::Cone {
            bottom: if ratio < 0.2 { 0.0 } else { top * ratio },
            top,
            height
        }),
        size().prop_map(Primitive::Sphere),
        (size(), 0.1..0.9_f64).prop_map(|(major, ratio)| Primitive::Torus {
            major,
            minor: major * ratio
        }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn placed_primitives_match_closed_forms(primitive in primitive(), motion in transform()) {
        // Steep or flat cones the geometry rejects are not interesting here.
        let Ok(body) = primitive.build() else {
            return Ok(());
        };
        let props = mass_properties(&body.transformed(motion)).unwrap();
        check(&props, &primitive.facts().moved(motion))?;
    }
}
