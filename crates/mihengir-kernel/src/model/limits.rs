//! What an evaluation may spend, and how it is told the time and stopped.

use core::fmt;
use core::time::Duration;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The wall time [`Budgets::default`] allows: 30 s.
///
/// MCP clients commonly give up on a tool call after 60 s. Half of that
/// leaves room for the one node that may overrun the budget and for the
/// report, so that the agent gets a diagnostic and not a dropped call.
pub const DEFAULT_TIME_BUDGET: Duration = Duration::from_secs(30);

/// The number of graph nodes [`Budgets::default`] allows: 2¹⁴.
///
/// Placing a tool and combining it takes two nodes, so this is enough for
/// a pattern of about 8,000 holes, far more than a part has that is
/// written by hand or by an agent. It stops a runaway loop in a script
/// before any geometry is computed.
pub const DEFAULT_NODE_BUDGET: usize = 1 << 14;

/// The number of proxy triangles [`Budgets::default`] allows: 2²², about
/// four million.
///
/// Booleans handle about 100,000 proxy triangles per second and core
/// (ADR 0022), so this is what one core does in [`DEFAULT_TIME_BUDGET`].
/// Unlike time, it is known before a boolean starts.
/// [`DEFAULT_MEMORY_BUDGET`] allows 2¹⁸ of them in one batch of nodes.
pub const DEFAULT_TRIANGLE_BUDGET: u64 = 1 << 22;

/// The memory estimate [`Budgets::default`] allows: 1 GiB.
///
/// A WebAssembly page can address 4 GiB at most, and browsers often grant
/// less. A quarter of it leaves room for the cache, the caller's meshes
/// and images, and for what the estimate misses.
pub const DEFAULT_MEMORY_BUDGET: ByteCount = ByteCount::new(1 << 30);

/// The capacity of the cache of [`Evaluator::default`](super::Evaluator):
/// 256 MiB, a quarter of [`DEFAULT_MEMORY_BUDGET`].
///
/// All steps of a plate with 100 drilled holes are estimated at 1.8 MB, so
/// this keeps every step of many builds.
pub const DEFAULT_CACHE_CAPACITY: ByteCount = ByteCount::new(1 << 28);

/// An amount of memory in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteCount(u64);

impl ByteCount {
    /// `bytes` bytes.
    #[must_use]
    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    /// The number of bytes.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ByteCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes", self.0)
    }
}

/// The most an evaluation may spend (plan section 3.11). Passing a budget
/// ends the evaluation with an [`EvalError`](super::EvalError) that carries
/// the measured value and the limit; a budget met exactly is not passed.
///
/// The node, triangle and memory budgets count every node the outputs are
/// built from, whether it is evaluated or comes from the cache. So the same
/// request gives the same answer with a cold and with a warm cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budgets {
    /// The time from the start of the evaluation, by the caller's clock.
    ///
    /// It is checked between nodes, while triangles are counted and while a
    /// boolean tessellates its operands or its result or compares the
    /// triangles of the result. Not interrupted are primitives and, in a
    /// boolean, the comparison of the operands' surfaces, the mesh engine, the
    /// reconstruction, the steps of [`Body::check`](crate::topo::Body::check)
    /// before its tessellation, the integration of volumes, the exact faces
    /// made for classification and the membership test. The nodes finished by
    /// then are in the cache, so a second call gets further.
    pub wall_time: Duration,
    /// The graph nodes the outputs are built from, the outputs included.
    /// Checked before anything is evaluated.
    pub nodes: usize,
    /// The triangles of the proxy meshes of all booleans, as their first
    /// attempt tessellates both operands. Checked for each batch of up to
    /// 16 nodes before its booleans run. Counting an operand ends at three
    /// times this budget or the memory budget, which is then passed.
    /// The same limit holds for each tessellation that checks the result of
    /// a boolean. Retries with refined proxies (ADR 0014) are not counted.
    pub triangles: u64,
    /// The estimated memory of the bodies the evaluation holds and of the
    /// booleans that run at the same time.
    ///
    /// Checked for each batch of up to 16 nodes before it runs, with its
    /// booleans and the bodies it copies, and after it with the bodies it
    /// made. Counting the triangles and checking the result of a boolean are
    /// not part of the estimate, but it limits their triangles.
    ///
    /// An estimate from entity and triangle counts, the same on every
    /// platform and for any number of threads; it does not measure the
    /// allocator. The cache is bounded by its own capacity.
    pub memory: ByteCount,
}

impl Default for Budgets {
    /// [`DEFAULT_TIME_BUDGET`], [`DEFAULT_NODE_BUDGET`],
    /// [`DEFAULT_TRIANGLE_BUDGET`] and [`DEFAULT_MEMORY_BUDGET`].
    fn default() -> Self {
        Self {
            wall_time: DEFAULT_TIME_BUDGET,
            nodes: DEFAULT_NODE_BUDGET,
            triangles: DEFAULT_TRIANGLE_BUDGET,
            memory: DEFAULT_MEMORY_BUDGET,
        }
    }
}

/// The time source of an evaluation.
///
/// The caller always supplies it, because not every platform has one:
/// `std::time::Instant` panics on `wasm32-unknown-unknown`, where the host's
/// clock, such as `performance.now()`, takes its place. Elsewhere use
/// `MonotonicClock`.
pub trait Clock: Sync {
    /// The time since a fixed moment of the clock's choice. It must never
    /// go back. Worker threads call it too.
    fn now(&self) -> Duration;
}

/// The operating system's monotonic clock. It does not exist on
/// `wasm32-unknown-unknown`, which has none.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
#[derive(Clone, Copy, Debug)]
pub struct MonotonicClock(std::time::Instant);

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl MonotonicClock {
    /// A clock that starts at zero now.
    #[must_use]
    #[expect(
        clippy::new_without_default,
        reason = "a default value should not depend on when it is made"
    )]
    pub fn new() -> Self {
        Self(std::time::Instant::now())
    }
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl Clock for MonotonicClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// A switch that stops an evaluation from another thread. Clones share the
/// switch, which cannot be turned back.
///
/// It is checked between nodes, as the time budget is.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A token that is not cancelled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks every evaluation that has this token to stop.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether [`cancel`](Self::cancel) was called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// How to run an evaluation: the clock, the [`Budgets`] and the
/// [`CancelToken`].
#[derive(Clone)]
pub struct EvalOptions<'a> {
    pub(super) clock: &'a dyn Clock,
    pub(super) budgets: Budgets,
    pub(super) cancellation: CancelToken,
}

impl<'a> EvalOptions<'a> {
    /// The default budgets, timed by `clock`, and a token of its own.
    #[must_use]
    pub fn new(clock: &'a dyn Clock) -> Self {
        Self {
            clock,
            budgets: Budgets::default(),
            cancellation: CancelToken::new(),
        }
    }

    /// These options with `budgets`.
    #[must_use]
    pub fn with_budgets(self, budgets: Budgets) -> Self {
        Self { budgets, ..self }
    }

    /// These options with `token`, which the caller keeps a clone of.
    #[must_use]
    pub fn with_cancellation(self, token: CancelToken) -> Self {
        Self {
            cancellation: token,
            ..self
        }
    }
}

impl fmt::Debug for EvalOptions<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EvalOptions")
            .field("budgets", &self.budgets)
            .field("cancellation", &self.cancellation)
            .finish_non_exhaustive()
    }
}
