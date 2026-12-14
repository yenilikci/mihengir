//! The 11 cases of the corpus that the engine alone gets wrong (ADR 0004),
//! through the boolean pipeline (plan section 3.2, ADR 0011).
//!
//! Each test checks two things. The pipeline's result meets the reference.
//! And the wrong output the engine gives for the corpus meshes (ADR 0004)
//! is never accepted as it is: verification rejects it, without the
//! reference; or reconstruction drops the zero-volume shell it holds; or,
//! for the one whose error is a step of 4.1e-5 mm, re-anchoring every
//! vertex on its source planes makes it exact.

use mihengir_bench_robustness::corpus::case;
use mihengir_bench_robustness::pipeline::{FIRST, SECOND, body, judge, run_one};
use mihengir_kernel::boolean::{BooleanOp, mesh_boolean, verify_engine_output};

/// The gate seed of the corpus: "mihengir" in ASCII.
const GATE: u64 = 0x6D69_6865_6E67_6972;

/// What verification must do with the engine's own output.
#[derive(Clone, Copy, Debug)]
enum Raw {
    /// Reject it: its volume or membership is wrong.
    Rejected,
    /// Accept it only after dropping a zero-volume shell.
    ShellDropped,
    /// Accept it only as the exact body that re-anchoring makes of it.
    Repaired,
}

/// Checks `op` on case `index` of the corpus with `seed`.
fn regression(seed: u64, index: u64, op: BooleanOp, raw: Raw) -> Result<(), String> {
    let case = case(seed, index);
    let fail = |what: &dyn core::fmt::Display| format!("case {index} {op:?}: {what}");
    let result = run_one(&case, op).map_err(|e| fail(&e))?;
    judge(&case, op, result.body()).map_err(|e| fail(&e))?;

    let a = body(&case.a, FIRST)?;
    let b = body(&case.b, SECOND)?;
    let first_tags = u32::try_from(case.a.faces().len()).map_err(|e| fail(&e))?;
    let engine =
        mesh_boolean(&case.a.mesh(0), &case.b.mesh(first_tags), op).map_err(|e| fail(&e))?;
    let (attempt, accepted) =
        verify_engine_output(&a, &b, op, engine.mesh()).map_err(|e| fail(&e))?;
    if let Some(body) = &accepted {
        judge(&case, op, body).map_err(|e| fail(&format!("accepted a wrong body: {e}")))?;
    }
    let held = match raw {
        Raw::Rejected => attempt.rejection.is_some(),
        Raw::ShellDropped => attempt.rejection.is_some() || attempt.dropped_shells > 0,
        Raw::Repaired => accepted.is_some(),
    };
    if held {
        Ok(())
    } else {
        Err(fail(&format!(
            "the engine's output was not handled as {raw:?}: {attempt:?}"
        )))
    }
}

#[test]
fn gate_794_difference_with_a_zero_volume_shell() {
    regression(GATE, 794, BooleanOp::Difference, Raw::ShellDropped).unwrap();
}

#[test]
fn gate_1642_union_of_a_box_and_a_longer_copy_rotated() {
    regression(GATE, 1642, BooleanOp::Union, Raw::Rejected).unwrap();
}

#[test]
fn gate_6546_union_of_a_box_and_a_longer_copy_rotated() {
    regression(GATE, 6546, BooleanOp::Union, Raw::Rejected).unwrap();
}

#[test]
fn gate_6803_union_of_a_box_and_a_copy_moved_by_4e_5_mm() {
    regression(GATE, 6803, BooleanOp::Union, Raw::Repaired).unwrap();
}

#[test]
fn gate_8254_union_of_a_box_and_a_longer_copy_rotated() {
    regression(GATE, 8254, BooleanOp::Union, Raw::Rejected).unwrap();
}

#[test]
fn gate_8654_union_of_a_box_and_a_longer_copy_rotated() {
    regression(GATE, 8654, BooleanOp::Union, Raw::Rejected).unwrap();
}

#[test]
fn seed_1_734_union_of_boxes_sharing_faces() {
    regression(1, 734, BooleanOp::Union, Raw::Rejected).unwrap();
}

#[test]
fn seed_1_1302_union_of_boxes_sharing_faces() {
    regression(1, 1302, BooleanOp::Union, Raw::Rejected).unwrap();
}

#[test]
fn seed_1_9975_difference_of_a_box_and_a_copy_moved_by_8e_4_mm() {
    regression(1, 9975, BooleanOp::Difference, Raw::Rejected).unwrap();
}

#[test]
fn seed_2_9809_union_of_boxes_sharing_faces() {
    regression(2, 9809, BooleanOp::Union, Raw::Rejected).unwrap();
}

#[test]
fn seed_2_9990_difference_with_a_zero_volume_shell() {
    regression(2, 9990, BooleanOp::Difference, Raw::ShellDropped).unwrap();
}
