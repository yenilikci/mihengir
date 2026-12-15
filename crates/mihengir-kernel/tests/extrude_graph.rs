//! The extrusion as a node of the feature graph: its key, its JSON form, its
//! failures, and the budgets and cancellation that bound it (ADR 0036).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use mihengir_kernel::boolean::BooleanOp;
use mihengir_kernel::math::Length;
use mihengir_kernel::model::{
    Budgets, ByteCount, CancelToken, Clock, EvalError, EvalOptions, Evaluator, Graph, GraphError,
    NodeError, NodeKey, Operation,
};
use mihengir_kernel::ops;
use mihengir_kernel::profile::{Point2, Profile, ProfileError, Segment, Sketch, SketchLoop, Turn};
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

/// A half disc of radius 5 with a round hole.
fn sketch() -> Sketch {
    Sketch {
        outer: SketchLoop::Path {
            start: Point2::from_mm(-5.0, 0.0),
            segments: vec![
                Segment::Line {
                    end: Point2::from_mm(5.0, 0.0),
                },
                Segment::Arc {
                    end: Point2::from_mm(-5.0, 0.0),
                    centre: Point2::from_mm(0.0, 0.0),
                    turn: Turn::CounterClockwise,
                },
            ],
        },
        holes: vec![SketchLoop::Circle {
            centre: Point2::from_mm(0.0, 2.0),
            radius: Length::from_mm(1.0),
        }],
    }
}

fn extrude(feature: u64, sketch: Sketch, height: f64) -> Operation {
    Operation::Extrude {
        feature: FeatureId::new(feature),
        sketch: Arc::new(sketch),
        height: Length::from_mm(height),
    }
}

/// A toothed wheel with `count` segments.
fn wheel(count: u32) -> Sketch {
    let at = |k: u32| {
        let angle = core::f64::consts::TAU * f64::from(k % count) / f64::from(count);
        let r = if k.is_multiple_of(2) { 50.0 } else { 48.0 };
        Point2::from_mm(r * libm::cos(angle), r * libm::sin(angle))
    };
    Sketch {
        outer: SketchLoop::Path {
            start: at(0),
            segments: (1..=count).map(|k| Segment::Line { end: at(k) }).collect(),
        },
        holes: Vec::new(),
    }
}

const JSON: &str = concat!(
    r#"{"version":1,"nodes":[{"op":"extrude","feature":2,"height":4.0,"#,
    r#""outer":{"path":{"start":[-5.0,0.0],"segments":[{"line":{"end":[5.0,0.0]}},"#,
    r#"{"arc":{"end":[-5.0,0.0],"centre":[0.0,0.0],"turn":"counter_clockwise"}}]}},"#,
    r#""holes":[{"circle":{"centre":[0.0,2.0],"radius":1.0}}]}]}"#
);

#[test]
fn a_node_evaluates_to_the_body_the_kernel_builds() {
    let mut graph = Graph::new();
    let node = graph.add(extrude(2, sketch(), 4.0)).unwrap();
    let clock = countdown(u64::MAX);
    let evaluation = Evaluator::default()
        .evaluate(&graph, &[node], &EvalOptions::new(&clock))
        .unwrap();
    let profile = Profile::new(&sketch()).unwrap();
    let body = ops::extrude(FeatureId::new(2), &profile, Length::from_mm(4.0)).unwrap();
    assert_eq!(
        format!("{:?}", evaluation.body(node).unwrap()),
        format!("{body:?}")
    );
    // A boolean takes it like any other node.
    let bar = graph
        .add(Operation::Cylinder {
            feature: FeatureId::new(3),
            radius: Length::from_mm(0.5),
            height: Length::from_mm(6.0),
        })
        .unwrap();
    let both = graph
        .add(Operation::Boolean {
            op: BooleanOp::Union,
            first: node,
            second: bar,
        })
        .unwrap();
    let evaluation = Evaluator::default()
        .evaluate(&graph, &[both], &EvalOptions::new(&clock))
        .unwrap();
    assert!(
        evaluation.body(both).is_some(),
        "{:?}",
        evaluation.failures()
    );
}

