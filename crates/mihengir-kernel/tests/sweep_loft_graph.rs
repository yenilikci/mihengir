//! The sweep and the loft as nodes of the feature graph: their keys, their JSON
//! form, their failures, and the budgets and cancellation that bound them
//! (ADR 0041).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use mihengir_kernel::math::{Length, Point3};
use mihengir_kernel::model::{
    Budgets, ByteCount, CancelToken, Clock, EvalError, EvalOptions, Evaluator, Graph, GraphError,
    LoftSection, NodeKey, Operation,
};
use mihengir_kernel::ops;
use mihengir_kernel::profile::{Point2, Profile, Segment, Sketch, SketchLoop};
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

fn mm(value: f64) -> Length {
    Length::from_mm(value)
}

/// A disc with a round hole.
fn ring(outer: f64, inner: f64) -> Sketch {
    let circle = |radius| SketchLoop::Circle {
        centre: Point2::from_mm(0.0, 0.0),
        radius: mm(radius),
    };
    Sketch {
        outer: circle(outer),
        holes: vec![circle(inner)],
    }
}

/// A regular polygon with `count` sides.
fn polygon(count: u32, radius: f64) -> Sketch {
    let at = |k: u32| {
        let angle = f64::from(k % count) / f64::from(count) * core::f64::consts::TAU;
        Point2::from_mm(radius * libm::cos(angle), radius * libm::sin(angle))
    };
    Sketch {
        outer: SketchLoop::Path {
            start: at(0),
            segments: (1..=count).map(|k| Segment::Line { end: at(k) }).collect(),
        },
        holes: Vec::new(),
    }
}

/// Up, round a bend and along x.
const PATH: [[f64; 3]; 3] = [[0.0, 0.0, 0.0], [0.0, 0.0, 20.0], [30.0, 0.0, 20.0]];

fn sweep(feature: u64, sketch: Sketch, path: &[[f64; 3]], radius: f64) -> Operation {
    Operation::Sweep {
        feature: FeatureId::new(feature),
        sketch: Arc::new(sketch),
        path: Arc::new(
            path.iter()
                .map(|&[x, y, z]| Point3::from_mm(x, y, z))
                .collect(),
        ),
        radius: mm(radius),
    }
}

fn loft(feature: u64, sections: Vec<(f64, Sketch)>) -> Operation {
    Operation::Loft {
        feature: FeatureId::new(feature),
        sections: Arc::new(
            sections
                .into_iter()
                .map(|(height, sketch)| LoftSection {
                    height: mm(height),
                    sketch,
                })
                .collect(),
        ),
    }
}

fn pipe() -> Operation {
    sweep(2, ring(3.0, 2.0), &PATH, 8.0)
}

fn funnel() -> Operation {
    loft(3, vec![(0.0, ring(3.0, 2.0)), (5.0, ring(6.0, 4.0))])
}

const SWEEP: &str = concat!(
    r#"{"version":1,"nodes":[{"op":"sweep","feature":2,"radius":8.0,"#,
    r#""path":[[0.0,0.0,0.0],[0.0,0.0,20.0],[30.0,0.0,20.0]],"#,
    r#""outer":{"circle":{"centre":[0.0,0.0],"radius":3.0}},"#,
    r#""holes":[{"circle":{"centre":[0.0,0.0],"radius":2.0}}]}]}"#
);

const LOFT: &str = concat!(
    r#"{"version":1,"nodes":[{"op":"loft","feature":3,"sections":["#,
    r#"{"height":0.0,"outer":{"circle":{"centre":[0.0,0.0],"radius":3.0}},"#,
    r#""holes":[{"circle":{"centre":[0.0,0.0],"radius":2.0}}]},"#,
    r#"{"height":5.0,"outer":{"circle":{"centre":[0.0,0.0],"radius":6.0}},"#,
    r#""holes":[{"circle":{"centre":[0.0,0.0],"radius":4.0}}]}]}]}"#
);

