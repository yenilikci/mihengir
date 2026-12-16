//! The bounds an evaluation puts on work inside one of its nodes (ADR 0022).

use core::convert::Infallible;

use crate::boolean::{BooleanError, Defect, Rejection};
use crate::mesh::{
    DEFAULT_TRIANGLE_BUDGET, Tessellation, TessellationError, TessellationSettings,
    tessellate_while,
};
use crate::ops::PrimitiveError;
use crate::profile::ProfileError;
use crate::props::PropsError;
use crate::topo::pieces::{Cuts, Loops, Trace};
use crate::topo::{Body, TopoError};

/// How far work may go: how many triangles one tessellation may have, and
/// a question asked again and again whether to go on.
pub(crate) struct Work<'a, E> {
    /// The triangles of one tessellation, in the sense of
    /// [`TessellationSettings::with_triangle_budget`].
    pub limit: u32,
    /// The error that ends the work where a tessellation passes the limit;
    /// without one, that is a failure like any other.
    pub past_limit: Option<&'a (dyn Fn() -> E + 'a)>,
    /// Whether to go on.
    pub check: &'a dyn Fn() -> Result<(), E>,
}

impl Work<'static, Infallible> {
    /// Work that nothing ends from outside.
    pub const UNBOUNDED: Self = Self {
        limit: DEFAULT_TRIANGLE_BUDGET,
        past_limit: None,
        check: &|| Ok(()),
    };
}

impl<E> Work<'_, E> {
    /// The bounds on making the proxies of a boolean, whose triangles were
    /// counted against the budgets beforehand: only the question whether to
    /// go on.
    pub const fn for_proxies(&self) -> Self {
        Self {
            limit: DEFAULT_TRIANGLE_BUDGET,
            past_limit: None,
            check: self.check,
        }
    }

    /// Asks whether to go on.
    pub fn check<T>(&self) -> Result<(), Halt<T, E>> {
        (self.check)().map_err(Halt::Stopped)
    }

    /// [`tessellate`](crate::mesh::tessellate) within these bounds.
    pub fn tessellate(
        &self,
        body: &Body,
        settings: &TessellationSettings,
    ) -> Result<Tessellation, Halt<TessellationError, E>> {
        let settings = settings.with_triangle_budget(self.limit);
        tessellate_while(body, &settings, &|| self.check()).map_err(|halt| self.limited(halt))
    }

    /// Cuts the edges of a face for the validity check, as
    /// [`Loops::separate`] does, within these bounds.
    pub fn separate(
        &self,
        loops: &Loops<'_>,
        cuts: &mut Cuts,
    ) -> Result<Vec<Trace>, Halt<TessellationError, E>> {
        loops
            .separate(cuts, false, self.limit, &|| self.check())
            .map(|(traces, _)| traces)
            .map_err(|halt| self.limited(halt))
    }

    /// `halt`, from outside if it passed the limit and that ends the work.
    fn limited(&self, halt: Halt<TessellationError, E>) -> Halt<TessellationError, E> {
        match (halt, self.past_limit) {
            (Halt::Failed(TessellationError::TriangleBudgetExceeded { .. }), Some(past_limit)) => {
                Halt::Stopped(past_limit())
            }
            (halt, _) => halt,
        }
    }
}

/// Why work ended without a result.
pub(crate) enum Halt<T, E> {
    /// By itself.
    Failed(T),
    /// From outside: it says nothing about what was worked on.
    Stopped(E),
}

impl<T, E> Halt<T, E> {
    /// The same end, with the failure as `f` makes it.
    pub fn map_failed<U>(self, f: impl FnOnce(T) -> U) -> Halt<U, E> {
        match self {
            Self::Failed(error) => Halt::Failed(f(error)),
            Self::Stopped(error) => Halt::Stopped(error),
        }
    }
}

impl<T> Halt<T, Infallible> {
    /// The failure of work that nothing ends from outside.
    pub fn into_failed(self) -> T {
        match self {
            Self::Failed(error) => error,
            Self::Stopped(never) => match never {},
        }
    }
}

macro_rules! from_failure {
    ($($error:ty),*) => {$(
        impl<E> From<$error> for Halt<$error, E> {
            fn from(error: $error) -> Self {
                Self::Failed(error)
            }
        }
    )*};
}
from_failure!(
    TessellationError,
    TopoError,
    Defect,
    Rejection,
    BooleanError,
    PropsError,
    PrimitiveError,
    ProfileError
);
