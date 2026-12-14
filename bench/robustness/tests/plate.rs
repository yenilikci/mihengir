//! The plate with 400 holes gives a correct result; its speed is measured by
//! the `plate` benchmark.

use core::f64::consts::TAU;

use mihengir_bench_robustness::exact_plate::exact_plate;
use mihengir_bench_robustness::plate::{
    HOLE_RADIUS, THICKNESS, holed_plate, plate, tessellated_plate,
};
use mihengir_kernel::boolean::{BooleanOp, boolean, mesh_boolean};
use mihengir_kernel::math::Area;
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol::{self, ChordDeviation};

#[test]
fn plate_with_400_holes_is_exact() {
    let p = plate(20, 20);
    let result = mesh_boolean(&p.plate, &p.holes, BooleanOp::Difference).unwrap();
    let mesh = result.mesh();
    assert_eq!(mesh.check_closed_manifold(), Ok(()));
    let area = Area::from_mm2(p.plate.area().mm2() + p.holes.area().mm2());
    let error = (mesh.signed_volume().mm3() - p.expected_volume).abs();
    assert!(
        error <= tol::volume_resolution(area).mm3(),
        "volume error {error} mm³"
    );
    // Top, bottom and the 400 hole walls bound the result; the outer sides too.
    let mut tags: Vec<u32> = mesh.tags().iter().map(|t| t.get()).collect();
    tags.sort_unstable();
    tags.dedup();
    assert_eq!(tags.len(), 6 + 400 * 36);
}

#[test]
fn tessellated_plate_with_400_holes_is_close() {
    let p = tessellated_plate(20).unwrap();
    assert_eq!(p.plate.check_closed_manifold(), Ok(()));
    assert_eq!(p.holes.check_closed_manifold(), Ok(()));
    let result = mesh_boolean(&p.plate, &p.holes, BooleanOp::Difference).unwrap();
    let mesh = result.mesh();
    assert_eq!(mesh.check_closed_manifold(), Ok(()));
    // The hole walls inside the plate deviate from the cylinders by at most
    // the chord deviation.
    let walls = 400.0 * TAU * HOLE_RADIUS * THICKNESS;
    let bound = ChordDeviation::BOOLEAN_PROXY.length().mm() * walls;
    let error = (mesh.signed_volume().mm3() - p.expected_volume).abs();
    assert!(
        error <= bound,
        "volume error {error} mm³, bound {bound} mm³"
    );
    // The plate's six faces and the 400 hole walls bound the result.
    let mut tags: Vec<u32> = mesh.tags().iter().map(|t| t.get()).collect();
    tags.sort_unstable();
    tags.dedup();
    assert_eq!(tags.len(), 6 + 400);
}

#[test]
fn the_exact_plate_with_400_holes_is_valid() {
    // `holed_plate` builds the body, which runs `Body::check`.
    let body = holed_plate(20).unwrap();
    assert_eq!(body.faces().count(), 6 + 400);
    assert_eq!(body.check(), Ok(()));
}

/// The exact plate with `holes × holes` holes through the full pipeline:
/// a valid body with the exact volume and a face per hole wall.
fn check_exact_plate(holes: u32) -> Result<(), Box<dyn std::error::Error>> {
    let p = exact_plate(holes)?;
    let result = boolean(&p.plate, &p.holes, BooleanOp::Difference)?;
    let body = result.body();
    assert_eq!(body.check(), Ok(()));
    let volume = mass_properties(body)?.volume.value.mm3();
    let area = Area::from_mm2(
        mass_properties(&p.plate)?.area.value.mm2() + mass_properties(&p.holes)?.area.value.mm2(),
    );
    let error = (volume - p.expected_volume).abs();
    assert!(
        error <= tol::volume_resolution(area).mm3(),
        "volume error {error} mm³"
    );
    // Six plate faces and one wall per hole.
    assert_eq!(body.faces().count(), 6 + (holes * holes) as usize);
    Ok(())
}

#[test]
fn exact_plate_with_100_holes_is_exact() -> Result<(), Box<dyn std::error::Error>> {
    check_exact_plate(10)
}

#[test]
#[ignore = "400 holes through the full pipeline, about 2.5 s in release"]
fn exact_plate_with_400_holes_is_exact() -> Result<(), Box<dyn std::error::Error>> {
    check_exact_plate(20)
}
