//! The boolean torture corpus (plan section 3.2, ADR 0004).
//!
//! The CI subset runs on every pull request, on Linux, macOS, Windows and
//! WebAssembly (WASI). Besides the criteria it pins the hash of every output
//! bit: a different hash on any platform means the engine is not
//! deterministic there, or that its output changed.
//!
//! The full corpus of 10,000 pairs is ignored by default. It pins the cases
//! the engine is known to fail, so that a fix or a new failure shows.
//!
//! The same corpus runs through the full boolean pipeline (plan section 3.2,
//! ADR 0011): a CI subset with its own pinned hash, and the full corpus of
//! three seeds, ignored, which must never give a wrong body and pins the
//! operations that end in a typed error. The curved corpus (ADR 0014) does
//! the same for bodies with curved faces: a CI subset with a pinned hash and
//! the full corpus of three seeds, ignored. CI runs the ignored tests on
//! every change to the code, two jobs per seed (ADR 0046). Run them all with
//!
//! ```text
//! cargo test --release -p mihengir-bench-robustness --test corpus -- --ignored --nocapture
//! ```

use mihengir_bench_robustness::check::run;
use mihengir_bench_robustness::{curved, pipeline};

/// The corpus seed: "mihengir" in ASCII.
const SEED: u64 = 0x6D69_6865_6E67_6972;

/// Cases in the CI subset: 50 per family.
const CI_CASES: u64 = 200;

/// The hash of every output of the CI subset, identical on every platform.
const CI_HASH: u64 = 0x6380_BEFA_B69B_6C6D;

#[test]
fn ci_subset_meets_every_criterion_with_the_pinned_output() {
    let summary = run(SEED, 0..CI_CASES);
    println!("{summary}");
    assert!(summary.failures.is_empty(), "{summary}");
    assert_eq!(summary.hash, CI_HASH, "the output bits changed:\n{summary}");
}

/// The cases of the full corpus that `boolmesh` 0.2.3 gets wrong (ADR 0004):
/// a union of a box with a lengthened copy that shares its faces, in a
/// rotated frame (1642, 6546, 8254, 8654) or moved by 4.1e-5 mm (6803), and a
/// difference of such a pair that leaves a zero-volume shell with a triangle
/// off its source face (794). Swapping the operands of the unions gives the
/// right result.
const KNOWN_FAILURES: [u64; 6] = [794, 1642, 6546, 6803, 8254, 8654];

#[test]
#[ignore = "10,000 pairs, about 15 s in release; see the module documentation"]
fn full_corpus_fails_only_the_known_cases() {
    let summary = run(SEED, 0..10_000);
    println!("{summary}");
    let failed: Vec<u64> = summary.failures.iter().map(|f| f.index).collect();
    assert_eq!(failed, KNOWN_FAILURES, "{summary}");
}

/// Known failures for two more seeds, which widen the sample to 90,000
/// operations (ADR 0004): unions of boxes sharing faces (seed 1: 734, 1302;
/// seed 2: 9809), a difference of a box and a copy offset by 7.6e-4 mm
/// (seed 1: 9975) and a zero-volume shell (seed 2: 9990).
const MORE_SEEDS: [(u64, &[u64]); 2] = [(1, &[734, 1302, 9975]), (2, &[9809, 9990])];

#[test]
#[ignore = "20,000 pairs, about 30 s in release; see the module documentation"]
fn more_seeds_fail_only_the_known_cases() {
    for (seed, known) in MORE_SEEDS {
        let summary = run(seed, 0..10_000);
        println!("seed {seed}: {summary}");
        let failed: Vec<u64> = summary.failures.iter().map(|f| f.index).collect();
        assert_eq!(failed, known, "seed {seed}: {summary}");
    }
}

/// Cases in the pipeline's CI subset: 10 per family.
const PIPELINE_CI_CASES: u64 = 40;

/// The hash of every output of the pipeline's CI subset, identical on every
/// platform.
const PIPELINE_CI_HASH: u64 = 0xE6B9_3B00_6624_9286;

