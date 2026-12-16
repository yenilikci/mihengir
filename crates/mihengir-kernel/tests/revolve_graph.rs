//! The turned profile as a node of the feature graph: its key, its JSON form,
//! its failures, and the budgets and cancellation that bound it (ADR 0038).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use mihengir_kernel::math::{Angle, Length};
use mihengir_kernel::model::{
    Budgets, ByteCount, CancelToken, Clock, EvalError, EvalOptions, Evaluator, Graph, GraphError,
    NodeError, NodeKey, Operation,
};
use mihengir_kernel::ops;
use mihengir_kernel::profile::{Point2, Profile, Segment, Sketch, SketchLoop, Turn};
use mihengir_kernel::props::mass_properties;
use mihengir_kernel::topo::FeatureId;

/// A clock that cancels an evaluation when it is read often enough, and
/// otherwise stands still.
struct Countdown {
    reads: AtomicU64,
    after: u64,
    token: CancelToken,
}

impl Clock for Countdown {
    fn now(&self) -> Duration {
        if self.reads.fetch_add(1, Ordering::Relaxed) == self.after {
            self.token.cancel();
        }
        Duration::ZERO
    }
}

fn countdown(after: u64) -> Countdown {
    Countdown {
        reads: AtomicU64::new(0),
        after,
        token: CancelToken::new(),
    }
}

/// A quarter disc of radius 5 that stands on the axis, with a round hole.
fn sketch() -> Sketch {
    let line = |x: f64, y: f64| Segment::Line {
        end: Point2::from_mm(x, y),
    };
    Sketch {
        outer: SketchLoop::Path {
            start: Point2::from_mm(0.0, 0.0),
            segments: vec![
                line(5.0, 0.0),
                Segment::Arc {
                    end: Point2::from_mm(0.0, 5.0),
                    centre: Point2::from_mm(0.0, 0.0),
                    turn: Turn::CounterClockwise,
                },
                line(0.0, 0.0),
            ],
        },
        holes: vec![SketchLoop::Circle {
            centre: Point2::from_mm(2.0, 2.0),
            radius: Length::from_mm(1.0),
        }],
    }
}

fn revolve(feature: u64, sketch: Sketch, radians: f64) -> Operation {
    Operation::Revolve {
        feature: FeatureId::new(feature),
        sketch: Arc::new(sketch),
        angle: Angle::from_radians(radians),
    }
}

/// A toothed rack with `count` segments beside the axis.
fn rack(count: u32) -> Sketch {
    let at = |k: u32| {
        let r = if k.is_multiple_of(2) { 50.0 } else { 48.0 };
        Point2::from_mm(r, f64::from(k))
    };
    let line = |end| Segment::Line { end };
    let mut segments: Vec<Segment> = (1..count - 2).map(|k| line(at(k))).collect();
    segments.push(line(Point2::from_mm(40.0, f64::from(count - 3))));
    segments.push(line(Point2::from_mm(40.0, 0.0)));
    segments.push(line(at(0)));
    Sketch {
        outer: SketchLoop::Path {
            start: at(0),
            segments,
        },
        holes: Vec::new(),
    }
}

const FULL: f64 = core::f64::consts::TAU;

const JSON: &str = concat!(
    r#"{"version":1,"nodes":[{"op":"revolve","feature":2,"angle":1.5,"#,
    r#""outer":{"path":{"start":[0.0,0.0],"segments":[{"line":{"end":[5.0,0.0]}},"#,
    r#"{"arc":{"end":[0.0,5.0],"centre":[0.0,0.0],"turn":"counter_clockwise"}},"#,
    r#"{"line":{"end":[0.0,0.0]}}]}},"#,
    r#""holes":[{"circle":{"centre":[2.0,2.0],"radius":1.0}}]}]}"#
);

#[test]
fn a_node_evaluates_to_the_body_the_kernel_builds() {
    let clock = countdown(u64::MAX);
    for angle in [FULL, 1.5] {
        let mut graph = Graph::new();
        let node = graph.add(revolve(2, sketch(), angle)).unwrap();
        let evaluation = Evaluator::default()
            .evaluate(&graph, &[node], &EvalOptions::new(&clock))
            .unwrap();
        let profile = Profile::new(&sketch()).unwrap();
        let angle = Angle::from_radians(angle);
        let body = ops::revolve(FeatureId::new(2), &profile, angle).unwrap();
        assert_eq!(
            format!("{:?}", evaluation.body(node).unwrap()),
            format!("{body:?}")
        );
    }
}