#[test]
fn a_node_evaluates_to_the_body_the_kernel_builds() {
    let mut graph = Graph::new();
    let nodes = [pipe(), funnel()].map(|operation| graph.add(operation).unwrap());
    let clock = countdown(u64::MAX);
    let evaluation = Evaluator::default()
        .evaluate(&graph, &nodes, &EvalOptions::new(&clock))
        .unwrap();
    let profile = |outer, inner| Profile::new(&ring(outer, inner)).unwrap();
    let path = PATH.map(|[x, y, z]| Point3::from_mm(x, y, z));
    let bodies = [
        ops::sweep(FeatureId::new(2), &profile(3.0, 2.0), &path, mm(8.0)).unwrap(),
        ops::loft(
            FeatureId::new(3),
            &[(mm(0.0), profile(3.0, 2.0)), (mm(5.0), profile(6.0, 4.0))],
        )
        .unwrap(),
    ];
    for (node, body) in nodes.iter().zip(bodies) {
        assert_eq!(
            format!("{:?}", evaluation.body(*node).unwrap()),
            format!("{body:?}")
        );
    }
}

#[test]
fn the_keys_are_the_same_everywhere_and_cover_every_number() {
    let key_of = |operation| Graph::new().add(operation).unwrap();
    assert_eq!(
        key_of(pipe()).to_string(),
        "70b611799d36661d01ff864afc1d2295287ded16ef4467a0bd99dcf2f9f13f3c"
    );
    assert_eq!(
        key_of(funnel()).to_string(),
        "fa464b7d79bd2c9f72210793c6d01933e39dcf6e83db2142f6ec69267844580b"
    );
    let mut other = PATH;
    other[1][2] = 20.5;
    let mut keys = vec![
        key_of(pipe()),
        key_of(funnel()),
        key_of(sweep(3, ring(3.0, 2.0), &PATH, 8.0)),
        key_of(sweep(2, ring(3.0, 2.5), &PATH, 8.0)),
        key_of(sweep(2, ring(3.0, 2.0), &other, 8.0)),
        key_of(sweep(2, ring(3.0, 2.0), &PATH[..2], 8.0)),
        key_of(sweep(2, ring(3.0, 2.0), &PATH, 8.5)),
        key_of(loft(4, vec![(0.0, ring(3.0, 2.0)), (5.0, ring(6.0, 4.0))])),
        key_of(loft(3, vec![(0.0, ring(3.0, 2.0)), (5.5, ring(6.0, 4.0))])),
        key_of(loft(3, vec![(0.0, ring(3.0, 2.0)), (5.0, ring(6.0, 4.5))])),
        key_of(loft(3, vec![(0.0, ring(3.0, 2.0))])),
    ];
    let count = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), count);
}

