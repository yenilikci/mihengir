//! Independent checks of the thread of ADR 0042.
use core::f64::consts::{PI, TAU};
use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::geom::{Curve, ParametricCurve, ParametricSurface};
use mihengir_kernel::math::{Length, Point3};
use mihengir_kernel::mesh::{TessellationSettings, tessellate};
use mihengir_kernel::model::{Graph, Operation};
use mihengir_kernel::ops::thread;
use mihengir_kernel::props::{bounding_box, mass_properties};
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, FeatureId};
use proptest::prelude::*;

const MM: fn(f64) -> Length = Length::from_mm;
const ID: FeatureId = FeatureId::new(1);

#[test]
fn two_turns_have_the_requested_pitch_and_volume() {
    let body = thread(ID, MM(10.), MM(2.), MM(1.), 2).unwrap();
    body.check().unwrap();
    let helix = body
        .edges()
        .find_map(|(_, e)| match e.curve() {
            Curve::Helix(h) => Some(h),
            _ => None,
        })
        .unwrap();
    assert!(
        ((helix.point(TAU) - helix.point(0.)).to_mm_dvec3().z - 2.).abs()
            < tol::CLOSED_FORM_ACCURACY.mm()
    );
    let facts = mass_properties(&body).unwrap();
    let volume = facts.volume.value.mm3();
    let quarter = helix.point(TAU / 4.).to_mm_dvec3();
    assert!(quarter.y > 0.);
    assert!(
        (quarter.z - helix.point(0.).to_mm_dvec3().z - 0.5).abs() < tol::CLOSED_FORM_ACCURACY.mm()
    );
    // One flank integrates sqrt((1 + slope²) r² + rise²) dr dθ.
    let scale = libm::sqrt(1. + 0.25 * 0.25);
    let rise = 2. / TAU;
    let integral = |radius: f64| {
        let x = radius * scale;
        (x * libm::hypot(x, rise) + rise * rise * libm::asinh(x / rise)) / (2. * scale)
    };
    let flanks = 4. * TAU * (integral(5.) - integral(4.));
    let area = flanks + TAU * (16. + 4. * 4. + 5.) + 1.5;
    assert!((facts.area.value.mm2() - area).abs() < tol::MASS_PROPERTIES_ACCURACY * area);
    // The trapezoid has area 3/4 and its centroid is 4/9 from the root.
    let expected = PI * 16. * 6. + 2. * TAU * 0.75 * (4. + 4. / 9.);
    assert!((volume - expected).abs() < tol::MASS_PROPERTIES_ACCURACY * expected);
}

#[test]
fn unresolved_profiles_and_invalid_counts_have_codes() {
    for (d, p, h, n, code) in [
        (10., 2., 5., 1, "E_THREAD_PROFILE"),
        (10., 2., 6., 1, "E_THREAD_PROFILE"),
        (
            10.,
            tol::LINEAR_RESOLUTION.mm() * 8.,
            1.,
            1,
            "E_THREAD_PROFILE",
        ),
        (10., 2., 1., 0, "E_THREAD_TURNS"),
        (10., 2., 1., 257, "E_THREAD_TURNS"),
        (10., f64::NAN, 1., 2, "E_INVALID_DIMENSION"),
        (
            10.,
            tol::MAX_MODEL_EXTENT.mm(),
            1.,
            1,
            "E_INVALID_DIMENSION",
        ),
    ] {
        assert_eq!(thread(ID, MM(d), MM(p), MM(h), n).unwrap_err().code(), code);
    }
}

