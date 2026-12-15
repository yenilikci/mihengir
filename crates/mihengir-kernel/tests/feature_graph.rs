//! The feature graph and its evaluator (plan sections 3.7 and 3.11, ADR
//! 0022): content addressing, sharing, budgets, cancellation, independent
//! failures, JSON, and results that do not depend on threads or the cache.

#![expect(
    clippy::unwrap_used,
    reason = "helpers of tests, which may unwrap as tests do"
)]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use mihengir_kernel::boolean::{BooleanOp, boolean};
use mihengir_kernel::math::{Angle, Length, RigidTransform, UnitVector3, Vector3};
use mihengir_kernel::model::{
    Budgets, ByteCount, CancelToken, Clock, EvalError, EvalOptions, Evaluation, Evaluator, Graph,
    GraphError, NodeError, NodeKey, Operation,
};
use mihengir_kernel::ops::{self, PrimitiveError};
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::tol;
use mihengir_kernel::topo::{Body, FaceOrigin, FeatureId};
use proptest::prelude::*;

const fn mm(value: f64) -> Length {
    Length::from_mm(value)
}

const fn feature(id: u64) -> FeatureId {
    FeatureId::new(id)
}

fn cuboid(id: u64, x: f64, y: f64, z: f64) -> Operation {
    Operation::Cuboid {
        feature: feature(id),
        x: mm(x),
        y: mm(y),
        z: mm(z),
    }
}

fn cylinder(id: u64, radius: f64, height: f64) -> Operation {
    Operation::Cylinder {
        feature: feature(id),
        radius: mm(radius),
        height: mm(height),
    }
}

fn sphere(id: u64, radius: f64) -> Operation {
    Operation::Sphere {
        feature: feature(id),
        radius: mm(radius),
    }
}

fn shift(x: f64, y: f64, z: f64) -> RigidTransform {
    RigidTransform::translation(Vector3::from_mm(x, y, z))
}

fn moved(graph: &mut Graph, input: NodeKey, x: f64, y: f64, z: f64) -> NodeKey {
    graph
        .add(Operation::Transform {
            input,
            transform: shift(x, y, z),
        })
        .unwrap()
}

fn combine(graph: &mut Graph, op: BooleanOp, first: NodeKey, second: NodeKey) -> NodeKey {
    graph.add(Operation::Boolean { op, first, second }).unwrap()
}

/// A clock that moves on by a fixed step each time it is read.
struct SteppingClock {
    ticks: AtomicU64,
    step: Duration,
}

impl SteppingClock {
    const fn new(step: Duration) -> Self {
        Self {
            ticks: AtomicU64::new(0),
            step,
        }
    }
}

impl Clock for SteppingClock {
    fn now(&self) -> Duration {
        let ticks = self.ticks.fetch_add(1, Ordering::Relaxed);
        self.step * u32::try_from(ticks).unwrap()
    }
}

/// A clock that stands still, so that only the other budgets can end an
/// evaluation.
static STILL: SteppingClock = SteppingClock::new(Duration::ZERO);

fn evaluate(evaluator: &mut Evaluator, graph: &Graph, outputs: &[NodeKey]) -> Evaluation {
    evaluator
        .evaluate(graph, outputs, &EvalOptions::new(&STILL))
        .unwrap()
}

fn volume(body: &Body) -> f64 {
    mass_properties(body).unwrap().volume.value.mm3()
}

fn assert_volume(body: &Body, expected: f64) {
    let found = volume(body);
    assert!(
        (found - expected).abs() <= 1e-6 * expected,
        "volume {found}, expected {expected}"
    );
}

/// Every bit of a body: `Debug` prints floats so that they read back to the
/// same bits, the sign of zero included.
fn bits(body: &Body) -> String {
    format!("{body:?}")
}

fn origins(body: &Body) -> Vec<FaceOrigin> {
    body.faces().map(|(_, face)| *face.origin()).collect()
}

/// A plate with two slots cut by moved copies of one tool, a block that is
/// welded on, and a second output that shares the plate. All planar, so
/// that many evaluations stay fast in a debug build.
fn sample() -> (Graph, Vec<NodeKey>) {
    let mut graph = Graph::new();
    let plate = graph.add(cuboid(1, 40.0, 20.0, 4.0)).unwrap();
    let hole = graph.add(cuboid(2, 5.0, 4.0, 6.0)).unwrap();
    let left = moved(&mut graph, hole, 8.0, 10.0, -1.0);
    let right = moved(&mut graph, hole, 32.0, 10.0, -1.0);
    let once = combine(&mut graph, BooleanOp::Difference, plate, left);
    let twice = combine(&mut graph, BooleanOp::Difference, once, right);
    let block = graph.add(cuboid(3, 7.0, 7.0, 5.0)).unwrap();
    let block = moved(&mut graph, block, 18.0, 9.0, 2.0);
    let part = combine(&mut graph, BooleanOp::Union, twice, block);
    let post = graph.add(cuboid(4, 3.0, 3.0, 30.0)).unwrap();
    let common = combine(&mut graph, BooleanOp::Intersection, plate, post);
    (graph, vec![part, common])
}

#[test]
fn every_operation_evaluates_to_the_body_the_kernel_builds() {
    let mut graph = Graph::new();
    let block = graph.add(cuboid(1, 10.0, 8.0, 6.0)).unwrap();
    let bar = graph.add(cylinder(2, 2.0, 9.0)).unwrap();
    let cone = graph
        .add(Operation::Cone {
            feature: feature(3),
            bottom_radius: mm(3.0),
            top_radius: mm(0.0),
            height: mm(5.0),
        })
        .unwrap();
    let ball = graph.add(sphere(4, 3.0)).unwrap();
    let ring = graph
        .add(Operation::Torus {
            feature: feature(5),
            major_radius: mm(6.0),
            minor_radius: mm(1.0),
        })
        .unwrap();
    let moved_bar = moved(&mut graph, bar, 5.0, 4.0, -1.0);
    let cut = combine(&mut graph, BooleanOp::Difference, block, moved_bar);

    let box_body = ops::cuboid(feature(1), mm(10.0), mm(8.0), mm(6.0)).unwrap();
    let bar_body = ops::cylinder(feature(2), mm(2.0), mm(9.0)).unwrap();
    let bar_moved = bar_body.transformed(shift(5.0, 4.0, -1.0));
    let expected = [
        (block, box_body.clone()),
        (bar, bar_body),
        (
            cone,
            ops::cone(feature(3), mm(3.0), mm(0.0), mm(5.0)).unwrap(),
        ),
        (ball, ops::sphere(feature(4), mm(3.0)).unwrap()),
        (ring, ops::torus(feature(5), mm(6.0), mm(1.0)).unwrap()),
        (moved_bar, bar_moved.clone()),
        (
            cut,
            boolean(&box_body, &bar_moved, BooleanOp::Difference)
                .unwrap()
                .into_body(),
        ),
    ];
    let outputs: Vec<NodeKey> = expected.iter().map(|(key, _)| *key).collect();
    let evaluation = evaluate(&mut Evaluator::default(), &graph, &outputs);
    for (key, body) in &expected {
        assert_eq!(bits(evaluation.body(*key).unwrap()), bits(body));
    }
    assert_eq!(evaluation.failures(), []);
}