#[test]
fn negative_zero_is_zero_and_non_finite_numbers_are_refused() {
    let path = |z: f64| [[0.0, 0.0, z], [0.0, 0.0, 9.0]];
    let rings = |z: f64, r: f64| loft(2, vec![(z, ring(r, 1.0)), (5.0, ring(3.0, 1.0))]);
    let mut graph = Graph::new();
    let swept = graph
        .add(sweep(1, ring(3.0, 2.0), &path(0.0), 0.0))
        .unwrap();
    assert_eq!(
        graph
            .add(sweep(1, ring(3.0, 2.0), &path(-0.0), -0.0))
            .unwrap(),
        swept
    );
    let lofted = graph.add(rings(0.0, 2.0)).unwrap();
    assert_eq!(graph.add(rings(-0.0, 2.0)).unwrap(), lofted);
    for value in [f64::NAN, f64::INFINITY] {
        for (operation, wrong) in [
            (sweep(1, ring(3.0, 2.0), &path(value), 0.0), "path.z"),
            (sweep(1, ring(3.0, 2.0), &path(0.0), value), "radius"),
            (sweep(1, ring(value, 2.0), &path(0.0), 0.0), "radius"),
            (rings(value, 2.0), "height"),
            (rings(0.0, value), "radius"),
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
fn a_wrong_node_fails_where_it_is_computed() {
    let mut graph = Graph::new();
    let nodes = [
        sweep(11, ring(2.0, 3.0), &PATH, 8.0),
        sweep(12, ring(3.0, 2.0), &PATH[..1], 8.0),
        sweep(13, ring(3.0, 2.0), &PATH, 0.0),
        loft(14, vec![(0.0, ring(3.0, 2.0)), (5.0, ring(2.0, 3.0))]),
        loft(15, Vec::new()),
        loft(16, vec![(0.0, ring(3.0, 2.0)), (5.0, polygon(4, 3.0))]),
        pipe(),
    ]
    .map(|operation| graph.add(operation).unwrap());
    let clock = countdown(u64::MAX);
    let evaluation = Evaluator::default()
        .evaluate(&graph, &nodes, &EvalOptions::new(&clock))
        .unwrap();
    let found: Vec<(NodeKey, &str)> = evaluation
        .failures()
        .iter()
        .map(|failure| (failure.node, failure.error.code()))
        .collect();
    assert_eq!(
        found,
        [
            (nodes[0], "E_PROFILE_HOLE_OUTSIDE"),
            (nodes[1], "E_SWEEP_PATH"),
            (nodes[2], "E_SWEEP_SHARP_CORNER"),
            (nodes[3], "E_PROFILE_HOLE_OUTSIDE"),
            (nodes[4], "E_LOFT_SECTIONS"),
            (nodes[5], "E_LOFT_SECTIONS_DIFFER"),
        ]
    );
    assert!(evaluation.body(nodes[6]).is_some());
}

#[test]
fn json_goes_both_ways() {
    for (operation, json) in [(pipe(), SWEEP), (funnel(), LOFT)] {
        let mut graph = Graph::new();
        graph.add(operation).unwrap();
        assert_eq!(serde_json::to_string(&graph).unwrap(), json);
        assert_eq!(Graph::from_json(json).unwrap(), graph);
    }
}

#[test]
fn wrong_json_is_refused() {
    for (json, from, to, message) in [
        (SWEEP, r#""radius":8.0,"#, "", "missing field `radius`"),
        (
            SWEEP,
            r#""path":[[0.0,0.0,0.0],[0.0,0.0,20.0],[30.0,0.0,20.0]],"#,
            "",
            "missing field `path`",
        ),
        (SWEEP, r#""path":["#, r#""path":[],"path":["#, "duplicate"),
        (SWEEP, "[30.0,0.0,20.0]", "[30.0,0.0]", "length"),
        (
            SWEEP,
            r#""outer":"#,
            r#""sections":[],"outer":"#,
            "`loft` only",
        ),
        (
            LOFT,
            r#""sections":["#,
            r#""path":[],"sections":["#,
            "`sweep` only",
        ),
        (
            LOFT,
            r#""sections":["#,
            r#""holes":[],"sections":["#,
            "only",
        ),
        (LOFT, r#""height":5.0,"#, "", "missing field `height`"),
        (
            LOFT,
            r#""height":5.0,"#,
            r#""height":5.0,"z":1,"#,
            "unknown field",
        ),
        (LOFT, r#""op":"loft""#, r#""op":"cuboid""#, "missing field"),
    ] {
        assert_eq!(json.matches(from).count(), 1, "{from}");
        let error = Graph::from_json(&json.replace(from, to)).unwrap_err();
        assert_eq!(error.code(), "E_GRAPH_JSON", "{to}: {error}");
        assert!(error.to_string().contains(message), "{to}: {error}");
    }
}

/// A sweep and a loft of a polygon with `count` sides.
fn large(count: u32) -> [Operation; 2] {
    [
        sweep(1, polygon(count, 3.0), &PATH[..2], 0.0),
        loft(
            4,
            vec![(0.0, polygon(count, 3.0)), (5.0, polygon(count, 6.0))],
        ),
    ]
}

#[test]
fn a_large_node_counts_against_the_memory_budget_before_it_is_computed() {
    for operation in large(1_000) {
        let mut graph = Graph::new();
        let node = graph.add(operation).unwrap();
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
        assert_eq!(error.code(), "E_MEMORY_BUDGET_EXCEEDED");
        // Far too little stops it before the body exists.
        let before = clock.reads.load(Ordering::Relaxed);
        let error = evaluate(100_000).unwrap_err();
        assert_eq!(error.code(), "E_MEMORY_BUDGET_EXCEEDED");
        assert!(clock.reads.load(Ordering::Relaxed) - before < 100);
    }
}

#[test]
fn the_work_can_be_stopped() {
    for operation in large(200) {
        let mut graph = Graph::new();
        let node = graph.add(operation).unwrap();
        let full = countdown(u64::MAX);
        let options = EvalOptions::new(&full).with_cancellation(full.token.clone());
        Evaluator::default()
            .evaluate(&graph, &[node], &options)
            .unwrap();
        let reads = full.reads.load(Ordering::Relaxed);
        assert!(reads > 200, "asked {reads} times");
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
fn results_do_not_depend_on_threads_or_the_cache() {
    let mut graph = Graph::new();
    let mut nodes = vec![graph.add(pipe()).unwrap(), graph.add(funnel()).unwrap()];
    nodes.extend(large(50).map(|operation| graph.add(operation).unwrap()));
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
