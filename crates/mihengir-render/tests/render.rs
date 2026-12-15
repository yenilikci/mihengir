//! Content, golden and error tests of the renderer.

use std::error::Error;

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::math::{Angle, Length, Point3, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::ops::{self, ROLE_BOTTOM, ROLE_SIDE, ROLE_TOP};
use mihengir_kernel::tol::ChordDeviation;
use mihengir_kernel::topo::{Body, FaceId, FeatureId, Role};
use mihengir_render::{Image, RenderSettings, View, render};

type Fallible<T> = Result<T, Box<dyn Error>>;

const FEATURE: FeatureId = FeatureId::new(1);

fn mm(value: f64) -> Length {
    Length::from_mm(value)
}

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::from_mm(x, y, z)
}

fn cuboid(x: f64, y: f64, z: f64) -> Fallible<Body> {
    Ok(ops::cuboid(FEATURE, mm(x), mm(y), mm(z))?)
}

fn face(body: &Body, role: Role) -> Fallible<FaceId> {
    body.faces()
        .find(|(_, face)| face.origin().role == role)
        .map(|(id, _)| id)
        .ok_or_else(|| format!("no face with role {role}").into())
}

fn side(body: &Body, index: u32) -> Fallible<FaceId> {
    face(body, Role::indexed(ROLE_SIDE.name(), index))
}

fn along(direction: UnitVector3, up: UnitVector3) -> View {
    View::Along { direction, up }
}

/// The pixel that contains `point`.
fn pixel(image: &Image, point: Point3) -> (u32, u32) {
    let [x, y] = image.pixel_of(point);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "inside the image"
    )]
    let to_pixel = |v: f64| v.floor() as u32;
    (to_pixel(x), to_pixel(y))
}

/// Whether a pixel within one of the pixel that contains `point` shows an
/// edge.
fn edge_near(image: &Image, point: Point3) -> bool {
    let (x, y) = pixel(image, point);
    (x - 1..=x + 1).any(|x| (y - 1..=y + 1).any(|y| image.edge_coverage(x, y) > 0))
}

fn png_bytes(image: &Image) -> Fallible<Vec<u8>> {
    let mut bytes = Vec::new();
    image.write_png(&mut bytes)?;
    Ok(bytes)
}