#[test]
fn equal_nodes_share_one_key_and_one_evaluation() {
    let mut graph = Graph::new();
    let a = graph.add(cuboid(1, 10.0, 10.0, 10.0)).unwrap();
    let again = graph.add(cuboid(1, 10.0, 10.0, 10.0)).unwrap();
    assert_eq!(a, again);
    assert_eq!(graph.len(), 1);

    let mut other = Graph::new();
    other.add(sphere(9, 1.0)).unwrap();
    assert_eq!(
        other.add(cuboid(1, 10.0, 10.0, 10.0)).unwrap(),
        a,
        "a key depends on content, not on the graph or the order"
    );

    let mut evaluator = Evaluator::default();
    let first = evaluate(&mut evaluator, &graph, &[a, again]);
    assert_eq!((first.stats().evaluated, first.stats().cached), (1, 0));
    let second = evaluate(&mut evaluator, &other, &[a]);
    assert_eq!((second.stats().evaluated, second.stats().cached), (0, 1));
}

/// Pinned, so that a change of the encoding without a new
/// [`KEY_VERSION`](mihengir_kernel::model::KEY_VERSION) is noticed, and a
/// difference between platforms too.
#[test]
fn keys_are_the_same_everywhere() {
    let (_, outputs) = sample();
    assert_eq!(
        outputs.iter().map(NodeKey::to_string).collect::<Vec<_>>(),
        [
            "805891ffc0068fda7a50dc4e5f36e4af3fe383b7e736052e0fdb0fa882ffe82b",
            "b3b2361cb92a73b1d2289a0bd9cb2b572293fcfce7b5c723c9ef690b9fcf1834"
        ]
    );
}

#[test]
fn every_parameter_and_input_changes_the_key() {
    let mut graph = Graph::new();
    let a = graph.add(cuboid(1, 1.0, 2.0, 3.0)).unwrap();
    let b = graph.add(cylinder(2, 1.0, 2.0)).unwrap();
    let mut keys = vec![a, b];
    for (id, x, y, z) in [
        (11, 1.0, 2.0, 3.0),
        (12, 2.0, 1.0, 3.0),
        (13, 1.0, 3.0, 2.0),
    ] {
        keys.push(graph.add(cuboid(id, x, y, z)).unwrap());
    }
    keys.push(moved(&mut graph, a, 1.0, 0.0, 0.0));
    keys.push(moved(&mut graph, a, 0.0, 1.0, 0.0));
    keys.push(moved(&mut graph, b, 1.0, 0.0, 0.0));
    for op in [
        BooleanOp::Union,
        BooleanOp::Difference,
        BooleanOp::Intersection,
    ] {
        keys.push(combine(&mut graph, op, a, b));
        keys.push(combine(&mut graph, op, b, a));
    }
    let distinct: BTreeSet<NodeKey> = keys.iter().copied().collect();
    assert_eq!(distinct.len(), keys.len());
}

#[test]
fn negative_zero_is_zero_and_non_finite_values_are_refused() {
    let mut graph = Graph::new();
    let cone = |top| Operation::Cone {
        feature: feature(1),
        bottom_radius: mm(3.0),
        top_radius: mm(top),
        height: mm(5.0),
    };
    let plus = graph.add(cone(0.0)).unwrap();
    assert_eq!(graph.add(cone(-0.0)).unwrap(), plus);
    let still = moved(&mut graph, plus, 0.0, 1.0, 0.0);
    assert_eq!(moved(&mut graph, plus, -0.0, 1.0, -0.0), still);
    // What is stored, and so evaluated, has no negative zero either.
    let mut negative = Graph::new();
    negative.add(cone(-0.0)).unwrap();
    assert!(!format!("{negative:?}").contains("-0.0"));

    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = graph.add(cuboid(2, 1.0, value, 1.0)).unwrap_err();
        assert_eq!(error.code(), "E_NON_FINITE_PARAMETER");
        assert!(error.to_string().contains("y = "), "{error}");
        let error = graph
            .add(Operation::Transform {
                input: plus,
                transform: shift(0.0, value, 0.0),
            })
            .unwrap_err();
        assert_eq!(error.code(), "E_NON_FINITE_PARAMETER");
    }
    let turn = RigidTransform::rotation(UnitVector3::Z, Angle::from_radians(f64::NAN));
    let error = graph
        .add(Operation::Transform {
            input: plus,
            transform: turn,
        })
        .unwrap_err();
    assert_eq!(error.code(), "E_NON_FINITE_PARAMETER");
    assert_eq!(graph.len(), 2, "a refused node leaves no trace");
}

#[test]
fn references_to_nodes_of_other_graphs_are_refused() {
    let mut other = Graph::new();
    let foreign = other.add(cuboid(7, 1.0, 1.0, 1.0)).unwrap();
    let mut graph = Graph::new();
    let a = graph.add(cuboid(1, 1.0, 1.0, 1.0)).unwrap();
    for operation in [
        Operation::Transform {
            input: foreign,
            transform: RigidTransform::IDENTITY,
        },
        Operation::Boolean {
            op: BooleanOp::Union,
            first: a,
            second: foreign,
        },
    ] {
        assert_eq!(
            graph.add(operation),
            Err(GraphError::UnknownNode { node: foreign })
        );
    }
    let error = Evaluator::default()
        .evaluate(&graph, &[foreign], &EvalOptions::new(&STILL))
        .unwrap_err();
    assert_eq!(error, EvalError::UnknownNode { node: foreign });
    assert_eq!(error.code(), "E_UNKNOWN_NODE");
}

#[test]
fn one_feature_id_names_one_primitive() {
    let mut graph = Graph::new();
    let first = graph.add(cuboid(1, 1.0, 1.0, 1.0)).unwrap();
    let error = graph.add(cuboid(1, 2.0, 1.0, 1.0)).unwrap_err();
    assert_eq!(
        error,
        GraphError::FeatureReused {
            feature: feature(1),
            node: first
        }
    );
    assert_eq!(error.code(), "E_FEATURE_REUSED");
}

#[test]
fn only_needed_nodes_are_evaluated() {
    let mut graph = Graph::new();
    let a = graph.add(cuboid(1, 10.0, 10.0, 10.0)).unwrap();
    let b = graph.add(cuboid(2, 4.0, 4.0, 20.0)).unwrap();
    // Not needed, and it would fail.
    graph.add(cuboid(3, -1.0, 1.0, 1.0)).unwrap();
    let both = combine(&mut graph, BooleanOp::Union, a, b);
    let mut evaluator = Evaluator::default();

    let only_a = evaluate(&mut evaluator, &graph, &[a]);
    assert_eq!(only_a.stats().evaluated, 1);
    assert!(only_a.body(b).is_none());

    let all = evaluate(&mut evaluator, &graph, &[both]);
    assert_eq!((all.stats().evaluated, all.stats().cached), (2, 1));
    assert_eq!(all.failures(), []);

    let warm = evaluate(&mut evaluator, &graph, &[both]);
    assert_eq!((warm.stats().evaluated, warm.stats().cached), (0, 3));
}