/// Unions of the full corpus whose operands touch only to rounding, which
/// the self-intersection check once took for crossing (ADR 0017): two
/// coplanar cases and one moved by a near offset.
#[test]
fn unions_of_operands_touching_to_rounding_pass() {
    for index in [173, 277, 747] {
        let case = mihengir_bench_robustness::corpus::case(SEED, index);
        let op = mihengir_kernel::boolean::BooleanOp::Union;
        let result = pipeline::run_one(&case, op).unwrap_or_else(|e| panic!("case {index}: {e}"));
        pipeline::judge(&case, op, result.body()).unwrap_or_else(|e| panic!("case {index}: {e}"));
    }
}

#[test]
fn pipeline_ci_subset_is_exact_with_the_pinned_output() {
    let summary = pipeline::run(SEED, 0..PIPELINE_CI_CASES);
    println!("{summary}");
    assert!(summary.misses.is_empty(), "{summary}");
    assert_eq!(
        summary.hash, PIPELINE_CI_HASH,
        "the output bits changed:\n{summary}"
    );
}

/// The operations of the full corpus that end in a typed error on the
/// pipeline, one per line as `seed case operation` (ADR 0011). No
/// operation may end in a wrong body.
const PIPELINE_KNOWN_ERRORS: &str = include_str!("pipeline_known_errors.txt");

fn partition(total: u64, half: Option<&str>) -> Option<std::ops::Range<u64>> {
    let cases = match half {
        None => 0..total,
        Some("first") => 0..total / 2,
        Some("second") => total / 2..total,
        _ => return None,
    };
    (!cases.is_empty()).then_some(cases)
}

#[expect(
    clippy::expect_used,
    reason = "invalid CI input must fail the corpus test"
)]
fn cases(total: u64) -> std::ops::Range<u64> {
    let half = std::env::var_os("MIHENGIR_CORPUS_HALF");
    let half = half
        .as_ref()
        .map(|s| s.to_str().expect("non-UTF-8 partition"));
    partition(total, half).expect("expected first or second corpus partition")
}

#[expect(
    clippy::expect_used,
    reason = "malformed pinned rows must fail the corpus test"
)]
fn expected<'a>(known: &'a str, seed: u64, range: &std::ops::Range<u64>) -> Vec<&'a str> {
    known
        .lines()
        .filter(|line| {
            let mut fields = line.split(' ');
            let key = fields
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .expect("invalid corpus seed or index");
            let index = fields
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .expect("invalid corpus seed or index");
            key == seed && range.contains(&index)
        })
        .collect()
}

/// Runs the full corpus with `seed` through the pipeline and checks it
/// against [`PIPELINE_KNOWN_ERRORS`].
fn pipeline_full_corpus(seed: u64) {
    let range = cases(10_000);
    println!("Running pipeline seed {seed} {range:?}");
    let summary = pipeline::run(seed, range.clone());
    assert_eq!(summary.cases, range);
    assert_eq!(summary.runs as u64, 3 * (range.end - range.start));
    println!("seed {seed}: {summary}");
    let wrong: Vec<_> = summary
        .misses
        .iter()
        .filter(|m| matches!(m.outcome, pipeline::Outcome::Wrong(_)))
        .collect();
    assert!(wrong.is_empty(), "seed {seed}: wrong bodies: {wrong:?}");
    let found: Vec<String> = summary
        .misses
        .iter()
        .map(|m| format!("{seed} {} {:?}", m.index, m.op))
        .collect();
    let known = expected(PIPELINE_KNOWN_ERRORS, seed, &range);
    assert_eq!(found, known, "seed {seed}: the typed errors changed");
}

#[test]
#[ignore = "30,000 operations, about 17 min in release; see the module documentation"]
fn pipeline_full_corpus_is_never_wrong_and_fails_only_the_known_operations() {
    pipeline_full_corpus(SEED);
}

#[test]
#[ignore = "30,000 operations, about 7 min in release; see the module documentation"]
fn pipeline_seed_1_is_never_wrong_and_fails_only_the_known_operations() {
    pipeline_full_corpus(MORE_SEEDS[0].0);
}