#[test]
fn the_key_is_the_same_everywhere_and_covers_every_number() {
    let key_of = |operation| Graph::new().add(operation).unwrap();
    let key = key_of(extrude(2, sketch(), 4.0));
    assert_eq!(
        key.to_string(),
        "c6e9a449d96f45f05730f4383d55d97c00a335d167502b300d7756f4ab5fe050"
    );
    let mut keys = vec![key];
    keys.push(key_of(extrude(3, sketch(), 4.0)));
    keys.push(key_of(extrude(2, sketch(), 5.0)));
    let mut change = |edit: &dyn Fn(&mut Sketch)| {
        let mut sketch = sketch();
        edit(&mut sketch);
        keys.push(key_of(extrude(2, sketch, 4.0)));
    };
    let arc = |end, centre, turn| Segment::Arc { end, centre, turn };
    let [a, b, c] = [[-5.0, 0.0], [0.0, 0.0], [1.0, 1.0]].map(Point2::from);
    change(&|sketch| sketch.holes.clear());
    change(&|sketch| sketch.holes.push(sketch.holes[0].clone()));
    change(&|sketch| core::mem::swap(&mut sketch.outer, &mut sketch.holes[0]));
    for segment in [
        Segment::Line { end: a },
        arc(c, b, Turn::CounterClockwise),
        arc(a, c, Turn::CounterClockwise),
        arc(a, b, Turn::Clockwise),
    ] {
        change(&|sketch| {
            if let SketchLoop::Path { segments, .. } = &mut sketch.outer {
                segments[1] = segment;
            }
        });
    }
    change(&|sketch| {
        if let SketchLoop::Path { start, .. } = &mut sketch.outer {
            *start = c;
        }
    });
    change(&|sketch| {
        sketch.holes[0] = SketchLoop::Circle {
            centre: c,
            radius: Length::from_mm(1.0),
        };
    });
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
            start.y = Length::from_mm(value);
        }
        sketch
    };
    let mut graph = Graph::new();
    let key = graph.add(extrude(2, with(0.0), 4.0)).unwrap();
    assert_eq!(graph.add(extrude(2, with(-0.0), 4.0)).unwrap(), key);
    for value in [f64::NAN, f64::NEG_INFINITY] {
        let error = graph.add(extrude(2, with(value), 4.0)).unwrap_err();
        assert!(
            matches!(
                error,
                GraphError::NonFiniteParameter {
                    name: "start.y",
                    ..
                }
            ),
            "{error}"
        );
        assert!(graph.add(extrude(2, sketch(), value)).is_err());
    }
    assert_eq!(graph.len(), 1);
}

#[test]
fn a_wrong_sketch_or_height_fails_where_the_node_is_computed() {
    let mut open = sketch();
    if let SketchLoop::Path { segments, .. } = &mut open.outer {
        segments.pop();
    }
    let mut graph = Graph::new();
    let open = graph.add(extrude(1, open, 4.0)).unwrap();
    let flat = graph.add(extrude(2, sketch(), 0.0)).unwrap();
    let fine = graph.add(extrude(3, sketch(), 1.0)).unwrap();
    let clock = countdown(u64::MAX);
    let evaluation = Evaluator::default()
        .evaluate(&graph, &[open, flat, fine], &EvalOptions::new(&clock))
        .unwrap();
    let failures = evaluation.failures();
    let found: Vec<(NodeKey, &str)> = failures
        .iter()
        .map(|failure| (failure.node, failure.error.code()))
        .collect();
    assert_eq!(
        found,
        [(open, "E_PROFILE_OPEN"), (flat, "E_INVALID_DIMENSION")]
    );
    assert!(matches!(
        failures[0].error,
        NodeError::Profile(ProfileError::OpenLoop { .. })
    ));
    assert!(evaluation.body(fine).is_some());
}

#[test]
fn json_goes_both_ways() {
    let mut graph = Graph::new();
    graph.add(extrude(2, sketch(), 4.0)).unwrap();
    assert_eq!(serde_json::to_string(&graph).unwrap(), JSON);
    assert_eq!(Graph::from_json(JSON).unwrap(), graph);
    // As written by hand.
    let by_hand = JSON.replace(".0", "").replace(',', " ,\n");
    assert_eq!(Graph::from_json(&by_hand).unwrap(), graph);
}

