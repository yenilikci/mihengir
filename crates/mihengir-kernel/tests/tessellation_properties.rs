//! Tessellation of the primitives: closed meshes whose vertices lie on the
//! exact geometry, within the chord deviation, with bounded edges, exact
//! normals, and volume and area converging to the closed forms.

use core::f64::consts::{PI, TAU};
use std::error::Error;

use mihengir_kernel::geom::{ParametricSurface, Sense};
use mihengir_kernel::math::{Angle, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::mesh::{Tessellation, TessellationError, TessellationSettings, tessellate};
use mihengir_kernel::ops;
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, Face, FeatureId};
use proptest::prelude::*;

type Fallible<T> = Result<T, Box<dyn Error>>;

const FEATURE: FeatureId = FeatureId::new(3);

/// A primitive with its closed-form facts.
#[derive(Clone, Copy, Debug)]
enum Primitive {
    Cuboid(f64, f64, f64),
    Cylinder { radius: f64, height: f64 },
    Cone { bottom: f64, top: f64, height: f64 },
    Sphere(f64),
    Torus { major: f64, minor: f64 },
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

    fn volume(self) -> f64 {
        match self {
            Self::Cuboid(x, y, z) => x * y * z,
            Self::Cylinder { radius, height } => PI * radius * radius * height,
            Self::Cone {
                bottom,
                top,
                height,
            } => PI * height * (bottom * bottom + bottom * top + top * top) / 3.0,
            Self::Sphere(r) => 4.0 / 3.0 * PI * r * r * r,
            Self::Torus { major, minor } => 2.0 * PI * PI * major * minor * minor,
        }
    }

    fn area(self) -> f64 {
        match self {
            Self::Cuboid(x, y, z) => 2.0 * (x * y + y * z + z * x),
            Self::Cylinder { radius, height } => TAU * radius * (radius + height),
            Self::Cone {
                bottom,
                top,
                height,
            } => {
                let slant = libm::hypot(bottom - top, height);
                PI * (bottom + top) * slant + PI * (bottom * bottom + top * top)
            }
            Self::Sphere(r) => 4.0 * PI * r * r,
            Self::Torus { major, minor } => 4.0 * PI * PI * major * minor,
        }
    }