#[test]
#[ignore = "30,000 operations, about 7 min in release; see the module documentation"]
fn pipeline_seed_2_is_never_wrong_and_fails_only_the_known_operations() {
    pipeline_full_corpus(MORE_SEEDS[1].0);
}

/// Cases in the curved CI subset: 2 per family.
const CURVED_CI_CASES: u64 = 10;

/// The hash of every output of the curved CI subset, identical on every
/// platform.
const CURVED_CI_HASH: u64 = 0x83CF_3513_070E_768C;

#[test]
fn curved_ci_subset_is_exact_with_the_pinned_output() {
    let summary = curved::run(SEED, 0..CURVED_CI_CASES);
    println!("{summary}");
    assert_eq!(summary.wrong(), 0, "{summary}");
    assert_eq!(
        summary.hash, CURVED_CI_HASH,
        "the output bits changed:\n{summary}"
    );
}

/// The operations of the full curved corpus that end in a typed error, one
/// per line as `seed case operation` (ADR 0014). No operation may end in a
/// wrong body.
const CURVED_KNOWN_ERRORS: &str = include_str!("curved_known_errors.txt");

/// Cases in each full curved corpus run: 200 per family.
const CURVED_CASES: u64 = 1_000;

/// Runs the full curved corpus with `seed` and checks it against
/// [`CURVED_KNOWN_ERRORS`].
fn curved_full_corpus(seed: u64) {
    let range = cases(CURVED_CASES);
    println!("Running curved seed {seed} {range:?}");
    let summary = curved::run(seed, range.clone());
    assert_eq!(summary.cases, range);
    assert_eq!(summary.runs as u64, 3 * (range.end - range.start));
    println!("seed {seed}: {summary}");
    let wrong: Vec<_> = summary
        .misses
        .iter()
        .filter(|m| matches!(m.outcome, pipeline::Outcome::Wrong(_)))
        .collect();
    assert!(wrong.is_empty(), "seed {seed}: wrong bodies: {wrong:?}");
    let found: Vec<String> = summary
        .misses
        .iter()
        .map(|m| format!("{seed} {} {:?}", m.index, m.op))
        .collect();
    let known = expected(CURVED_KNOWN_ERRORS, seed, &range);
    assert_eq!(found, known, "seed {seed}: the typed errors changed");
}

#[test]
#[ignore = "3,000 operations, about 4 min in release; see the module documentation"]
fn curved_full_corpus_is_never_wrong_and_fails_only_the_known_operations() {
    curved_full_corpus(SEED);
}

#[test]
#[ignore = "3,000 operations, about 4 min in release; see the module documentation"]
fn curved_seed_1_is_never_wrong_and_fails_only_the_known_operations() {
    curved_full_corpus(1);
}

#[test]
#[ignore = "3,000 operations, about 4 min in release; see the module documentation"]
fn curved_seed_2_is_never_wrong_and_fails_only_the_known_operations() {
    curved_full_corpus(2);
}

#[test]
fn partitions_cover_each_case_once() {
    for total in [10_000, CURVED_CASES] {
        let full = partition(total, None).unwrap();
        assert_eq!(full, 0..total);
        let first = partition(total, Some("first")).unwrap();
        let second = partition(total, Some("second")).unwrap();
        assert_eq!(first, 0..total / 2);
        assert_eq!(second, total / 2..total);
        assert!(first.chain(second).eq(full));
    }
    for invalid in ["", "third", "first,first", "0"] {
        assert!(partition(1000, Some(invalid)).is_none());
    }
    assert!(partition(1, Some("first")).is_none());
}

#[test]
fn every_pinned_operation_belongs_to_one_partition() {
    for (known, total) in [
        (PIPELINE_KNOWN_ERRORS, 10_000),
        (CURVED_KNOWN_ERRORS, CURVED_CASES),
    ] {
        let mut count = 0;
        for seed in [SEED, 1, 2] {
            let mut combined = Vec::new();
            for half in ["first", "second"] {
                let range = partition(total, Some(half)).unwrap();
                combined.extend(expected(known, seed, &range));
            }
            assert_eq!(combined, expected(known, seed, &(0..total)));
            count += combined.len();
        }
        assert_eq!(count, known.lines().count());
    }
}
