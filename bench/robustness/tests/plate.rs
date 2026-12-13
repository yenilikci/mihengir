//! The plate with 400 holes gives a correct result; its speed is measured by
//! the `plate` benchmark.

use mihengir_bench_robustness::plate::plate;
use mihengir_kernel::boolean::{BooleanOp, mesh_boolean};
use mihengir_kernel::math::Area;
use mihengir_kernel::tol;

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