#[test]
fn the_node_round_trips_with_all_dimensions() {
    let mut graph = Graph::new();
    graph
        .add(Operation::Thread {
            feature: ID,
            diameter: MM(10.),
            pitch: MM(2.),
            depth: MM(1.),
            turns: 2,
        })
        .unwrap();
    let json = serde_json::to_string(&graph).unwrap();
    assert_eq!(graph, Graph::from_json(&json).unwrap());
    assert!(json.contains(r#""op":"thread""#));
}

#[test]
fn names_survive_dimension_changes_and_copies_are_distinct() {
    let names = |b: &Body| b.faces().map(|(_, f)| *f.origin()).collect::<Vec<_>>();
    let a = thread(ID, MM(10.), MM(2.), MM(1.), 3).unwrap();
    let b = thread(ID, MM(14.), MM(1.5), MM(0.75), 3).unwrap();
    assert_eq!(names(&a), names(&b));
    let other = names(&a.numbered(1).unwrap());
    assert!(names(&a).iter().all(|name| !other.contains(name)));
}

#[test]
fn a_boolean_never_replaces_a_thread_by_its_proxy() {
    let shaft = thread(ID, MM(10.), MM(2.), MM(1.), 1).unwrap();
    let ball = mihengir_kernel::ops::sphere(FeatureId::new(2), MM(4.)).unwrap();
    for op in [
        BooleanOp::Union,
        BooleanOp::Intersection,
        BooleanOp::Difference,
    ] {
        for (a, b) in [(&shaft, &ball), (&ball, &shaft)] {
            assert_eq!(
                boolean(a, b, op).unwrap_err().code(),
                "E_BOOLEAN_UNVERIFIED"
            );
        }
    }
    assert_eq!(
        boolean(&shaft, &Body::default(), BooleanOp::Union)
            .unwrap()
            .body(),
        &shaft
    );
}

#[test]
fn six_turns_have_watertight_meshes_and_exact_bounds() {
    let shaft = thread(ID, MM(10.), MM(1.5), MM(0.8), 6).unwrap();
    let bounds = bounding_box(&shaft).unwrap().value;
    assert_eq!(bounds.min.to_mm_dvec3().to_array(), [-5., -5., 0.]);
    assert_eq!(bounds.max.to_mm_dvec3().to_array(), [5., 5., 10.5]);
    for chord in [
        ChordDeviation::PREVIEW,
        ChordDeviation::BOOLEAN_PROXY,
        ChordDeviation::EXPORT,
    ] {
        let result = tessellate(&shaft, &TessellationSettings::new(chord)).unwrap();
        result.mesh().check_closed_manifold().unwrap();
        assert!(result.mesh().signed_volume().mm3() > 0.);
        let mesh = result.mesh();
        let surfaces = shaft
            .faces()
            .map(|(_, f)| shaft.surfaces().get(f.surface()).unwrap())
            .collect::<Vec<_>>();
        for (triangle, tag) in mesh.triangles().iter().zip(mesh.tags()) {
            let [a, b, c] = triangle.map(|i| mesh.positions()[i as usize].to_mm_dvec3());
            let centre = Point3::from_mm_dvec3((a + b + c) / 3.);
            let surface = surfaces[tag.get() as usize];
            assert!(surface.project(centre).unwrap().point.distance(centre) <= chord.length());
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]
    #[test]
    fn volume_follows_the_first_moment_of_the_trapezoid(
        root in 1.0..12.0_f64, depth in 0.2..1.5_f64, pitch in 0.75..4.0_f64, turns in 1..5_u32,
    ) {
        let body = thread(ID, MM(2. * (root + depth)), MM(pitch), MM(depth), turns).unwrap();
        let n = f64::from(turns);
        let volume = PI * root * root * (n + 1.) * pitch
            + TAU * n * (root + 4. * depth / 9.) * 3. * depth * pitch / 8.;
        let facts = mass_properties(&body).unwrap();
        prop_assert!((facts.volume.value.mm3() - volume).abs() <= volume * tol::MASS_PROPERTIES_ACCURACY);
    }
}

#[test]
fn rounding_cannot_merge_the_root_with_the_crest() {
    let depth = MM(0.000_001_000_000_000_001);
    assert!(depth > tol::LINEAR_RESOLUTION);
    let error = thread(ID, MM(2.02), MM(2.), depth, 1).err().unwrap();
    assert_eq!(error.code(), "E_THREAD_PROFILE");
}

#[test]
fn projection_compares_both_minima_near_half_a_turn() {
    use mihengir_kernel::geom::Surface;
    let shaft = thread(ID, MM(4.), MM(TAU), MM(1.), 1).unwrap();
    let flank = shaft
        .surfaces()
        .iter()
        .find_map(|(_, s)| match s {
            Surface::Screw(f) if f.point(0., 1.).to_mm_dvec3().z < PI => Some(f),
            _ => None,
        })
        .unwrap();
    let probe = Point3::from_mm(1.004, 0.0001, 1.5 * PI);
    for (surface, point) in [(*flank, probe), (flank.mirrored(), probe.mirrored())] {
        let foot = surface.project(point).unwrap();
        // At the root the two minima straddle π. A closer point on the
        // other side disproves a projection even without solving for it.
        let witness = flank.point(PI - 0.165_821_186_966_521_43, 1.);
        assert!(point.distance(foot.point) <= probe.distance(witness) + tol::CLOSED_FORM_ACCURACY);
    }
}

#[test]
fn successive_turns_share_their_supports() {
    use mihengir_kernel::geom::{Sense, Surface};
    let shaft = thread(ID, MM(10.), MM(2.), MM(1.), 3).unwrap();
    let flanks = shaft
        .surfaces()
        .iter()
        .filter(|(_, s)| matches!(s, Surface::Screw(_)))
        .count();
    assert_eq!(flanks, 2);
    let rails = shaft
        .edges()
        .map(|(_, e)| e.curve())
        .filter(|c| matches!(c, Curve::Helix(_)))
        .collect::<Vec<_>>();
    assert_eq!(rails.len(), 12);
    for (i, rail) in rails.iter().enumerate() {
        for (j, other) in rails.iter().enumerate() {
            assert_eq!(
                rail.coincidence(other),
                (i % 4 == j % 4).then_some(Sense::Same)
            );
        }
    }
}

#[test]
fn invalid_turn_counts_do_not_reserve_memory_for_impossible_faces() {
    use mihengir_kernel::model::{Clock, EvalOptions, Evaluator};
    struct Still;
    impl Clock for Still {
        fn now(&self) -> std::time::Duration {
            std::time::Duration::ZERO
        }
    }
    for turns in [257, 1_000_000, u32::MAX] {
        let mut graph = Graph::new();
        let node = graph
            .add(Operation::Thread {
                feature: ID,
                diameter: MM(10.),
                pitch: MM(1.),
                depth: MM(1.),
                turns,
            })
            .unwrap();
        let evaluation = Evaluator::default()
            .evaluate(&graph, &[node], &EvalOptions::new(&Still))
            .unwrap();
        assert_eq!(evaluation.failures()[0].error.code(), "E_THREAD_TURNS");
    }
}

#[test]
fn a_quarter_turn_requires_a_quarter_pitch_of_advance() {
    use mihengir_kernel::geom::{Sense, Surface};
    use mihengir_kernel::math::{Angle, RigidTransform, UnitVector3, Vector3};
    let shaft = thread(ID, MM(10.), MM(2.), MM(1.), 1).unwrap();
    let rotate = RigidTransform::rotation(UnitVector3::Z, Angle::from_degrees(90.));
    let motion = RigidTransform::translation(Vector3::from_mm(0., 0., 0.5)) * rotate;
    for (_, s) in shaft
        .surfaces()
        .iter()
        .filter(|(_, s)| matches!(s, Surface::Screw(_)))
    {
        assert_eq!(s.coincidence(&s.transformed(motion)), Some(Sense::Same));
        assert_eq!(s.coincidence(&s.transformed(rotate)), None);
        assert_eq!(s.coincidence(&s.mirrored()), None);
    }
    for c in shaft
        .edges()
        .map(|(_, e)| e.curve())
        .filter(|c| matches!(c, Curve::Helix(_)))
    {
        assert_eq!(c.coincidence(&c.transformed(motion)), Some(Sense::Same));
        assert_eq!(c.coincidence(&c.transformed(rotate)), None);
        assert_eq!(c.coincidence(&c.mirrored()), None);
    }
}

/// These supports are unbounded even though the trimmed tooth is one turn.
/// At 36,000 mm a single step between adjacent angles moves the point
/// farther than the kernel's linear resolution.
#[test]
fn large_angles_round_trip_on_helices_and_flanks() {
    use mihengir_kernel::geom::Surface;
    use mihengir_kernel::math::{Angle, RigidTransform, UnitVector3};
    let shaft = thread(ID, MM(100.), MM(0.001), MM(1.), 1).unwrap();
    let angle = 226_194_671.058_465_1_f64;
    let tilted = shaft.transformed(RigidTransform::rotation(
        UnitVector3::Y,
        Angle::from_degrees(37.),
    ));
    for body in [tilted, shaft.mirrored(), shaft] {
        for t in [
            angle,
            -angle,
            angle.next_down(),
            angle.next_up(),
            angle + 1.,
            -2. * angle,
        ] {
            for (_, edge) in body.edges() {
                if let Curve::Helix(helix) = edge.curve() {
                    let p = helix.point(t);
                    let foot = helix.project(p);
                    assert_eq!(foot.point, helix.point(foot.t));
                    let error = p.distance(foot.point);
                    assert!(error <= tol::CLOSED_FORM_ACCURACY, "helix at {t}: {error}");
                }
            }
            for (_, surface) in body.surfaces().iter() {
                if let Surface::Screw(flank) = surface {
                    for radius in [49., 49.5, 50.] {
                        let p = flank.point(t, radius);
                        let foot = flank.project(p).unwrap();
                        assert_eq!(foot.point, flank.point(foot.u, foot.v));
                        let error = p.distance(foot.point);
                        assert!(
                            error <= tol::CLOSED_FORM_ACCURACY,
                            "flank at ({t}, {radius}): {error}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_radial_probe_projects_back_to_the_root_at_large_angles() {
    use mihengir_kernel::geom::Surface;
    let body = thread(ID, MM(100.), MM(0.001), MM(1.), 1).unwrap();
    let angle = 226_194_671.058_465_1_f64;
    // A point strictly inside the root radius has a unique closest
    // point on each flank at this height and azimuth.
    for (_, surface) in body.surfaces().iter() {
        if let Surface::Screw(flank) = surface {
            let expected = flank.point(angle, 49.);
            let at = expected.to_mm_dvec3();
            let probe = Point3::from_mm(at.x / 2., at.y / 2., at.z);
            let foot = flank.project(probe).unwrap();
            assert!(foot.point.distance(expected) <= tol::CLOSED_FORM_ACCURACY);
        }
    }
}

#[expect(
    clippy::unwrap_used,
    reason = "a missing rail or flank is a test failure"
)]
fn first_root_and_flank(
    shaft: &Body,
) -> (&mihengir_kernel::geom::Helix, &mihengir_kernel::geom::Screw) {
    use mihengir_kernel::geom::Surface;
    let rail = shaft
        .edges()
        .find_map(|(_, e)| match e.curve() {
            Curve::Helix(h) => Some(h),
            _ => None,
        })
        .unwrap();
    let flank = shaft
        .surfaces()
        .iter()
        .find_map(|(_, s)| match s {
            Surface::Screw(f) => Some(f),
            _ => None,
        })
        .unwrap();
    (rail, flank)
}

/// At this height the two enclosing angles on the nearest turn are
/// farther from the probe than a representable angle on another turn.
#[test]
fn a_midpoint_between_large_angles_projects_to_the_nearest_turn() {
    let pitch = 0.000_01;
    let shaft = thread(ID, MM(100.), MM(pitch), MM(1.), 1).unwrap();
    let (rail, flank) = first_root_and_flank(&shaft);
    let t = 90_000. * TAU / pitch;
    let a = rail.point(t).to_mm_dvec3();
    let b = rail.point(t.next_up()).to_mm_dvec3();
    let probe = Point3::from_mm_dvec3((a + b) / 2.);
    let witness = probe.distance(rail.point(t + TAU));
    let helix = rail.project(probe);
    let surface = flank.project(probe).unwrap();
    let helix_distance = probe.distance(helix.point);
    let flank_distance = probe.distance(surface.point);
    assert!(
        helix_distance <= witness && flank_distance <= witness,
        "helix {helix_distance}, flank {flank_distance}, next turn {witness}"
    );
}

/// Construct a root point halfway between two representable angles by
/// rotating the first ray. Its height is linear in the angle. Moving
/// radially inwards gives a probe with a known unique closest point.
#[test]
fn a_fractional_angle_survives_projection_between_turns() {
    let pitch = 0.000_01;
    let shaft = thread(ID, MM(100.), MM(pitch), MM(1.), 1).unwrap();
    let (rail, flank) = first_root_and_flank(&shaft);
    let angle = 90_000. * TAU / pitch;
    for t in [angle, -angle, angle + TAU, -angle - TAU] {
        let start = rail.point(t).to_mm_dvec3();
        let half = (t.next_up() - t) / 2.;
        let (sin, cos) = (libm::sin(half), libm::cos(half));
        let x = start.x * cos - start.y * sin;
        let y = start.x * sin + start.y * cos;
        let height = f64::midpoint(start.z, rail.point(t.next_up()).to_mm_dvec3().z);
        let expected = Point3::from_mm(x, y, height);
        for scale in [1., 0.5] {
            let probe = Point3::from_mm(scale * x, scale * y, height);
            let helix = rail.project(probe);
            let surface = flank.project(probe).unwrap();
            for (parameter, point) in [(helix.t, helix.point), (surface.u, surface.point)] {
                assert!((t..=t.next_up()).contains(&parameter));
                assert!(
                    expected.distance(point) <= tol::CLOSED_FORM_ACCURACY,
                    "at {t}, scale {scale}: {point:?}, expected {expected:?}"
                );
            }
        }
    }
}

/// On the axis the closest root point has exactly the query height.
/// Coordinates computed with high precision from the stored binary rise.
#[test]
fn axial_projection_preserves_the_height_division_remainder() {
    let shaft = thread(ID, MM(100.), MM(1. / 65536.), MM(1.), 1).unwrap();
    let (rail, flank) = first_root_and_flank(&shaft);
    // The root starts a quarter pitch above the origin. Divide
    // (z - pitch / 4) by the stored rise before evaluating the ray.
    for (z, x) in [
        (90_000., -0.000_112_264_940_716_627),
        (-90_000., 0.000_112_264_940_726_144),
    ] {
        let probe = Point3::from_mm(0., 0., z);
        let expected = Point3::from_mm(x, -48.999_999_999_871_39, z);
        let h = rail.project(probe).point.distance(expected);
        let s = flank.project(probe).unwrap().point.distance(expected);
        assert!(
            h <= tol::CLOSED_FORM_ACCURACY && s <= tol::CLOSED_FORM_ACCURACY,
            "at {z}, helix {h}, flank {s}"
        );
    }
}

/// The quarter-pitch translation is smaller than the query height
/// and its low bits do not survive an ordinary subtraction. Reference
/// coordinates use the exact difference of the stored binary values.
#[test]
fn axial_projection_preserves_the_frame_translation_remainder() {
    let shaft = thread(ID, MM(100.), MM(0.000_01), MM(1.), 1).unwrap();
    let (rail, flank) = first_root_and_flank(&shaft);
    for (z, x, angle) in [
        (
            90_000.,
            -0.000_317_119_345_197_312_4,
            56_548_667_763.045_48_f64,
        ),
        (
            -90_000.,
            0.000_317_119_345_202_337_56,
            -56_548_667_766.187_065,
        ),
    ] {
        let probe = Point3::from_mm(0., 0., z);
        let expected = Point3::from_mm(x, -48.999_999_998_973_83, z);
        let helix = rail.project(probe);
        let surface = flank.project(probe).unwrap();
        assert_eq!(helix.t.to_bits(), angle.to_bits());
        assert_eq!(surface.u.to_bits(), angle.to_bits());
        let h = helix.point.distance(expected);
        let s = surface.point.distance(expected);
        assert!(
            h <= tol::CLOSED_FORM_ACCURACY && s <= tol::CLOSED_FORM_ACCURACY,
            "at {z}, helix {h}, flank {s}"
        );
    }
}