    /// The smallest radius of curvature of a curved face, or of an edge.
    fn curvature_radius(self) -> f64 {
        match self {
            Self::Cuboid(..) => f64::INFINITY,
            Self::Cylinder { radius, .. } => radius,
            Self::Cone { bottom, top, .. } => bottom.max(top),
            Self::Sphere(r) => r,
            Self::Torus { major, minor } => minor.min(major - minor),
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

fn chord(mm: f64) -> Fallible<ChordDeviation> {
    Ok(ChordDeviation::new(Length::from_mm(mm))?)
}

fn face(body: &Body, tag: u32) -> Fallible<&Face> {
    body.faces()
        .find(|(id, _)| id.get() == tag)
        .map(|(_, face)| face)
        .ok_or_else(|| format!("no face {tag}").into())
}

fn dvec(p: Point3) -> glam::DVec3 {
    p.to_mm_dvec3()
}

/// The largest distance from points of the triangles to their faces'
/// surfaces, sampled at the centroid, the edge midpoints and three more
/// interior points of each triangle.
fn max_deviation(body: &Body, tessellation: &Tessellation) -> Fallible<f64> {
    let mesh = tessellation.mesh();
    let weights = [
        [1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0],
        [0.5, 0.5, 0.0],
        [0.0, 0.5, 0.5],
        [0.5, 0.0, 0.5],
        [2.0 / 3.0, 1.0 / 6.0, 1.0 / 6.0],
        [1.0 / 6.0, 2.0 / 3.0, 1.0 / 6.0],
        [1.0 / 6.0, 1.0 / 6.0, 2.0 / 3.0],
    ];
    let mut worst: f64 = 0.0;
    for (corners, tag) in mesh.triangles().iter().zip(mesh.tags()) {
        let face = face(body, tag.get())?;
        let surface = body.surfaces().get(face.surface()).ok_or("no surface")?;
        let [a, b, c] = corners.map(|i| dvec(mesh.positions()[i as usize]));
        for [wa, wb, wc] in weights {
            let point = Point3::from_mm_dvec3(a * wa + b * wb + c * wc);
            let distance = surface.project(point)?.point.distance(point).mm();
            worst = worst.max(distance);
        }
    }
    Ok(worst)
}

#[test]
fn every_primitive_tessellates_to_a_closed_manifold() {
    for primitive in samples() {
        let body = primitive.build().unwrap();
        for deviation in [
            ChordDeviation::PREVIEW,
            ChordDeviation::BOOLEAN_PROXY,
            ChordDeviation::EXPORT,
        ] {
            let tessellation = tessellate(&body, &TessellationSettings::new(deviation)).unwrap();
            let mesh = tessellation.mesh();
            mesh.check_closed_manifold()
                .unwrap_or_else(|e| panic!("{primitive:?} at {deviation:?}: {e}"));
            assert!(mesh.signed_volume().mm3() > 0.0, "{primitive:?}");
            // Every face is covered and tags name faces.
            for (id, _) in body.faces() {
                assert!(
                    mesh.tags().iter().any(|t| t.get() == id.get()),
                    "{primitive:?}"
                );
            }
            assert_eq!(tessellation.normals().len(), mesh.triangles().len());
        }
    }
}

#[test]
fn vertices_lie_on_the_exact_surfaces() {
    for primitive in samples() {
        let body = primitive.build().unwrap();
        let tessellation =
            tessellate(&body, &TessellationSettings::new(chord(0.01).unwrap())).unwrap();
        let mesh = tessellation.mesh();
        for (corners, tag) in mesh.triangles().iter().zip(mesh.tags()) {
            let face = face(&body, tag.get()).unwrap();
            let surface = body.surfaces().get(face.surface()).unwrap();
            for &i in corners {
                let p = mesh.positions()[i as usize];
                let distance = surface.project(p).unwrap().point.distance(p);
                assert!(
                    distance <= tol::LINEAR_RESOLUTION,
                    "{primitive:?}: {distance}"
                );
            }
        }
    }
}

#[test]
fn triangles_stay_within_the_chord_deviation() {
    for primitive in samples() {
        let body = primitive.build().unwrap();
        for deviation in [0.05, 0.01, 0.002] {
            let tessellation =
                tessellate(&body, &TessellationSettings::new(chord(deviation).unwrap())).unwrap();
            let worst = max_deviation(&body, &tessellation).unwrap();
            assert!(worst <= deviation, "{primitive:?} at {deviation}: {worst}");
        }
    }
}

#[test]
fn volume_and_area_converge_to_the_closed_forms() {
    for primitive in samples() {
        let body = primitive.build().unwrap();
        let mut previous = [f64::INFINITY; 2];
        for deviation in [0.05, 0.01, 0.002] {
            let tessellation =
                tessellate(&body, &TessellationSettings::new(chord(deviation).unwrap())).unwrap();
            let mesh = tessellation.mesh();
            let volume_error = (mesh.signed_volume().mm3() - primitive.volume()).abs();
            let area_error = (mesh.area().mm2() - primitive.area()).abs();
            // A boundary within the deviation sweeps at most deviation × area.
            assert!(
                volume_error <= deviation * primitive.area(),
                "{primitive:?} at {deviation}: volume off by {volume_error}"
            );
            assert!(
                area_error <= 4.0 * deviation / primitive.curvature_radius() * primitive.area(),
                "{primitive:?} at {deviation}: area off by {area_error}"
            );
            // Curved primitives approach the closed forms; planar ones are
            // exact to rounding throughout.
            let exact = primitive.curvature_radius().is_infinite();
            if !exact {
                assert!(volume_error < previous[0], "{primitive:?} at {deviation}");
                assert!(area_error < previous[1], "{primitive:?} at {deviation}");
            }
            previous = [volume_error, area_error];
        }
    }
}

#[test]
fn edges_respect_the_size_bound() {
    for primitive in samples() {
        let body = primitive.build().unwrap();
        for max_edge in [0.7, 2.0] {
            let settings = TessellationSettings::new(ChordDeviation::PREVIEW)
                .with_max_edge(Length::from_mm(max_edge))
                .unwrap();
            let tessellation = tessellate(&body, &settings).unwrap();
            let mesh = tessellation.mesh();
            mesh.check_closed_manifold().unwrap();
            for &[a, b, c] in mesh.triangles() {
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    let length = mesh.positions()[i as usize]
                        .distance(mesh.positions()[j as usize])
                        .mm();
                    assert!(length <= max_edge, "{primitive:?}: {length} > {max_edge}");
                }
            }
        }
    }
}

#[test]
fn normals_are_the_exact_outward_face_normals() {
    for primitive in samples() {
        let body = primitive.build().unwrap();
        let tessellation =
            tessellate(&body, &TessellationSettings::new(chord(0.01).unwrap())).unwrap();
        let mesh = tessellation.mesh();
        let mut singular = 0;
        for ((corners, tag), normals) in mesh
            .triangles()
            .iter()
            .zip(mesh.tags())
            .zip(tessellation.normals())
        {
            let face = face(&body, tag.get()).unwrap();
            let surface = body.surfaces().get(face.surface()).unwrap();
            let [a, b, c] = corners.map(|i| dvec(mesh.positions()[i as usize]));
            let facet = (b - a).cross(c - a).normalize();
            for (&i, normal) in corners.iter().zip(normals) {
                let p = mesh.positions()[i as usize];
                let at = surface.project(p).unwrap();
                let Some(normal) = normal else {
                    assert!(surface.normal(at.u, at.v).is_err(), "{primitive:?}");
                    singular += 1;
                    continue;
                };
                let exact = surface.normal(at.u, at.v).unwrap().to_dvec3();
                let exact = if face.sense() == Sense::Same {
                    exact
                } else {
                    -exact
                };
                let gap = (normal.to_dvec3() - exact).length();
                assert!(
                    gap <= tol::CLOSED_FORM_ACCURACY.mm(),
                    "{primitive:?}: {gap}"
                );
                assert!(normal.to_dvec3().dot(facet) > 0.0, "{primitive:?}");
            }
        }
        let pointed =
            matches!(primitive, Primitive::Cone { bottom, top, .. } if bottom == 0.0 || top == 0.0);
        assert_eq!(singular > 0, pointed, "{primitive:?}");
    }
}

#[test]
fn tessellation_is_deterministic() {
    for primitive in samples() {
        let body = primitive.build().unwrap();
        let settings = TessellationSettings::boolean_proxy(Length::from_mm(5.0)).unwrap();
        let first = tessellate(&body, &settings).unwrap();
        let second = tessellate(&body, &settings).unwrap();
        assert_eq!(first.mesh(), second.mesh());
        assert_eq!(first.normals(), second.normals());
    }
}

#[test]
fn the_proxy_bounds_edges_by_a_twentieth_of_the_extent() {
    let settings = TessellationSettings::boolean_proxy(Length::from_mm(200.0)).unwrap();
    assert_eq!(settings.chord(), ChordDeviation::BOOLEAN_PROXY);
    assert_eq!(settings.max_edge(), Some(Length::from_mm(10.0)));
}

#[test]
fn settings_are_checked() {
    let base = TessellationSettings::new(ChordDeviation::PREVIEW);
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let error = base.with_max_edge(Length::from_mm(bad)).unwrap_err();
        assert_eq!(error.code(), "E_INVALID_MAX_EDGE");
    }
    let error = TessellationSettings::boolean_proxy(Length::ZERO).unwrap_err();
    assert_eq!(error.code(), "E_INVALID_MAX_EDGE");
}

#[test]
fn the_triangle_budget_is_enforced() {
    let body = ops::sphere(FEATURE, Length::from_mm(10.0)).unwrap();
    let settings = TessellationSettings::new(ChordDeviation::EXPORT).with_triangle_budget(100);
    let error = tessellate(&body, &settings).unwrap_err();
    assert!(matches!(
        error,
        TessellationError::TriangleBudgetExceeded { budget: 100 }
    ));
    assert_eq!(error.code(), "E_TRIANGLE_BUDGET_EXCEEDED");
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

/// Primitives whose sizes come from `sizes`, in millimetres.
fn primitive_in(sizes: core::ops::Range<f64>) -> impl Strategy<Value = Primitive> {
    let size = move || sizes.clone();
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

/// Sizes large enough against the preview deviation that third-order
/// terms stay small.
const SIZES: core::ops::Range<f64> = 1.0..50.0;

/// Sizes comparable to the preview deviation, where the deviation bound is
/// loose but the mesh must still be closed.
const SMALL_SIZES: core::ops::Range<f64> = 0.01..1.0;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn small_primitives_still_tessellate_closed(
        primitive in primitive_in(SMALL_SIZES),
        motion in transform(),
    ) {
        let Ok(body) = primitive.build() else {
            return Ok(());
        };
        let body = body.transformed(motion);
        let settings = TessellationSettings::new(ChordDeviation::PREVIEW);
        let mesh = tessellate(&body, &settings).unwrap().into_mesh();
        prop_assert!(mesh.check_closed_manifold().is_ok());
        prop_assert!(mesh.signed_volume().mm3() > 0.0);
    }

    #[test]
    fn placed_primitives_tessellate_closed_and_close(
        primitive in primitive_in(SIZES),
        motion in transform(),
    ) {
        // Steep or flat cones the geometry rejects are not interesting here.
        let Ok(body) = primitive.build() else {
            return Ok(());
        };
        let body = body.transformed(motion);
        let deviation = ChordDeviation::PREVIEW;
        let tessellation = tessellate(&body, &TessellationSettings::new(deviation)).unwrap();
        let mesh = tessellation.mesh();
        prop_assert!(mesh.check_closed_manifold().is_ok());
        let d = deviation.length().mm();
        let volume_error = (mesh.signed_volume().mm3() - primitive.volume()).abs();
        prop_assert!(volume_error <= d * primitive.area(), "volume off by {}", volume_error);
        let worst = max_deviation(&body, &tessellation).unwrap();
        prop_assert!(worst <= d, "deviation {}", worst);
        // No triangle folds over against the surface.
        for (corners, normals) in mesh.triangles().iter().zip(tessellation.normals()) {
            let [a, b, c] = corners.map(|i| dvec(mesh.positions()[i as usize]));
            let facet = (b - a).cross(c - a);
            for normal in normals.iter().flatten() {
                prop_assert!(normal.to_dvec3().dot(facet) > 0.0, "folded triangle {:?}", corners);
            }
        }
    }
}

/// A solid bounded by planar faces, each given by its corners
/// counter-clockwise seen from outside, the first three on its plane. Each
/// edge is a line between its two corners.
fn planar_solid(points: &[[f64; 3]], faces: &[&[usize]]) -> Fallible<Body> {
    use mihengir_kernel::geom::{Curve, Line, Plane, Surface};
    use mihengir_kernel::math::Frame;
    use mihengir_kernel::topo::{BodyBuilder, FaceOrigin, ParamRange, Role};
    let points: Vec<Point3> = points
        .iter()
        .map(|&[x, y, z]| Point3::from_mm(x, y, z))
        .collect();
    let mut b = BodyBuilder::new();
    let solid = b.add_solid()?;
    let shell = b.add_shell(solid)?;
    let vertices = points
        .iter()
        .map(|&p| b.add_vertex(p))
        .collect::<Result<Vec<_>, _>>()?;
    let mut edges = std::collections::BTreeMap::new();
    for (ordinal, corners) in faces.iter().enumerate() {
        let [a, q, c] = [corners[0], corners[1], corners[2]].map(|k| points[k]);
        let normal = (q - a).to_mm_dvec3().cross((c - q).to_mm_dvec3());
        let frame = Frame::new(
            a,
            UnitVector3::new(Vector3::from_mm_dvec3(normal))?,
            UnitVector3::new(q - a)?,
        )?;
        let origin = FaceOrigin {
            feature: FEATURE,
            role: Role::new("side"),
            ordinal: u32::try_from(ordinal)?,
        };
        let face = b.add_face(
            shell,
            Surface::Plane(Plane::new(frame)),
            Sense::Same,
            origin,
        )?;
        let mut coedges = Vec::new();
        for k in 0..corners.len() {
            let (from, to) = (corners[k], corners[(k + 1) % corners.len()]);
            let key = (from.min(to), from.max(to));
            let edge = if let Some(&edge) = edges.get(&key) {
                edge
            } else {
                let (start, end) = (points[key.0], points[key.1]);
                let edge = b.add_edge(
                    Curve::Line(Line::new(start, UnitVector3::new(end - start)?)),
                    ParamRange {
                        start: 0.0,
                        end: start.distance(end).mm(),
                    },
                    vertices[key.0],
                    vertices[key.1],
                )?;
                edges.insert(key, edge);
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

/// A thin wedge whose two large faces, 5.5e-6 mm apart at one end, share
/// the bent chain of edges where they meet: two vertices of that chain,
/// not joined by an edge, are corners of both faces, and the chord between
/// them is a natural diagonal of each. The end face between them is a
/// sliver 5.5e-6 mm wide and 28 mm long.
#[test]
fn faces_that_share_a_chord_of_their_corners_mesh_it_apart() -> Fallible<()> {
    let h = 5.5e-6;
    let points = [
        [0.0, 0.0, 0.0],
        [2.0026, 0.0, 0.0],
        [2.0026, 29.1114, 0.0],
        [0.0, 28.6186, 0.0],
        [0.0, 28.556, 0.0],
        [0.0, 0.0, h],
        [2.0026, 0.0, h],
    ];
    let faces: [&[usize]; 5] = [
        &[1, 0, 4, 3, 2],
        &[5, 6, 2, 3, 4],
        &[0, 5, 4],
        &[1, 2, 6],
        &[0, 1, 6, 5],
    ];
    let body = planar_solid(&points, &faces)?;
    for deviation in [ChordDeviation::PREVIEW, ChordDeviation::FINEST] {
        let tessellation = tessellate(&body, &TessellationSettings::new(deviation))?;
        tessellation.mesh().check_closed_manifold()?;
    }
    Ok(())
}
