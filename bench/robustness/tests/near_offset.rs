//! Near-offset cases of the corpus that the planar pipeline of ADR 0011
//! answered with a typed error, one for each change of ADR 0015 and ADR
//! 0016 that makes it pass. Each must now meet the reference.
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
    passes_with(GATE, index, op)
}

/// Runs `op` on case `index` of `seed` and checks the result against the
/// reference.
fn passes_with(seed: u64, index: u64, op: BooleanOp) -> Result<BooleanResult, String> {
    let case = case(seed, index);
    let fail = |what: &dyn core::fmt::Display| format!("seed {seed} case {index} {op:?}: {what}");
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

/// Two solids of a union touch at corners on the same three planes: each
/// three planes are solved once, so the corners are one point and exact
/// predicates see the solids only touch.
#[test]
fn corners_on_the_same_planes_are_one_point() -> Result<(), String> {
    passes(1761, BooleanOp::Union).map(drop)
}

/// Two solids of a union touch along a line that edges of both run on:
/// each edge is split at the other solid's vertices on it, so that the
/// solids share its pieces exactly.
#[test]
fn solids_touching_along_a_line_share_its_pieces() -> Result<(), String> {
    passes(1201, BooleanOp::Union).map(drop)
}

/// A loop between two straight edges loses its separated vertices and
/// with them its area: it leaves its face.
#[test]
fn a_loop_left_without_vertices_leaves_its_face() -> Result<(), String> {
    passes(255, BooleanOp::Difference).map(drop)
}

/// The clean-up puts a vertex on a face it was not re-anchored on, 1.3e-6
/// mm off that face's plane: it moves to the least-squares point of all
/// its planes (ADR 0016).
#[test]
fn a_vertex_off_one_of_its_planes_is_refitted() -> Result<(), String> {
    passes(663, BooleanOp::Union).map(drop)
}

/// A collapse leaves a vertex on an edge that formed after the split, and
/// the loop encloses no area: the loops split again (ADR 0016).
#[test]
fn a_loop_left_without_area_splits_again() -> Result<(), String> {
    passes(1247, BooleanOp::Union).map(drop)
}

/// The vertex that closes such a loop lies 1.4e-6 mm from an end of the
/// edge, but projects within the resolution of it (ADR 0016).
#[test]
fn a_vertex_near_an_end_of_an_edge_splits_it() -> Result<(), String> {
    passes_with(2, 3179, BooleanOp::Union).map(drop)
}

/// Two solids nearly touch face to face: an empty wedge opens between
/// their faces at an edge, and the vertices of each side meet at their own
/// point (ADR 0016).
#[test]
fn solids_that_nearly_touch_leave_an_empty_wedge() -> Result<(), String> {
    let result = passes(5775, BooleanOp::Union)?;
    let accepted = result.report().attempts.last();
    if accepted.is_none_or(|a| a.separated_vertices == 0) {
        return Err(format!("no vertex was separated: {:?}", result.report()));
    }
    Ok(())
}