#[test]
fn two_copies_of_one_node_unite_and_stay_traceable() {
    let mut graph = Graph::new();
    let a = graph.add(cuboid(1, 10.0, 10.0, 10.0)).unwrap();
    let apart = moved(&mut graph, a, 20.0, 0.0, 0.0);
    let overlapping = moved(&mut graph, a, 5.0, 4.0, 3.0);
    let disjoint = combine(&mut graph, BooleanOp::Union, a, apart);
    let joined = combine(&mut graph, BooleanOp::Union, a, overlapping);
    let evaluation = evaluate(&mut Evaluator::default(), &graph, &[disjoint, joined]);

    let body = evaluation.body(disjoint).unwrap();
    assert_volume(body, 2000.0);
    assert_eq!(body.faces().count(), 12);
    assert_distinct_origins(body, &[1]);
    let body = evaluation.body(joined).unwrap();
    assert_volume(body, 2000.0 - 5.0 * 6.0 * 7.0);
    assert_distinct_origins(body, &[1]);
}

#[test]
fn two_copies_of_one_hole_cut_and_stay_traceable() {
    let mut graph = Graph::new();
    let plate = graph.add(cuboid(1, 40.0, 20.0, 4.0)).unwrap();
    let hole = graph.add(cylinder(2, 2.75, 6.0)).unwrap();
    let hole = moved(&mut graph, hole, 8.0, 10.0, -1.0);
    let other = moved(&mut graph, hole, 24.0, 0.0, 0.0);
    // One after the other, and as one tool.
    let once = combine(&mut graph, BooleanOp::Difference, plate, hole);
    let chained = combine(&mut graph, BooleanOp::Difference, once, other);
    let tools = combine(&mut graph, BooleanOp::Union, hole, other);
    let at_once = combine(&mut graph, BooleanOp::Difference, plate, tools);
    let evaluation = evaluate(&mut Evaluator::default(), &graph, &[chained, at_once]);
    let expected = 40.0 * 20.0 * 4.0 - 2.0 * core::f64::consts::PI * 2.75 * 2.75 * 4.0;
    for output in [chained, at_once] {
        let body = evaluation.body(output).unwrap();
        assert_volume(body, expected);
        assert_eq!(body.faces().count(), 8);
        assert_distinct_origins(body, &[1, 2]);
        let walls: Vec<FaceOrigin> = origins(body)
            .into_iter()
            .filter(|origin| origin.feature == feature(2))
            .collect();
        assert_eq!(walls.len(), 2);
        assert!(walls.iter().all(|o| o.role == ops::ROLE_SIDE));
    }
}

fn assert_distinct_origins(body: &Body, features: &[u64]) {
    let all = origins(body);
    let distinct: BTreeSet<FaceOrigin> = all.iter().copied().collect();
    assert_eq!(distinct.len(), all.len(), "every face has its own origin");
    let found: BTreeSet<u64> = all.iter().map(|o| o.feature.get()).collect();
    assert_eq!(found, features.iter().copied().collect());
}

#[test]
fn independent_failures_are_all_reported_in_graph_order() {
    let mut graph = Graph::new();
    let good = graph.add(cuboid(1, 10.0, 10.0, 10.0)).unwrap();
    let flat = graph.add(cuboid(2, 10.0, 0.0, 10.0)).unwrap();
    let spindle = graph
        .add(Operation::Torus {
            feature: feature(3),
            major_radius: mm(1.0),
            minor_radius: mm(2.0),
        })
        .unwrap();
    let on_flat = combine(&mut graph, BooleanOp::Union, good, flat);
    let on_both = combine(&mut graph, BooleanOp::Union, spindle, on_flat);
    let fine = moved(&mut graph, good, 1.0, 0.0, 0.0);
    // The order of the outputs does not matter.
    let evaluation = evaluate(&mut Evaluator::default(), &graph, &[on_both, fine, on_flat]);
    let failed: Vec<(NodeKey, &str)> = evaluation
        .failures()
        .iter()
        .map(|failure| (failure.node, failure.error.code()))
        .collect();
    assert_eq!(
        failed,
        [(flat, "E_INVALID_DIMENSION"), (spindle, "E_NOT_RING_TORUS")]
    );
    assert_eq!(
        evaluation.failures()[0].error,
        NodeError::Primitive(PrimitiveError::InvalidDimension {
            name: "y",
            value: Length::ZERO
        })
    );
    assert!(evaluation.body(fine).is_some());
    assert!(evaluation.body(on_both).is_none());
    assert_eq!(evaluation.causes(on_both), [flat, spindle]);
    assert_eq!(evaluation.causes(on_flat), [flat]);
    assert_eq!(evaluation.causes(fine), [] as [NodeKey; 0]);
    let stats = evaluation.stats();
    assert_eq!((stats.evaluated, stats.cached, stats.skipped), (4, 0, 2));
}

/// `work` on a pool of its own with `threads` threads, or on the calling
/// thread where the platform has no threads.
fn on_threads<T: Send>(threads: usize, work: impl FnOnce() -> T + Send) -> T {
    if cfg!(target_family = "wasm") {
        return work();
    }
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap()
        .install(work)
}

/// Everything an evaluation answers, apart from how much the cache helped.
fn answer(evaluation: &Evaluation, outputs: &[NodeKey]) -> String {
    let bodies: Vec<String> = outputs
        .iter()
        .map(|key| evaluation.body(*key).map_or_else(String::new, |b| bits(b)))
        .collect();
    format!(
        "{bodies:?} {:?} {:?} {} {}",
        evaluation.failures(),
        evaluation.boolean_reports(),
        evaluation.stats().triangles,
        evaluation.stats().memory
    )
}

#[test]
fn results_do_not_depend_on_threads_or_the_cache() {
    let (mut graph, mut outputs) = sample();
    outputs.push(graph.add(cuboid(99, 0.0, 1.0, 1.0)).unwrap());
    let run = |threads: usize, evaluator: &mut Evaluator| {
        on_threads(threads, || evaluate(evaluator, &graph, &outputs))
    };
    let mut evaluator = Evaluator::default();
    let cold = run(1, &mut evaluator);
    let expected = answer(&cold, &outputs);
    assert_eq!(cold.stats().cached, 0);
    let warm = run(1, &mut evaluator);
    assert_eq!(warm.stats().evaluated, 1, "only the failing node");
    assert_eq!(answer(&warm, &outputs), expected);

    let mut parallel = Evaluator::default();
    assert_eq!(answer(&run(8, &mut parallel), &outputs), expected);
    assert_eq!(answer(&run(8, &mut parallel), &outputs), expected);
    assert_eq!(parallel.cached_bytes(), evaluator.cached_bytes());

    // Caches too small to hold everything, down to none at all.
    let full = evaluator.cached_bytes().get();
    for capacity in [0, full / 4, full - 1] {
        let mut small = Evaluator::new(ByteCount::new(capacity));
        let mut evaluated = Vec::new();
        for threads in [1, 8] {
            let evaluation = run(threads, &mut small);
            assert_eq!(answer(&evaluation, &outputs), expected);
            assert!(small.cached_bytes().get() <= capacity);
            evaluated.push(evaluation.stats().evaluated);
        }
        let mut again = Evaluator::new(ByteCount::new(capacity));
        for (threads, count) in [8, 1].into_iter().zip(evaluated) {
            let evaluation = run(threads, &mut again);
            assert_eq!(
                evaluation.stats().evaluated,
                count,
                "eviction does not depend on threads"
            );
        }
        assert_eq!(small.cached_bytes(), again.cached_bytes());
    }
}

