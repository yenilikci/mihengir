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