#[test]
fn wrong_json_is_refused() {
    for (from, to, message) in [
        (r#""outer":"#, r#""inner":"#, "expected f64"),
        (r#""holes":"#, r#""hole":"#, "expected f64"),
        (
            r#","holes":[{"circle":{"centre":[0.0,2.0],"radius":1.0}}]"#,
            "",
            "missing field `holes`",
        ),
        (
            r#""op":"extrude","#,
            r#""op":"cuboid","x":1,"y":1,"z":1,"#,
            "height",
        ),
        (
            r#""op":"extrude","feature":2,"height":4.0,"#,
            r#""op":"sphere","feature":2,"radius":4.0,"#,
            "extrude",
        ),
        (
            r#""holes":"#,
            r#""holes":[],"holes":"#,
            "duplicate field `holes`",
        ),
        (r#""turn":"counter_clockwise""#, r#""turn":"left""#, "left"),
        (
            r#""radius":1.0"#,
            r#""radius":1.0,"diameter":2.0"#,
            "diameter",
        ),
        ("[5.0,0.0]", "[5.0]", "length"),
        ("[5.0,0.0]", "[5.0,0.0,0.0]", "trailing"),
        (r#"{"line":"#, r#"{"spline":"#, "spline"),
        // Fields have names.
        (
            r#"{"centre":[0.0,2.0],"radius":1.0}"#,
            "[[0.0,2.0],1.0]",
            "expected an object",
        ),
        (
            r#"{"line":{"end":[5.0,0.0]}}"#,
            r#"{"line":[[5.0,0.0]]}"#,
            "expected an object",
        ),
    ] {
        assert_eq!(JSON.matches(from).count(), 1, "{from}");
        let error = Graph::from_json(&JSON.replace(from, to)).unwrap_err();
        assert_eq!(error.code(), "E_GRAPH_JSON", "{to}: {error}");
        assert!(error.to_string().contains(message), "{to}: {error}");
    }
}

#[test]
fn a_large_sketch_counts_against_the_memory_budget_before_it_is_computed() {
    let mut graph = Graph::new();
    let node = graph.add(extrude(1, wheel(2_000), 5.0)).unwrap();
    let clock = countdown(u64::MAX);
    let evaluate = |memory: u64| {
        let options = EvalOptions::new(&clock).with_budgets(Budgets {
            memory: ByteCount::new(memory),
            ..Budgets::default()
        });
        Evaluator::default().evaluate(&graph, &[node], &options)
    };
    // The estimate is what the body takes.
    let used = evaluate(1 << 30).unwrap().stats().memory.get();
    assert!(used > 2_000 * 1_000, "{used}");
    let error = evaluate(used - 1).unwrap_err();
    assert!(
        matches!(error, EvalError::MemoryBudgetExceeded { measured, .. } if measured.get() == used),
        "{error}"
    );
}

#[test]
fn the_check_of_an_extrusion_can_be_stopped() {
    let mut graph = Graph::new();
    let node = graph.add(extrude(1, wheel(400), 5.0)).unwrap();
    let full = countdown(u64::MAX);
    let options = EvalOptions::new(&full).with_cancellation(full.token.clone());
    Evaluator::default()
        .evaluate(&graph, &[node], &options)
        .unwrap();
    let reads = full.reads.load(Ordering::Relaxed);
    assert!(
        reads > 400,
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

#[test]
fn extrusions_checked_side_by_side_do_not_fail_for_their_share() {
    let mut graph = Graph::new();
    let nodes: Vec<NodeKey> = (0..16)
        .map(|id| graph.add(extrude(id, wheel(100), 5.0)).unwrap())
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
    let enough = (1..100_000)
        .find(|&budget| evaluate(&nodes[..1], budget).is_ok())
        .unwrap();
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
                wheel(50)
            };
            graph.add(extrude(id, sketch, 5.0)).unwrap()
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