#[test]
fn curved_results_do_not_depend_on_threads_or_the_cache() {
    let mut graph = Graph::new();
    let plate = graph.add(cuboid(1, 20.0, 10.0, 4.0)).unwrap();
    let hole = graph.add(cylinder(2, 2.0, 6.0)).unwrap();
    let left = moved(&mut graph, hole, 5.0, 5.0, -1.0);
    let right = moved(&mut graph, hole, 15.0, 5.0, -1.0);
    let outputs = [
        combine(&mut graph, BooleanOp::Difference, plate, left),
        combine(&mut graph, BooleanOp::Union, plate, right),
    ];
    let run = |threads: usize, evaluator: &mut Evaluator| {
        on_threads(threads, || evaluate(evaluator, &graph, &outputs))
    };
    let mut evaluator = Evaluator::default();
    let cold = run(1, &mut evaluator);
    assert_eq!(cold.failures(), []);
    let warm = run(1, &mut evaluator);
    let parallel = run(4, &mut Evaluator::default());
    assert_eq!(answer(&warm, &outputs), answer(&cold, &outputs));
    assert_eq!(answer(&parallel, &outputs), answer(&cold, &outputs));
}

#[test]
fn boolean_reports_are_complete_with_a_warm_cache() {
    let (graph, outputs) = sample();
    let mut evaluator = Evaluator::default();
    let cold = evaluate(&mut evaluator, &graph, &outputs);
    let warm = evaluate(&mut evaluator, &graph, &outputs);
    assert_eq!(cold.boolean_reports().len(), 4);
    assert_eq!(cold.boolean_reports(), warm.boolean_reports());
}

#[test]
fn the_node_budget_counts_needed_nodes_whatever_the_cache_holds() {
    let (graph, outputs) = sample();
    let mut evaluator = Evaluator::default();
    let limit = |nodes| {
        EvalOptions::new(&STILL).with_budgets(Budgets {
            nodes,
            ..Budgets::default()
        })
    };
    let needed = graph.len();
    for _ in 0..2 {
        assert_eq!(
            evaluator
                .evaluate(&graph, &outputs, &limit(needed - 1))
                .unwrap_err(),
            EvalError::NodeBudgetExceeded {
                measured: needed,
                limit: needed - 1
            }
        );
        evaluator
            .evaluate(&graph, &outputs, &limit(needed))
            .unwrap();
    }
}

#[test]
fn triangle_and_memory_budgets_do_not_depend_on_the_cache() {
    let (graph, outputs) = sample();
    let mut warm = Evaluator::default();
    let stats = *evaluate(&mut warm, &graph, &outputs).stats();
    assert!(stats.triangles > 0);
    let triangles = |limit| Budgets {
        triangles: limit,
        ..Budgets::default()
    };
    let memory = |limit| Budgets {
        memory: ByteCount::new(limit),
        ..Budgets::default()
    };
    for (budgets, code) in [
        (triangles(stats.triangles - 1), "E_TRIANGLE_BUDGET_EXCEEDED"),
        (triangles(0), "E_TRIANGLE_BUDGET_EXCEEDED"),
        (memory(stats.memory.get() - 1), "E_MEMORY_BUDGET_EXCEEDED"),
        (memory(0), "E_MEMORY_BUDGET_EXCEEDED"),
    ] {
        let options = EvalOptions::new(&STILL).with_budgets(budgets);
        let cold = Evaluator::default()
            .evaluate(&graph, &outputs, &options)
            .unwrap_err();
        assert_eq!(cold.code(), code);
        assert_eq!(warm.evaluate(&graph, &outputs, &options).unwrap_err(), cold);
    }
    for budgets in [triangles(stats.triangles), memory(stats.memory.get())] {
        let options = EvalOptions::new(&STILL).with_budgets(budgets);
        Evaluator::default()
            .evaluate(&graph, &outputs, &options)
            .unwrap();
    }
    let message = EvalError::TriangleBudgetExceeded {
        measured: 12,
        limit: 10,
    }
    .to_string();
    assert!(message.contains("12") && message.contains("10"));
}

#[test]
fn the_time_budget_stops_with_the_time_measured() {
    let (graph, outputs) = sample();
    let clock = SteppingClock::new(Duration::from_secs(1));
    // The start, the level and the four sizes take six readings, so the
    // limit passes while the four primitives are computed.
    let limit = Duration::from_secs(7);
    let options = EvalOptions::new(&clock).with_budgets(Budgets {
        wall_time: limit,
        ..Budgets::default()
    });
    let mut evaluator = Evaluator::default();
    let error = evaluator.evaluate(&graph, &outputs, &options).unwrap_err();
    let EvalError::TimeBudgetExceeded { measured, limit: l } = error else {
        unreachable!("{error}");
    };
    assert_eq!(l, limit);
    assert!(measured > limit);
    assert_eq!(error.code(), "E_TIME_BUDGET_EXCEEDED");
    // What was finished is kept, so a second try gets further.
    let evaluation = evaluate(&mut evaluator, &graph, &outputs);
    assert!(evaluation.stats().cached > 0);
    assert_eq!(
        answer(&evaluation, &outputs),
        answer(
            &evaluate(&mut Evaluator::default(), &graph, &outputs),
            &outputs
        )
    );
}

/// A clock that cancels the evaluation when it has been read `after` times.
struct CancellingClock {
    after: u64,
    reads: AtomicU64,
    token: CancelToken,
}

impl Clock for CancellingClock {
    fn now(&self) -> Duration {
        if self.reads.fetch_add(1, Ordering::Relaxed) == self.after {
            self.token.cancel();
        }
        Duration::ZERO
    }
}

#[test]
fn an_evaluation_can_be_cancelled_before_and_while_it_runs() {
    let (graph, outputs) = sample();
    let mut evaluator = Evaluator::default();
    let token = CancelToken::new();
    token.cancel();
    let options = EvalOptions::new(&STILL).with_cancellation(token);
    let error = evaluator.evaluate(&graph, &outputs, &options).unwrap_err();
    assert_eq!(error, EvalError::Cancelled);
    assert_eq!(error.code(), "E_CANCELLED");
    assert_eq!(evaluator.cached_bytes(), ByteCount::new(0));

    let token = CancelToken::new();
    let clock = CancellingClock {
        after: 2,
        reads: AtomicU64::new(0),
        token: token.clone(),
    };
    let options = EvalOptions::new(&clock).with_cancellation(token);
    assert_eq!(
        evaluator.evaluate(&graph, &outputs, &options).unwrap_err(),
        EvalError::Cancelled
    );
}

