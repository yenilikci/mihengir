//! Near-offset cases of the corpus that the planar pipeline of ADR 0011
//! answered with a typed error, one for each change of ADR 0015 that makes
//! it pass. Each must now meet the reference.
//!
//! In each, the second solid is the first turned or moved by 1e-6 to 1e-4
//! mm, so that planes of the two operands nearly coincide without
//! interning: they cross inside the faces, and the exact result holds
//! slivers and slabs about as thin as the linear resolution.

use mihengir_bench_robustness::corpus::case;
use mihengir_bench_robustness::pipeline::{judge, run_one};
use mihengir_kernel::boolean::{BooleanOp, BooleanResult};

/// The gate seed of the corpus: "mihengir" in ASCII.
const GATE: u64 = 0x6D69_6865_6E67_6972;

/// Runs `op` on case `index` of the gate seed and checks the result
/// against the reference.
fn passes(index: u64, op: BooleanOp) -> Result<BooleanResult, String> {
    let case = case(GATE, index);
    let fail = |what: &dyn core::fmt::Display| format!("case {index} {op:?}: {what}");
    let result = run_one(&case, op).map_err(|e| fail(&e))?;
    judge(&case, op, result.body()).map_err(|e| fail(&e))?;
    Ok(result)
}

/// A vertex where two planes 1e-7 rad apart meet a third, 500 mm from the
/// origin: re-anchoring solves from the proxy vertex and refines once.
#[test]
fn reanchoring_keeps_vertices_on_nearly_parallel_planes() -> Result<(), String> {
    passes(351, BooleanOp::Difference).map(drop)
}

/// Corners closer than the resolution merge, and a face pinches at the
/// merged vertex: the loop splits there.
#[test]
fn a_pinched_loop_splits_at_its_vertex() -> Result<(), String> {
    passes(51, BooleanOp::Union).map(drop)
}

/// A thin result is measured to the volume resolution, which is all the
/// contracts need; its mass properties do not converge.
#[test]
fn a_thin_result_is_measured_to_the_volume_resolution() -> Result<(), String> {
    passes(647, BooleanOp::Difference).map(drop)
}

/// Slivers side by side along a crossing of nearly coincident planes check
/// each other's edges.
#[test]
fn narrow_faces_lean_on_each_other() -> Result<(), String> {
    passes(43, BooleanOp::Union).map(drop)
}

/// A flat shell is dropped, and the membership test lets points inside it
/// disagree.
#[test]
fn points_inside_a_dropped_flat_shell_may_disagree() -> Result<(), String> {
    let result = passes(479, BooleanOp::Difference)?;
    let dropped: usize = result
        .report()
        .attempts
        .iter()
        .map(|a| a.dropped_shells)
        .sum();
    if dropped == 0 {
        return Err(format!("no shell was dropped: {:?}", result.report()));
    }
    Ok(())
}

/// Near a dropped flat shell's boundary a point is ambiguous, and the site
/// samples deeper.
#[test]
fn points_near_a_dropped_flat_shell_are_ambiguous() -> Result<(), String> {
    passes(43, BooleanOp::Difference).map(drop)
}

/// Thin wedges of a difference touch along an edge: they become separate
/// shells with their own vertices.
#[test]
fn shells_touching_along_an_edge_separate() -> Result<(), String> {
    let result = passes(331, BooleanOp::Difference)?;
    let accepted = result.report().attempts.last();
    if accepted.is_none_or(|a| a.separated_vertices == 0) {
        return Err(format!("no vertex was separated: {:?}", result.report()));
    }
    Ok(())
}

/// Around such an edge, faces nearly coplanar about it sort by rounding;
/// their order is repaired so that material and empty wedges alternate.
#[test]
fn nearly_coplanar_faces_around_an_edge_are_reordered() -> Result<(), String> {
    passes(119, BooleanOp::Difference).map(drop)
}

/// A sliver half a resolution wide is real geometry, not a loop that
/// should have collapsed.
#[test]
fn a_sliver_thinner_than_the_resolution_is_kept() -> Result<(), String> {
    passes(255, BooleanOp::Union).map(drop)
}