/// A writer that always fails.
struct Broken;
impl std::io::Write for Broken {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("broken"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// 64-bit FNV-1a, enough to pin bytes in a test.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[test]
fn cuboid_along_z_covers_the_expected_rectangle() -> Fallible<()> {
    // 48 × 18 mm in a 160 × 120 image with 8 and 6 pixel margins: 3 px/mm,
    // so 144 × 54 pixels centred at (80, 60).
    let body = cuboid(48.0, 18.0, 10.0)?;
    let settings = RenderSettings::new()
        .with_size(160, 120)
        .with_view(along(UnitVector3::Z, UnitVector3::Y));
    let image = render(&body, &settings)?;
    // Looking along +z shows the bottom, mirrored: x = 0 is on the right.
    assert_eq!(image.pixel_of(p(0.0, 0.0, 0.0)), [152.0, 87.0]);
    assert_eq!(image.pixel_of(p(48.0, 18.0, 0.0)), [8.0, 33.0]);
    let bottom = face(&body, ROLE_BOTTOM)?;
    for y in 0..120 {
        for x in 0..160 {
            let inside = (8..152).contains(&x) && (33..87).contains(&y);
            let expected = inside.then_some(bottom);
            assert_eq!(image.face_at(x, y), expected, "pixel ({x}, {y})");
            assert_eq!(image.depth_at(x, y).is_some(), inside);
        }
    }
    assert_eq!(image.face_at(160, 0), None);
    Ok(())
}

#[test]
fn the_nearer_surface_wins_where_a_torus_overlaps_itself() -> Fallible<()> {
    // Seen from −y, the centre of a torus shows both the outside of the
    // near ring (y = −13) and, behind it, the inside of the far ring
    // (y = 7), which faces the camera too.
    let body = ops::torus(FEATURE, mm(10.0), mm(3.0))?;
    let settings = RenderSettings::new()
        .with_size(200, 200)
        .with_view(along(UnitVector3::Y, UnitVector3::Z));
    let image = render(&body, &settings)?;
    let (x, y) = pixel(&image, p(0.0, -13.0, 0.0));
    let depth = image.depth_at(x, y).ok_or("no depth")?.mm();
    let chord = ChordDeviation::PREVIEW.length().mm();
    assert!((-13.0 - chord..=-13.0 + chord).contains(&depth), "{depth}");
    assert_eq!(image.face_at(x, y), body.faces().next().map(|(id, _)| id));
    // Through the hole, the far ring is not seen: the background is.
    let (x, y) = pixel(&image, p(0.0, 0.0, 0.0));
    assert_eq!(image.face_at(x, y), body.faces().next().map(|(id, _)| id));
    Ok(())
}

#[test]
fn axis_views_see_the_facing_side_of_a_cuboid() -> Fallible<()> {
    let body = cuboid(30.0, 20.0, 10.0)?;
    let centre = p(15.0, 10.0, 5.0);
    let (x, y, z) = (UnitVector3::X, UnitVector3::Y, UnitVector3::Z);
    // Sides are numbered counter-clockwise about +z from the y = 0 side.
    let cases = [
        (z, y, face(&body, ROLE_BOTTOM)?),
        (-z, y, face(&body, ROLE_TOP)?),
        (y, z, side(&body, 0)?),
        (-x, z, side(&body, 1)?),
        (-y, z, side(&body, 2)?),
        (x, z, side(&body, 3)?),
    ];
    for (direction, up, expected) in cases {
        let settings = RenderSettings::new()
            .with_size(64, 64)
            .with_view(along(direction, up));
        let image = render(&body, &settings)?;
        let (px, py) = pixel(&image, centre);
        assert_eq!(image.face_at(px, py), Some(expected), "{direction:?}");
    }
    Ok(())
}

#[test]
fn isometric_face_ids_map_back_to_the_visible_faces() -> Fallible<()> {
    let body = cuboid(30.0, 20.0, 10.0)?;
    let image = render(&body, &RenderSettings::new())?;
    let visible = [
        (p(15.0, 10.0, 10.0), face(&body, ROLE_TOP)?),
        (p(15.0, 0.0, 5.0), side(&body, 0)?),
        (p(30.0, 10.0, 5.0), side(&body, 1)?),
    ];
    for (point, expected) in visible {
        let (x, y) = pixel(&image, point);
        assert_eq!(image.face_at(x, y), Some(expected), "{point:?}");
    }
    // The centres of the hidden faces project onto visible ones.
    let hidden = [
        (p(15.0, 10.0, 0.0), face(&body, ROLE_BOTTOM)?),
        (p(15.0, 20.0, 5.0), side(&body, 2)?),
        (p(0.0, 10.0, 5.0), side(&body, 3)?),
    ];
    for (point, hidden_face) in hidden {
        let (x, y) = pixel(&image, point);
        let seen = image.face_at(x, y);
        assert!(seen.is_some() && seen != Some(hidden_face), "{point:?}");
    }
    Ok(())
}

#[test]
fn b_rep_edges_and_silhouettes_are_drawn_but_seams_are_not() -> Fallible<()> {
    let body = cuboid(30.0, 20.0, 10.0)?;
    let image = render(&body, &RenderSettings::new())?;
    // The edge between the top and the front side is drawn; the hidden
    // edge between the bottom and the back side is not.
    assert!(edge_near(&image, p(15.0, 0.0, 10.0)));
    assert!(!edge_near(&image, p(15.0, 20.0, 0.0)));
    // The centre of the top face shows no edge.
    assert!(!edge_near(&image, p(15.0, 10.0, 10.0)));

    let cylinder = ops::cylinder(FEATURE, mm(10.0), mm(20.0))?;
    let image = render(&cylinder, &RenderSettings::new())?;
    // The seam lies at +x, where the side faces the camera.
    assert!(!edge_near(&image, p(10.0, 0.0, 10.0)));
    // Silhouettes of the side, where its normal is perpendicular to the
    // view direction (−1, 1, −1): at 45° and 225° about +z.
    let r = 10.0 * core::f64::consts::FRAC_1_SQRT_2;
    assert!(edge_near(&image, p(r, r, 10.0)));
    assert!(edge_near(&image, p(-r, -r, 10.0)));
    // The rim of the top face is a B-rep edge.
    assert!(edge_near(&image, p(0.0, -10.0, 20.0)));
    Ok(())
}

fn moved(body: &Body, x: f64, y: f64, z: f64) -> Body {
    body.transformed(RigidTransform::translation(Vector3::from_mm(x, y, z)))
}

fn cut(body: &Body, tool: &Body) -> Fallible<Body> {
    Ok(boolean(body, tool, BooleanOp::Difference)?.into_body())
}

/// A block on a plate, flush at the front. The edge between the top of the
/// plate and the left side of the block starts at a corner of the front face
/// and runs behind that face.
#[test]
fn an_edge_behind_the_face_at_its_end_is_hidden() -> Fallible<()> {
    let block = ops::cuboid(FeatureId::new(2), mm(10.0), mm(20.0), mm(20.0))?;
    let block = moved(&block, 10.0, 0.0, 5.0);
    let body = boolean(&cuboid(30.0, 20.0, 10.0)?, &block, BooleanOp::Union)?.into_body();
    let image = render(&body, &RenderSettings::new())?;
    // Seen along (−1, 1, −1), the point (10, d, 10) of the edge lies behind
    // (10 + d, 0, 10 + d).
    for d in [1.0, 2.0, 4.0, 6.0, 8.0] {
        assert!(!edge_near(&image, p(10.0 + d, 0.0, 10.0 + d)), "depth {d}");
    }
    // The edges that meet there and are in view.
    assert!(edge_near(&image, p(10.0, 0.0, 10.0)));
    assert!(edge_near(&image, p(10.0, 0.0, 15.0)));
    assert!(edge_near(&image, p(5.0, 0.0, 10.0)));
    Ok(())
}

/// Along an axis the walls of a pocket are seen edge-on, at its rim.
#[test]
fn the_rim_of_a_pocket_is_drawn_in_an_axis_view() -> Fallible<()> {
    let pocket = ops::cuboid(FeatureId::new(2), mm(10.0), mm(10.0), mm(10.0))?;
    let body = cut(&cuboid(30.0, 20.0, 10.0)?, &moved(&pocket, 10.0, 5.0, 4.0))?;
    let rim = |image: &Image, t: f64| {
        [
            (10.0 + t, 5.0),
            (10.0 + t, 15.0),
            (10.0, 5.0 + t),
            (20.0, 5.0 + t),
        ]
        .map(|(x, y)| edge_near(image, p(x, y, 10.0)))
    };
    let y = UnitVector3::Y;
    let from_top = RenderSettings::new().with_view(along(-UnitVector3::Z, y));
    let from_bottom = RenderSettings::new().with_view(along(UnitVector3::Z, y));
    let (top, bottom) = (render(&body, &from_top)?, render(&body, &from_bottom)?);
    for t in [0.5, 2.5, 5.0, 7.5, 9.5] {
        assert_eq!(rim(&top, t), [true; 4], "at {t}");
        // The pocket does not go through.
        assert_eq!(rim(&bottom, t), [false; 4], "at {t}");
    }
    Ok(())
}

/// The tessellation of this disc has a sliver between the screw hole and the
/// lower rim, so thin that its projection has no area.
#[test]
fn a_sliver_on_the_near_side_is_not_a_silhouette() -> Fallible<()> {
    let disc = ops::cylinder(FEATURE, mm(16.0), mm(11.0))?;
    let slit = ops::cuboid(FeatureId::new(2), mm(32.0), mm(1.5), mm(13.0))?;
    let screw = ops::cylinder(FeatureId::new(3), mm(2.25), mm(34.0))?;
    let turn = RigidTransform::rotation(UnitVector3::X, Angle::from_degrees(90.0));
    let screw = moved(
        &moved(&screw, 0.0, 0.0, -17.0).transformed(turn),
        11.5,
        0.0,
        5.5,
    );
    let body = cut(&cut(&disc, &moved(&slit, 0.0, -0.75, -1.0))?, &screw)?;
    let image = render(&body, &RenderSettings::new())?;
    // The outer side below the hole, on both sides of the sliver.
    for z in [1.0, 2.0, 3.0, 4.0] {
        for step in 0..=10 {
            let x = 13.6 + 0.1 * f64::from(step);
            let y = -(256.0 - x * x).sqrt();
            assert!(!edge_near(&image, p(x, y, z)), "at {x}, {y}, {z}");
        }
    }
    Ok(())
}

#[test]
fn singular_corners_are_counted() -> Fallible<()> {
    let settings = RenderSettings::new().with_size(64, 64);
    let count = |body: Body| render(&body, &settings).map(|image| image.singular_corners());
    assert_eq!(count(cuboid(1.0, 2.0, 3.0)?)?, 0);
    assert_eq!(count(ops::cylinder(FEATURE, mm(1.0), mm(2.0))?)?, 0);
    // The apex of a pointed cone is a singular point of its surface.
    assert!(count(ops::cone(FEATURE, mm(1.0), mm(0.0), mm(2.0))?)? > 0);
    Ok(())
}

#[test]
fn png_round_trips() -> Fallible<()> {
    let image = render(
        &cuboid(30.0, 20.0, 10.0)?,
        &RenderSettings::new().with_size(96, 64),
    )?;
    let bytes = png_bytes(&image)?;
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
    let mut pixels = vec![0; reader.output_buffer_size().ok_or("no buffer size")?];
    let info = reader.next_frame(&mut pixels)?;
    assert_eq!((info.width, info.height), (96, 64));
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    assert_eq!(&pixels[..info.buffer_size()], image.rgba());
    Ok(())
}

/// Golden hashes of the default render (512 × 512, isometric, preview
/// chord) of each primitive. A change here changes the bytes users get:
/// review the new images before updating. Set `MIHENGIR_RENDER_OUT` to a
/// directory to write the PNG files there.
#[test]
fn golden_hashes() -> Fallible<()> {
    let cases: [(&str, Body, u64); 5] = [
        ("cuboid", cuboid(30.0, 20.0, 10.0)?, 0xe184_3966_71b4_8514),
        (
            "cylinder",
            ops::cylinder(FEATURE, mm(10.0), mm(20.0))?,
            0xe695_438a_1776_1231,
        ),
        (
            "cone",
            ops::cone(FEATURE, mm(10.0), mm(0.0), mm(20.0))?,
            0x16be_5141_aede_c4ac,
        ),
        (
            "sphere",
            ops::sphere(FEATURE, mm(10.0))?,
            0x59c5_efad_01e8_cdcd,
        ),
        (
            "torus",
            ops::torus(FEATURE, mm(10.0), mm(3.0))?,
            0xfabe_0ff2_5ecd_be18,
        ),
    ];
    let mut failures = Vec::new();
    for (name, body, expected) in cases {
        let bytes = png_bytes(&render(&body, &RenderSettings::new())?)?;
        if let Some(dir) = std::env::var_os("MIHENGIR_RENDER_OUT") {
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                &bytes,
            )?;
        }
        let actual = fnv1a(&bytes);
        if actual != expected {
            failures.push(format!("{name}: {actual:#018x}"));
        }
    }
    assert!(
        failures.is_empty(),
        "golden hashes changed:\n{}",
        failures.join("\n")
    );
    Ok(())
}

#[test]
fn renders_repeat_exactly() -> Fallible<()> {
    let body = ops::torus(FEATURE, mm(10.0), mm(3.0))?;
    let settings = RenderSettings::new().with_size(128, 96);
    let first = render(&body, &settings)?;
    assert_eq!(first, render(&body, &settings)?);
    assert_eq!(png_bytes(&first)?, png_bytes(&render(&body, &settings)?)?);
    Ok(())
}

#[test]
fn errors_have_stable_codes() -> Fallible<()> {
    let body = cuboid(1.0, 1.0, 1.0)?;
    let code = |settings: RenderSettings| render(&body, &settings).unwrap_err().code();
    let settings = RenderSettings::new();
    assert_eq!(code(settings.with_size(0, 10)), "E_IMAGE_SIZE");
    assert_eq!(code(settings.with_size(10, 1025)), "E_IMAGE_SIZE");
    let parallel = along(UnitVector3::Z, -UnitVector3::Z);
    assert_eq!(code(settings.with_view(parallel)), "E_DEGENERATE_VIEW");
    assert_eq!(
        code(settings.with_triangle_budget(4)),
        "E_TRIANGLE_BUDGET_EXCEEDED"
    );

    let image = render(&body, &settings.with_size(8, 8))?;
    assert_eq!(image.write_png(Broken).unwrap_err().code(), "E_WRITE");
    Ok(())
}