#[test]
fn json_round_trips_to_the_same_graph() {
    let (graph, outputs) = sample();
    let json = serde_json::to_string(&graph).unwrap();
    let read = Graph::from_json(&json).unwrap();
    assert_eq!(read, graph);
    assert!(outputs.iter().all(|key| read.get(*key).is_some()));
    // The serde implementations take the same path.
    let value = serde_json::to_value(&graph).unwrap();
    assert_eq!(serde_json::from_value::<Graph>(value).unwrap(), graph);
}

#[test]
fn json_is_readable_and_hand_written_json_works() {
    let json = r#"{
        "version": 1,
        "nodes": [
            {"op": "cuboid", "feature": 1, "x": 40, "y": 20, "z": 4},
            {"op": "cylinder", "feature": 2, "radius": 2.75, "height": 6},
            {"op": "transform", "input": 1,
             "matrix": [[1, 0, 0, 8], [0, 1, 0, 10], [0, 0, 1, -1]]},
            {"op": "difference", "first": 0, "second": 2}
        ]
    }"#;
    let graph = Graph::from_json(json).unwrap();
    let mut same = Graph::new();
    let plate = same.add(cuboid(1, 40.0, 20.0, 4.0)).unwrap();
    let hole = same.add(cylinder(2, 2.75, 6.0)).unwrap();
    let hole = moved(&mut same, hole, 8.0, 10.0, -1.0);
    let cut = combine(&mut same, BooleanOp::Difference, plate, hole);
    assert_eq!(graph, same);
    assert_eq!(graph.nodes().map(|(key, _)| key).next_back(), Some(cut));
}