#[test]
fn the_key_is_the_same_everywhere_and_covers_every_number() {
    let key_of = |operation| Graph::new().add(operation).unwrap();
    let key = key_of(revolve(2, sketch(), 1.5));
    assert_eq!(
        key.to_string(),
        "4160490d34680a07e5e5fd0ce56433226acae73174b1ce374972f74e5e87140f"
    );
    // The sketch has the encoding of an extrusion, whose test covers it.
    let mut keys = vec![
        key,
        key_of(revolve(3, sketch(), 1.5)),
        key_of(revolve(2, sketch(), FULL)),
        key_of(revolve(2, sketch(), 1.5 + f64::EPSILON)),
        key_of(revolve(2, rack(8), 1.5)),
        key_of(Operation::Extrude {
            feature: FeatureId::new(2),
            sketch: Arc::new(sketch()),
            height: Length::from_mm(1.5),
        }),
    ];
    let count = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), count);
}

#[test]
fn negative_zero_is_zero_and_non_finite_numbers_are_refused() {
    let with = |value: f64| {
        let mut sketch = sketch();
        if let SketchLoop::Path { start, .. } = &mut sketch.outer {
            start.x = Length::from_mm(value);
        }
        sketch
    };
    let mut graph = Graph::new();
    let key = graph.add(revolve(2, with(0.0), 1.5)).unwrap();
    assert_eq!(graph.add(revolve(2, with(-0.0), 1.5)).unwrap(), key);
    let zero = graph.add(revolve(4, sketch(), 0.0)).unwrap();
    assert_eq!(graph.add(revolve(4, sketch(), -0.0)).unwrap(), zero);
    for value in [f64::NAN, f64::INFINITY] {
        for (operation, wrong) in [
            (revolve(2, with(value), 1.5), "start.x"),
            (revolve(2, sketch(), value), "angle"),
        ] {
            let error = graph.add(operation).unwrap_err();
            assert!(
                matches!(error, GraphError::NonFiniteParameter { name, .. } if name == wrong),
                "{error}"
            );
        }
    }
    assert_eq!(graph.len(), 2);
}

#[test]
fn a_wrong_sketch_or_angle_fails_where_the_node_is_computed() {
    let mut open = sketch();
    if let SketchLoop::Path { segments, .. } = &mut open.outer {
        segments.pop();
    }
    let disc = Sketch {
        outer: SketchLoop::Circle {
            centre: Point2::from_mm(0.0, 0.0),
            radius: Length::from_mm(3.0),
        },
        holes: Vec::new(),
    };
    let mut graph = Graph::new();
    let nodes = [
        revolve(1, open, FULL),
        revolve(2, sketch(), 0.0),
        revolve(3, sketch(), 7.0),
        revolve(4, disc, FULL),
        revolve(5, sketch(), FULL),
    ]
    .map(|operation| graph.add(operation).unwrap());
    let clock = countdown(u64::MAX);
    let evaluation = Evaluator::default()
        .evaluate(&graph, &nodes, &EvalOptions::new(&clock))
        .unwrap();
    let failures = evaluation.failures();
    let found: Vec<(NodeKey, &str)> = failures
        .iter()
        .map(|failure| (failure.node, failure.error.code()))
        .collect();
    assert_eq!(
        found,
        [
            (nodes[0], "E_PROFILE_OPEN"),
            (nodes[1], "E_REVOLVE_ANGLE"),
            (nodes[2], "E_REVOLVE_ANGLE"),
            (nodes[3], "E_REVOLVE_CROSSES_AXIS"),
        ]
    );
    assert!(matches!(failures[3].error, NodeError::Primitive(_)));
    assert!(evaluation.body(nodes[4]).is_some());
}

#[test]
fn json_goes_both_ways() {
    let mut graph = Graph::new();
    graph.add(revolve(2, sketch(), 1.5)).unwrap();
    assert_eq!(serde_json::to_string(&graph).unwrap(), JSON);
    assert_eq!(Graph::from_json(JSON).unwrap(), graph);
    // A full turn keeps its bits.
    let mut graph = Graph::new();
    graph.add(revolve(2, sketch(), FULL)).unwrap();
    let json = serde_json::to_string(&graph).unwrap();
    assert_eq!(Graph::from_json(&json).unwrap(), graph);
}

#[test]
fn wrong_json_is_refused() {
    for (from, to, message) in [
        (r#""angle":1.5,"#, "", "missing field `angle`"),
        (r#""angle":1.5"#, r#""height":1.5"#, "height"),
        (r#""angle":1.5"#, r#""angle":1.5,"angle":2"#, "duplicate"),
        (r#""op":"revolve""#, r#""op":"extrude""#, "angle"),
    ] {
        assert_eq!(JSON.matches(from).count(), 1, "{from}");
        let error = Graph::from_json(&JSON.replace(from, to)).unwrap_err();
        assert_eq!(error.code(), "E_GRAPH_JSON", "{to}: {error}");
        assert!(error.to_string().contains(message), "{to}: {error}");
    }
}

#[test]
fn a_large_sketch_counts_against_the_memory_budget_before_it_is_computed() {
    for angle in [FULL, 1.5] {
        let mut graph = Graph::new();
        let node = graph.add(revolve(1, rack(1_000), angle)).unwrap();
        let clock = countdown(u64::MAX);
        let evaluate = |memory: u64| {
            let options = EvalOptions::new(&clock).with_budgets(Budgets {
                memory: ByteCount::new(memory),
                ..Budgets::default()
            });
            Evaluator::default().evaluate(&graph, &[node], &options)
        };
        let used = evaluate(1 << 30).unwrap().stats().memory.get();
        assert!(used > 1_000 * 1_000, "{used}");
        let error = evaluate(used - 1).unwrap_err();
        assert!(
            matches!(error, EvalError::MemoryBudgetExceeded { .. }),
            "{error}"
        );
        // Far too little stops it before the body exists.
        let clock = countdown(u64::MAX);
        let options = EvalOptions::new(&clock).with_budgets(Budgets {
            memory: ByteCount::new(100_000),
            ..Budgets::default()
        });
        let error = Evaluator::default()
            .evaluate(&graph, &[node], &options)
            .unwrap_err();
        assert_eq!(error.code(), "E_MEMORY_BUDGET_EXCEEDED");
        assert!(clock.reads.load(Ordering::Relaxed) < 100);
    }
}

#[test]
fn the_check_of_a_turned_profile_can_be_stopped() {
    for angle in [FULL, 1.5] {
        let mut graph = Graph::new();
        let node = graph.add(revolve(1, rack(200), angle)).unwrap();
        let full = countdown(u64::MAX);
        let options = EvalOptions::new(&full).with_cancellation(full.token.clone());
        Evaluator::default()
            .evaluate(&graph, &[node], &options)
            .unwrap();
        let reads = full.reads.load(Ordering::Relaxed);
        assert!(
            reads > 200,
            "asked {reads} times, at least once for each face"
        );
        for after in [reads / 4, reads / 2, reads - 5] {
            let clock = countdown(after);
            let options = EvalOptions::new(&clock).with_cancellation(clock.token.clone());
            let mut evaluator = Evaluator::default();
            let error = evaluator.evaluate(&graph, &[node], &options).unwrap_err();
            assert_eq!(error, EvalError::Cancelled);
            assert_eq!(evaluator.cached_bytes().get(), 0);
        }
    }
}

#[test]
fn bodies_checked_side_by_side_do_not_fail_for_their_share() {
    let mut graph = Graph::new();
    let nodes: Vec<NodeKey> = (0..8)
        .map(|id| graph.add(revolve(id, rack(20), FULL)).unwrap())
        .collect();
    let clock = countdown(u64::MAX);
    let evaluate = |nodes: &[NodeKey], triangles: u64| {
        let options = EvalOptions::new(&clock).with_budgets(Budgets {
            triangles,
            ..Budgets::default()
        });
        Evaluator::default()
            .evaluate(&graph, nodes, &options)
            .map(|found| found.failures().len())
    };
    // The smallest budget one of them passes is enough for all of them.
    let (mut low, mut enough) = (0, Budgets::default().triangles);
    while enough - low > 1 {
        let middle = u64::midpoint(low, enough);
        if evaluate(&nodes[..1], middle) == Ok(0) {
            enough = middle;
        } else {
            low = middle;
        }
    }
    assert!(enough > 10, "{enough}");
    assert_eq!(evaluate(&nodes, enough), Ok(0));
    let error = evaluate(&nodes, enough - 1).unwrap_err();
    assert_eq!(error.code(), "E_TRIANGLE_BUDGET_EXCEEDED");
}

#[test]
fn results_do_not_depend_on_threads_or_the_cache() {
    let mut graph = Graph::new();
    let nodes: Vec<NodeKey> = (0..6)
        .map(|id: u64| {
            let sketch = if id.is_multiple_of(2) {
                sketch()
            } else {
                rack(50)
            };
            let angle = if id < 3 { FULL } else { 1.5 };
            graph.add(revolve(id, sketch, angle)).unwrap()
        })
        .collect();
    let clock = countdown(u64::MAX);
    let answer = |evaluator: &mut Evaluator, threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let found = pool
            .install(|| evaluator.evaluate(&graph, &nodes, &EvalOptions::new(&clock)))
            .unwrap();
        let body = |&node: &NodeKey| {
            let body = found.body(node).unwrap();
            format!("{body:?} {:?}", mass_properties(body).unwrap())
        };
        nodes.iter().map(body).collect::<String>()
    };
    let expected = answer(&mut Evaluator::default(), 1);
    let mut warm = Evaluator::default();
    for threads in [1, 2, 8] {
        assert_eq!(answer(&mut Evaluator::default(), threads), expected);
        assert_eq!(answer(&mut warm, threads), expected);
    }
}