#[test]
fn json_is_validated() {
    let nodes = |nodes: &str| format!(r#"{{"version": 1, "nodes": [{nodes}]}}"#);
    let block = r#"{"op": "cuboid", "feature": 1, "x": 1, "y": 1, "z": 1}"#;
    let matrix = |rows: &str| {
        nodes(&format!(
            r#"{block}, {{"op": "transform", "input": 0, "matrix": {rows}}}"#
        ))
    };
    let cases = [
        ("{".to_owned(), "E_GRAPH_JSON"),
        (r#"{"nodes": []}"#.to_owned(), "E_GRAPH_JSON"),
        (
            r#"{"version": 2, "nodes": []}"#.to_owned(),
            "E_GRAPH_VERSION",
        ),
        (
            r#"{"nodes": [{"op": "fillet", "r": 1}], "version": 2}"#.to_owned(),
            "E_GRAPH_VERSION",
        ),
        (nodes(r#"{"op": "teapot"}"#), "E_GRAPH_JSON"),
        (
            nodes(r#"{"op": "sphere", "feature": 1, "radius": 1, "colour": 2}"#),
            "E_GRAPH_JSON",
        ),
        (
            nodes(r#"{"op": "sphere", "feature": 1, "radius": null}"#),
            "E_GRAPH_JSON",
        ),
        (
            nodes(r#"{"op": "sphere", "feature": 1, "radius": 1e999}"#),
            "E_GRAPH_JSON",
        ),
        (
            nodes(r#"{"op": "sphere", "feature": 1, "radius": -1e400}"#),
            "E_GRAPH_JSON",
        ),
        (
            nodes(&format!(
                r#"{{"op": "sphere", "feature": 1, "radius": 1{}}}"#,
                "0".repeat(400)
            )),
            "E_GRAPH_JSON",
        ),
        // How `serde_json` passes numbers on in some builds (ADR 0023).
        (
            nodes(
                r#"{"op": "sphere", "feature": 1, "radius": {"$serde_json::private::Number": "40"}}"#,
            ),
            "E_GRAPH_JSON",
        ),
        (
            nodes(r#"{"op": "sphere", "feature": 1, "radius": 1, "radius": 2}"#),
            "E_GRAPH_JSON",
        ),
        (
            nodes(r#"{"op": "sphere", "feature": 1, "radius": 1, "first": {"a": 1}}"#),
            "E_GRAPH_JSON",
        ),
        (
            matrix("[[1,0,0,1e400],[0,1,0,0],[0,0,1,0]]"),
            "E_GRAPH_JSON",
        ),
        (
            nodes(r#"{"op": "sphere", "feature": 1, "radius": "1"}"#),
            "E_GRAPH_JSON",
        ),
        (
            nodes(r#"{"op": "sphere", "feature": 1.5, "radius": 1}"#),
            "E_GRAPH_JSON",
        ),
        // Itself, a later node, and a node that does not exist.
        (
            nodes(r#"{"op": "union", "first": 0, "second": 0}"#),
            "E_GRAPH_REFERENCE",
        ),
        (
            nodes(&format!(
                r#"{{"op": "union", "first": 1, "second": 1}}, {block}"#
            )),
            "E_GRAPH_REFERENCE",
        ),
        (
            nodes(&format!(
                r#"{block}, {{"op": "union", "first": 0, "second": 9}}"#
            )),
            "E_GRAPH_REFERENCE",
        ),
        (nodes(&format!("{block}, {block}")), "E_DUPLICATE_NODE"),
        (
            nodes(&format!(
                r#"{block}, {{"op": "sphere", "feature": 1, "radius": 1}}"#
            )),
            "E_FEATURE_REUSED",
        ),
        // A scale, a mirror and a shear.
        (matrix("[[2,0,0,0],[0,2,0,0],[0,0,2,0]]"), "E_NOT_RIGID"),
        (matrix("[[-1,0,0,0],[0,1,0,0],[0,0,1,0]]"), "E_NOT_RIGID"),
        (matrix("[[1,0.1,0,0],[0,1,0,0],[0,0,1,0]]"), "E_NOT_RIGID"),
    ];
    for (json, code) in cases {
        let error = Graph::from_json(&json).unwrap_err();
        assert_eq!(error.code(), code, "{json}: {error}");
        assert!(serde_json::from_str::<Graph>(&json).is_err());
    }
}

#[test]
fn negative_zero_in_json_is_zero() {
    let read = |zero: &str| {
        Graph::from_json(&format!(
            r#"{{"version": 1, "nodes": [
                {{"op": "cone", "feature": 1, "bottom_radius": 3, "top_radius": {zero}, "height": 5}},
                {{"op": "transform", "input": 0,
                  "matrix": [[1, {zero}, 0, {zero}], [0, 1, 0, 0], [0, 0, 1, 2]]}}
            ]}}"#
        ))
        .unwrap()
    };
    for zero in ["-0", "-0.0", "-0e5", "0.0", "-1e-400"] {
        let graph = read(zero);
        assert_eq!(graph, read("0"), "{zero}");
        // `==` does not tell the two zeros apart.
        assert_eq!(format!("{graph:?}"), format!("{:?}", read("0")), "{zero}");
    }
}

fn transforms() -> impl Strategy<Value = RigidTransform> {
    (
        (-1.0..1.0_f64, -1.0..1.0_f64, 0.1..1.0_f64),
        -7.0..7.0_f64,
        (-1e3..1e3_f64, -1e3..1e3_f64, -1e3..1e3_f64),
    )
        .prop_map(|((x, y, z), angle, (tx, ty, tz))| {
            let axis = UnitVector3::new(Vector3::from_mm(x, y, z)).unwrap();
            shift(tx, ty, tz) * RigidTransform::rotation(axis, Angle::from_radians(angle))
        })
}

proptest! {
    #[test]
    fn any_finite_graph_round_trips_bit_for_bit(
        lengths in prop::array::uniform3(any::<f64>().prop_filter("finite", |v| v.is_finite())),
        motions in prop::collection::vec(transforms(), 1..6),
    ) {
        let mut graph = Graph::new();
        let [x, y, z] = lengths;
        let mut node = graph.add(cuboid(u64::MAX, x, y, z)).unwrap();
        let start = node;
        let mut total = RigidTransform::IDENTITY;
        for motion in motions {
            total = total * motion;
            node = graph.add(Operation::Transform { input: node, transform: total }).unwrap();
            node = combine(&mut graph, BooleanOp::Union, node, start);
        }
        let read = Graph::from_json(&serde_json::to_string(&graph).unwrap()).unwrap();
        prop_assert_eq!(format!("{:?}", &read), format!("{:?}", &graph));
        prop_assert_eq!(read, graph);
    }
}

#[test]
fn evaluation_shares_bodies_with_the_cache() {
    let mut graph = Graph::new();
    let a = graph.add(cuboid(1, 1.0, 1.0, 1.0)).unwrap();
    let mut evaluator = Evaluator::default();
    let first = evaluate(&mut evaluator, &graph, &[a]);
    let second = evaluate(&mut evaluator, &graph, &[a]);
    assert!(Arc::ptr_eq(first.body(a).unwrap(), second.body(a).unwrap()));
    evaluator.clear();
    assert_eq!(evaluator.cached_bytes(), ByteCount::new(0));
    let third = evaluate(&mut evaluator, &graph, &[a]);
    assert_eq!(third.stats().evaluated, 1);
    assert_volume(third.body(a).unwrap(), 1.0);
}

/// A box united with a ball whose proxy alone needs tens of thousands of
/// triangles.
fn large_union(graph: &mut Graph, id: u64) -> NodeKey {
    let block = graph.add(cuboid(id, 10.0, 10.0, 150.0)).unwrap();
    let ball = graph.add(sphere(id + 1, 50.0)).unwrap();
    combine(graph, BooleanOp::Union, block, ball)
}

#[test]
fn proxies_past_the_budget_end_the_evaluation_before_they_are_made() {
    let mut graph = Graph::new();
    let outputs: Vec<NodeKey> = (0..2).map(|i| large_union(&mut graph, 2 * i)).collect();
    let triangles = Budgets {
        triangles: 1000,
        ..Budgets::default()
    };
    let memory = Budgets {
        memory: ByteCount::new(1 << 22),
        ..Budgets::default()
    };
    // Counting gives up at three times the budget.
    for (budgets, expected) in [
        (
            triangles,
            EvalError::TriangleBudgetExceeded {
                measured: 3001,
                limit: 1000,
            },
        ),
        (
            memory,
            EvalError::MemoryBudgetExceeded {
                measured: ByteCount::new(3 * (1 << 22) + 4096),
                limit: ByteCount::new(1 << 22),
            },
        ),
    ] {
        let options = EvalOptions::new(&STILL).with_budgets(budgets);
        let error = Evaluator::default()
            .evaluate(&graph, &outputs, &options)
            .unwrap_err();
        assert_eq!(error, expected);
    }
}

#[test]
fn counting_one_boolean_can_be_stopped() {
    let mut graph = Graph::new();
    let output = [large_union(&mut graph, 1)];
    let inputs: Vec<NodeKey> = graph.nodes().map(|(key, _)| key).take(2).collect();
    // Only the boolean is left, so nearly every reading is made while its
    // proxies are counted.
    let mut evaluator = Evaluator::default();
    evaluate(&mut evaluator, &graph, &inputs);
    let second = Duration::from_secs(1);
    let clock = SteppingClock::new(second);
    let options = EvalOptions::new(&clock).with_budgets(Budgets {
        wall_time: 20 * second,
        ..Budgets::default()
    });
    assert_eq!(
        evaluator.evaluate(&graph, &output, &options).unwrap_err(),
        EvalError::TimeBudgetExceeded {
            measured: 21 * second,
            limit: 20 * second,
        }
    );
    let token = CancelToken::new();
    let clock = CancellingClock {
        after: 20,
        reads: AtomicU64::new(0),
        token: token.clone(),
    };
    let options = EvalOptions::new(&clock).with_cancellation(token);
    assert_eq!(
        evaluator.evaluate(&graph, &output, &options).unwrap_err(),
        EvalError::Cancelled
    );
    assert_eq!(clock.reads.load(Ordering::Relaxed), 21);
}

/// A ball of radius 0.5 mm with a hollow that leaves a wall of 0.03 mm,
/// below the 0.05 mm of the preview tessellation: the facets of its two
/// faces cross there, so the check of the result tessellates it again at
/// 0.0001 mm, with 122,414 triangles.
fn thin_shell(graph: &mut Graph, feature: u64) -> NodeKey {
    let mm = Length::from_mm;
    let mut ball = |feature, radius| {
        graph
            .add(Operation::Sphere {
                feature: FeatureId::new(feature),
                radius: mm(radius),
            })
            .unwrap()
    };
    let (outer, inner) = (ball(feature, 0.5), ball(feature + 1, 0.47));
    combine(graph, BooleanOp::Difference, outer, inner)
}

#[test]
fn the_check_of_a_result_stays_within_the_budgets() {
    let mut graph = Graph::new();
    let output = [thin_shell(&mut graph, 1)];
    let evaluate = |budgets| {
        let options = EvalOptions::new(&STILL).with_budgets(budgets);
        Evaluator::default()
            .evaluate(&graph, &output, &options)
            .map(|evaluation| evaluation.failures().len())
    };
    // The proxies have far fewer triangles than either budget allows.
    let budgets = Budgets {
        triangles: 20_000,
        ..Budgets::default()
    };
    assert_eq!(
        evaluate(budgets),
        Err(EvalError::TriangleBudgetExceeded {
            measured: 60_001,
            limit: 20_000,
        })
    );
    let memory = ByteCount::new(20_000 * 4096);
    let budgets = Budgets {
        memory,
        ..Budgets::default()
    };
    assert_eq!(
        evaluate(budgets),
        Err(EvalError::MemoryBudgetExceeded {
            measured: ByteCount::new(60_001 * 4096),
            limit: memory,
        })
    );
}

#[test]
fn the_check_of_a_result_can_be_stopped() {
    let mut graph = Graph::new();
    let output = [thin_shell(&mut graph, 1)];
    // Counting and making the proxies reads the clock fewer than 200 times.
    let after = 1000;
    let token = CancelToken::new();
    let clock = CancellingClock {
        after,
        reads: AtomicU64::new(0),
        token: token.clone(),
    };
    let options = EvalOptions::new(&clock).with_cancellation(token);
    assert_eq!(
        Evaluator::default()
            .evaluate(&graph, &output, &options)
            .unwrap_err(),
        EvalError::Cancelled
    );
    assert_eq!(clock.reads.load(Ordering::Relaxed), after + 1);
    let second = Duration::from_secs(1);
    let clock = SteppingClock::new(second);
    let options = EvalOptions::new(&clock).with_budgets(Budgets {
        wall_time: 1000 * second,
        ..Budgets::default()
    });
    assert_eq!(
        Evaluator::default()
            .evaluate(&graph, &output, &options)
            .unwrap_err(),
        EvalError::TimeBudgetExceeded {
            measured: 1001 * second,
            limit: 1000 * second,
        }
    );
}

/// Two results that each need more than half of the limit to be checked.
#[test]
fn results_checked_side_by_side_do_not_fail_for_their_share() {
    let mut graph = Graph::new();
    let outputs = [thin_shell(&mut graph, 1), thin_shell(&mut graph, 3)];
    let options = EvalOptions::new(&STILL).with_budgets(Budgets {
        triangles: 60_000,
        ..Budgets::default()
    });
    let evaluation = Evaluator::default()
        .evaluate(&graph, &outputs, &options)
        .unwrap();
    assert_eq!(evaluation.failures(), []);
    assert!(outputs.iter().all(|&o| evaluation.body(o).is_some()));
}

#[test]
fn the_first_result_past_a_budget_ends_the_evaluation() {
    let reads_of = |shells: u64| {
        let mut graph = Graph::new();
        let outputs: Vec<NodeKey> = (0..shells)
            .map(|k| thin_shell(&mut graph, 1 + 2 * k))
            .collect();
        let clock = CancellingClock {
            after: u64::MAX,
            reads: AtomicU64::new(0),
            token: CancelToken::new(),
        };
        let options = EvalOptions::new(&clock).with_budgets(Budgets {
            triangles: 40_000,
            ..Budgets::default()
        });
        assert_eq!(
            Evaluator::default()
                .evaluate(&graph, &outputs, &options)
                .unwrap_err(),
            EvalError::TriangleBudgetExceeded {
                measured: 120_001,
                limit: 40_000,
            }
        );
        clock.reads.load(Ordering::Relaxed)
    };
    // Four shares of the limit and then one shell alone, not four.
    let (one, four) = (reads_of(1), reads_of(4));
    assert!(four < 3 * one, "{four} readings, {one} for one shell");
}

#[test]
fn a_level_is_counted_in_batches() {
    let mut graph = Graph::new();
    let part = graph.add(cuboid(1, 10.0, 10.0, 10.0)).unwrap();
    let tool = graph.add(cuboid(2, 2.0, 2.0, 20.0)).unwrap();
    let cuts: Vec<NodeKey> = (1..=40)
        .map(|i| {
            let tool = moved(&mut graph, tool, 0.1 * f64::from(i), 3.0, -5.0);
            combine(&mut graph, BooleanOp::Difference, part, tool)
        })
        .collect();
    let batch = evaluate(&mut Evaluator::default(), &graph, &cuts[..16])
        .stats()
        .triangles;
    let options = EvalOptions::new(&STILL).with_budgets(Budgets {
        triangles: batch / 2,
        ..Budgets::default()
    });
    assert_eq!(
        Evaluator::default()
            .evaluate(&graph, &cuts, &options)
            .unwrap_err(),
        EvalError::TriangleBudgetExceeded {
            measured: batch,
            limit: batch / 2,
        }
    );
}

#[test]
fn a_count_made_under_a_larger_budget_does_not_hide_a_smaller_one() {
    let mut graph = Graph::new();
    let plate = graph.add(cuboid(1, 40.0, 20.0, 4.0)).unwrap();
    let hole = graph.add(cylinder(2, 2.0, 6.0)).unwrap();
    let hole = moved(&mut graph, hole, 10.0, 10.0, -1.0);
    let output = [combine(&mut graph, BooleanOp::Difference, plate, hole)];
    let needed = evaluate(&mut Evaluator::default(), &graph, &output)
        .stats()
        .triangles;
    for limit in [0, 1, needed / 8, needed / 4, needed / 2, needed - 1, needed] {
        let options = EvalOptions::new(&STILL).with_budgets(Budgets {
            triangles: limit,
            ..Budgets::default()
        });
        let mut warm = Evaluator::default();
        evaluate(&mut warm, &graph, &output);
        let outcome = |evaluator: &mut Evaluator| {
            evaluator
                .evaluate(&graph, &output, &options)
                .map(|evaluation| answer(&evaluation, &output))
        };
        let cold = outcome(&mut Evaluator::default());
        assert_eq!(cold.is_ok(), limit == needed);
        assert_eq!(outcome(&mut warm), cold, "limit {limit}");
    }
}

#[test]
fn copies_past_the_memory_budget_are_not_made() {
    let mut graph = Graph::new();
    let part = graph.add(cuboid(1, 10.0, 10.0, 10.0)).unwrap();
    let mut outputs = Vec::new();
    for i in 1..=200 {
        outputs.push(moved(&mut graph, part, f64::from(i), 0.0, 0.0));
    }
    let mut evaluator = Evaluator::default();
    let one = evaluate(&mut evaluator, &graph, &[part])
        .stats()
        .memory
        .get();
    let kept = evaluator.cached_bytes().get();
    let limit = 10 * one;
    let options = EvalOptions::new(&STILL).with_budgets(Budgets {
        memory: ByteCount::new(limit),
        ..Budgets::default()
    });
    let error = evaluator.evaluate(&graph, &outputs, &options).unwrap_err();
    assert_eq!(error.code(), "E_MEMORY_BUDGET_EXCEEDED");
    assert_eq!(
        evaluator.cached_bytes().get(),
        kept,
        "no copy of the first batch was made"
    );
    // A copy of a body counts, also where a boolean makes it.
    let far = moved(&mut graph, part, 50.0, 0.0, 0.0);
    let nothing = combine(&mut graph, BooleanOp::Intersection, part, far);
    let same = combine(&mut graph, BooleanOp::Difference, part, nothing);
    let cold = evaluate(&mut Evaluator::default(), &graph, &[same]);
    let warm = evaluate(&mut evaluator, &graph, &[same]);
    assert_eq!(warm.stats().memory, cold.stats().memory);
    assert_volume(cold.body(same).unwrap(), 1000.0);
}

#[test]
fn a_motion_out_of_the_model_extent_is_a_failure() {
    let mut graph = Graph::new();
    let block = graph.add(cuboid(1, 10.0, 10.0, 10.0)).unwrap();
    let ball = graph.add(sphere(2, 10.0)).unwrap();
    let ring = graph
        .add(Operation::Torus {
            feature: feature(3),
            major_radius: mm(5.0),
            minor_radius: mm(1.0),
        })
        .unwrap();
    let mut outputs = Vec::new();
    for body in [block, ball, ring] {
        let near = moved(&mut graph, body, 9e4, -9e4, 0.0);
        let far = moved(&mut graph, body, 0.0, -2e5, 0.0);
        let once = moved(&mut graph, body, 1.7e308, 0.0, 0.0);
        let twice = moved(&mut graph, once, 1.7e308, 0.0, 0.0);
        outputs.push((near, far, once, twice));
    }
    for (near, far, once, twice) in outputs {
        let evaluation = evaluate(&mut Evaluator::default(), &graph, &[near, far, once, twice]);
        assert!(evaluation.body(near).is_some());
        let failed: Vec<(NodeKey, &str)> = evaluation
            .failures()
            .iter()
            .map(|failure| (failure.node, failure.error.code()))
            .collect();
        assert_eq!(
            failed,
            [(far, "E_OUT_OF_EXTENT"), (once, "E_OUT_OF_EXTENT")]
        );
        assert_eq!(evaluation.causes(twice), [once]);
    }
}

#[test]
fn whole_spheres_and_tori_must_fit_the_model_extent() {
    let code = |json: &str| {
        let graph = Graph::from_json(json).unwrap();
        let output = graph.nodes().map(|(key, _)| key).next_back().unwrap();
        let evaluation = evaluate(&mut Evaluator::default(), &graph, &[output]);
        evaluation.failures().first().map(|f| f.error.code())
    };
    let torus = |major: &str| {
        code(&format!(
            r#"{{"version": 1, "nodes": [{{"op": "torus", "feature": 1,
                "major_radius": {major}, "minor_radius": 1}}]}}"#
        ))
    };
    assert_eq!(torus("99999"), None);
    assert!(torus("100000").is_some());
    let ball = |x: &str| {
        code(&format!(
            r#"{{"version": 1, "nodes": [{{"op": "sphere", "feature": 1, "radius": 10}},
                {{"op": "transform", "input": 0,
                  "matrix": [[1, 0, 0, {x}], [0, 1, 0, 0], [0, 0, 1, 0]]}}]}}"#
        ))
    };
    assert_eq!(ball("99990"), None);
    assert_eq!(ball("99990.1"), Some("E_OUT_OF_EXTENT"));
}

/// None of these has a vertex where it leaves the extent.
#[test]
fn round_edges_must_stay_within_the_model_extent() {
    let pipe = |graph: &mut Graph, id, radius, height| {
        let operation = Operation::Cylinder {
            feature: feature(id),
            radius: mm(radius),
            height: mm(height),
        };
        graph.add(operation).unwrap()
    };
    let turned = |graph: &mut Graph, input, axis, angle| {
        let axis = UnitVector3::new(axis).unwrap();
        let transform = RigidTransform::rotation(axis, Angle::from_radians(angle));
        graph
            .add(Operation::Transform { input, transform })
            .unwrap()
    };
    let y = Vector3::from_mm(0.0, 1.0, 0.0);
    let mut graph = Graph::new();
    let flat = pipe(&mut graph, 1, 10_000.0, 10.0);
    let cone = graph
        .add(Operation::Cone {
            feature: feature(2),
            bottom_radius: mm(10_000.0),
            top_radius: Length::ZERO,
            height: mm(10.0),
        })
        .unwrap();
    // The tool is turned by 0.5 about y, so that it cuts an ellipse.
    let rod = pipe(&mut graph, 3, 10.0, 40.0);
    let block = graph.add(cuboid(4, 100.0, 100.0, 100.0)).unwrap();
    let block = moved(&mut graph, block, -50.0, -50.0, 0.0);
    let block = turned(&mut graph, block, y, 0.5);
    let block = moved(&mut graph, block, 0.0, 0.0, 20.0);
    let cut = combine(&mut graph, BooleanOp::Difference, rod, block);
    // Two rods that cross at a right angle, bounded by intersection curves.
    let across = pipe(&mut graph, 5, 8.0, 60.0);
    let across = turned(&mut graph, across, y, core::f64::consts::FRAC_PI_2);
    let across = moved(&mut graph, across, -30.0, 0.0, 20.0);
    let cross = combine(&mut graph, BooleanOp::Intersection, rod, across);

    let mut evaluator = Evaluator::default();
    for (input, reach, x, y) in [
        (flat, 1e4, -1.0, 0.0),
        (cone, 1e4, -1.0, 0.0),
        (cut, 10.0, -1.0, 0.0),
        (cross, 8.0, 0.0, 1.0),
    ] {
        let edge = tol::MAX_MODEL_EXTENT.mm() - reach;
        let mut at = |by: f64| moved(&mut graph, input, x * by, y * by, 0.0);
        let (inside, outside) = (at(edge - 0.01), at(edge + 0.01));
        let evaluation = evaluate(&mut evaluator, &graph, &[input, inside, outside]);
        let failures: Vec<_> = evaluation
            .failures()
            .iter()
            .map(|f| (f.node, f.error.code()))
            .collect();
        assert_eq!(failures, [(outside, "E_OUT_OF_EXTENT")]);
        evaluation.body(inside).unwrap().check().unwrap();
    }
}

/// The largest whole spheres and tori: checking them by tessellation took
/// 28 s and 600 MB for a sphere of radius 4 m, outside every budget.
#[test]
fn the_largest_closed_primitives_are_built_at_once() {
    let mut graph = Graph::new();
    let outputs: Vec<NodeKey> = (0..16)
        .map(|id| {
            let operation = if id % 2 == 0 {
                sphere(id, 9e4)
            } else {
                Operation::Torus {
                    feature: feature(id),
                    major_radius: mm(6e4),
                    minor_radius: mm(3e4),
                }
            };
            graph.add(operation).unwrap()
        })
        .collect();
    let evaluation = evaluate(&mut Evaluator::default(), &graph, &outputs);
    for output in outputs {
        assert_eq!(evaluation.body(output).unwrap().check(), Ok(()));
    }
}

#[test]
fn a_long_chain_of_motions_keeps_a_body_valid() {
    let mut graph = Graph::new();
    let mut node = graph.add(cylinder(1, 1e4, 1e4)).unwrap();
    // As far from rigid as a matrix may be, about a third of 1e-11 off in
    // each of the three directions.
    let d = 1.0 + 3.3e-12;
    let transform =
        RigidTransform::from_rows([[d, 0.0, 0.0, 0.0], [0.0, d, 0.0, 0.0], [0.0, 0.0, d, 0.0]])
            .unwrap();
    for _ in 0..100 {
        node = graph
            .add(Operation::Transform {
                input: node,
                transform,
            })
            .unwrap();
    }
    let evaluation = evaluate(&mut Evaluator::default(), &graph, &[node]);
    assert_eq!(evaluation.body(node).unwrap().check(), Ok(()));
}

#[test]
fn many_failures_with_many_outputs_stay_cheap() {
    let mut graph = Graph::new();
    let mut chain = graph.add(sphere(0, -1.0)).unwrap();
    for id in 1..8192 {
        let ball = graph.add(sphere(id, -1.0)).unwrap();
        chain = combine(&mut graph, BooleanOp::Union, chain, ball);
    }
    let outputs: Vec<NodeKey> = graph.nodes().map(|(key, _)| key).collect();
    // Listing the causes of every output here took 33 million keys, 1 GB.
    let evaluation = evaluate(&mut Evaluator::default(), &graph, &outputs);
    assert_eq!(evaluation.failures().len(), 8192);
    assert_eq!(evaluation.causes(chain).len(), 8192);
}
