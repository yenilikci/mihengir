//! Damped Newton iteration for small nonlinear systems.
//!
//! [`solve`] finds a root of `F: ℝᴺ → ℝᴺ` for a small fixed `N` (curve and
//! surface refinement needs one to three unknowns); [`solve_1d`] is the
//! scalar case. Each step solves `J(x) Δ = −F(x)` by Gaussian elimination
//! with partial pivoting, then halves the step until the Euclidean norm of
//! the residual decreases. The damping keeps the iteration from diverging
//! from a poor start; near a regular root the full step is accepted and
//! convergence is quadratic.
//!
//! The result is converged only when the residual norm is at most the
//! requested tolerance. Every other way the iteration can stop is a
//! [`NewtonFailure`] with a reason, the last iterate and its residual, never
//! a quiet success (plan section 2).

use crate::tol;

/// Stopping rules for [`solve`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NewtonSettings {
    /// Converged when the Euclidean norm of the residual is at most this, in
    /// the residual's units. Take it from [`tol`]; never write a literal.
    pub residual_tolerance: f64,
    /// The most Newton steps to take.
    pub max_iterations: u32,
    /// The most times one step may be halved while looking for a decrease
    /// of the residual.
    pub max_halvings: u32,
}

impl NewtonSettings {
    /// Default iteration budget: 50.
    ///
    /// From a start inside the region of quadratic convergence, Newton
    /// reaches [`tol::NEWTON_CONVERGENCE`] in well under ten steps; the rest
    /// is room for damped steps from a poor start.
    pub const DEFAULT_MAX_ITERATIONS: u32 = 50;

    /// Default halving budget per step: 30.
    ///
    /// A step scaled by 2⁻³⁰ ≈ 1e-9 that still does not reduce the residual
    /// means the Newton direction is no longer a descent direction in
    /// floating point, so further halving is wasted work.
    pub const DEFAULT_MAX_HALVINGS: u32 = 30;

    /// For geometric problems whose residual is a distance in millimetres:
    /// converge at [`tol::NEWTON_CONVERGENCE`] with the default budgets.
    pub const GEOMETRIC: Self = Self {
        residual_tolerance: tol::NEWTON_CONVERGENCE.mm(),
        max_iterations: Self::DEFAULT_MAX_ITERATIONS,
        max_halvings: Self::DEFAULT_MAX_HALVINGS,
    };
}

/// A converged root with its convergence data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NewtonSolution<const N: usize> {
    /// The root.
    pub root: [f64; N],
    /// The Euclidean norm of the residual at the root, at most the
    /// requested tolerance.
    pub residual: f64,
    /// The Newton steps taken.
    pub iterations: u32,
}

/// Why Newton iteration stopped without converging.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
#[non_exhaustive]
pub enum NewtonFailureReason {
    /// The iteration budget ran out before the residual met the tolerance.
    #[error("the iteration budget ran out")]
    BudgetExhausted,
    /// No step length within the halving budget reduced the residual: the
    /// iterate is at a local minimum of the residual norm, or the tolerance
    /// is below what floating point can reach.
    #[error("no step length reduced the residual")]
    NoDescent,
    /// The Jacobian is singular at the iterate, so there is no Newton step.
    #[error("the Jacobian is singular")]
    SingularJacobian,
    /// The function returned NaN or an infinity at the start.
    #[error("the function is not finite at the start")]
    NonFinite,
}

impl NewtonFailureReason {
    /// The stable code of this reason, for diagnostics and documentation.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::BudgetExhausted => "E_NEWTON_BUDGET_EXHAUSTED",
            Self::NoDescent => "E_NEWTON_NO_DESCENT",
            Self::SingularJacobian => "E_NEWTON_SINGULAR_JACOBIAN",
            Self::NonFinite => "E_NEWTON_NON_FINITE",
        }
    }
}

/// A Newton solve that did not converge, with the state it stopped in.
#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
#[error("Newton iteration failed after {iterations} steps: {reason} (residual {residual})")]
pub struct NewtonFailure<const N: usize> {
    /// Why the iteration stopped.
    pub reason: NewtonFailureReason,
    /// The last iterate.
    pub last: [f64; N],
    /// The Euclidean norm of the residual at the last iterate.
    pub residual: f64,
    /// The Newton steps taken.
    pub iterations: u32,
}

impl<const N: usize> NewtonFailure<N> {
    /// The stable code of the failure reason.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.reason.code()
    }
}

/// Finds a root of a system of `N` equations in `N` unknowns by damped
/// Newton iteration from `start`.
///
/// `system(x)` returns `F(x)` and the Jacobian, `J[i][j] = ∂Fᵢ/∂xⱼ`. A trial
/// point where `F` is not finite counts as no decrease, so the step is
/// halved; this lets `F` signal a domain boundary with NaN.
///
/// # Errors
///
/// A [`NewtonFailure`] if the residual does not reach
/// `settings.residual_tolerance`; see [`NewtonFailureReason`].
pub fn solve<const N: usize, F>(
    mut system: F,
    start: [f64; N],
    settings: &NewtonSettings,
) -> Result<NewtonSolution<N>, NewtonFailure<N>>
where
    F: FnMut(&[f64; N]) -> ([f64; N], [[f64; N]; N]),
{
    let mut x = start;
    let (mut value, mut jacobian) = system(&x);
    let mut residual = norm(&value);
    let mut iterations = 0;
    let fail = |reason, last, residual, iterations| NewtonFailure {
        reason,
        last,
        residual,
        iterations,
    };
    if !residual.is_finite() {
        return Err(fail(NewtonFailureReason::NonFinite, x, residual, 0));
    }
    loop {
        if residual <= settings.residual_tolerance {
            return Ok(NewtonSolution {
                root: x,
                residual,
                iterations,
            });
        }
        if iterations == settings.max_iterations {
            return Err(fail(
                NewtonFailureReason::BudgetExhausted,
                x,
                residual,
                iterations,
            ));
        }
        let Some(step) = solve_linear(jacobian, value.map(|v| -v)) else {
            return Err(fail(
                NewtonFailureReason::SingularJacobian,
                x,
                residual,
                iterations,
            ));
        };
        let mut scale = 1.0;
        let mut accepted = None;
        for _ in 0..=settings.max_halvings {
            let trial: [f64; N] = core::array::from_fn(|i| x[i] + scale * step[i]);
            let (trial_value, trial_jacobian) = system(&trial);
            let trial_residual = norm(&trial_value);
            // NaN compares false, so a non-finite trial is rejected too.
            if trial_residual < residual {
                accepted = Some((trial, trial_value, trial_jacobian, trial_residual));
                break;
            }
            scale *= 0.5;
        }
        let Some((next, next_value, next_jacobian, next_residual)) = accepted else {
            return Err(fail(
                NewtonFailureReason::NoDescent,
                x,
                residual,
                iterations,
            ));
        };
        (x, value, jacobian, residual) = (next, next_value, next_jacobian, next_residual);
        iterations += 1;
    }
}

/// Finds a root of the scalar function `f` by damped Newton iteration from
/// `start`. `f(x)` returns `f(x)` and `f′(x)`.
///
/// # Errors
///
/// As for [`solve`].
pub fn solve_1d<F>(
    mut f: F,
    start: f64,
    settings: &NewtonSettings,
) -> Result<NewtonSolution<1>, NewtonFailure<1>>
where
    F: FnMut(f64) -> (f64, f64),
{
    solve(
        |&[x]| {
            let (value, derivative) = f(x);
            ([value], [[derivative]])
        },
        [start],
        settings,
    )
}

/// The Euclidean norm.
fn norm<const N: usize>(v: &[f64; N]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

/// Solves `a x = b` by Gaussian elimination with partial pivoting, or
/// returns `None` if `a` is singular or the solution is not finite.
fn solve_linear<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    for k in 0..N {
        // The first row with the largest pivot, so ties resolve the same
        // way on every platform.
        let pivot_row = (k..N).fold(k, |best, row| {
            if a[row][k].abs() > a[best][k].abs() {
                row
            } else {
                best
            }
        });
        if a[pivot_row][k] == 0.0 {
            return None;
        }
        a.swap(k, pivot_row);
        b.swap(k, pivot_row);
        for row in k + 1..N {
            let factor = a[row][k] / a[k][k];
            for col in k..N {
                a[row][col] -= factor * a[k][col];
            }
            b[row] -= factor * b[k];
        }
    }
    let mut x = [0.0; N];
    for k in (0..N).rev() {
        let tail: f64 = (k + 1..N).map(|col| a[k][col] * x[col]).sum();
        x[k] = (b[k] - tail) / a[k][k];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

#[cfg(test)]
mod tests {
    use core::f64::consts::SQRT_2;

    use super::*;

    const SETTINGS: NewtonSettings = NewtonSettings::GEOMETRIC;

    #[test]
    fn square_root_of_two() -> Result<(), NewtonFailure<1>> {
        let solution = solve_1d(|x| (x * x - 2.0, 2.0 * x), 1.0, &SETTINGS)?;
        assert!((solution.root[0] - SQRT_2).abs() <= SETTINGS.residual_tolerance);
        assert!(solution.residual <= SETTINGS.residual_tolerance);
        assert!(
            solution.iterations <= 6,
            "took {} steps",
            solution.iterations
        );
        Ok(())
    }

    #[test]
    fn damping_rescues_a_start_where_plain_newton_diverges() -> Result<(), NewtonFailure<1>> {
        // Undamped Newton on atan diverges from any start beyond about 1.39.
        let solution = solve_1d(|x| (libm::atan(x), 1.0 / (1.0 + x * x)), 10.0, &SETTINGS)?;
        assert!(solution.root[0].abs() <= SETTINGS.residual_tolerance);
        Ok(())
    }

    #[test]
    fn circle_meets_diagonal() -> Result<(), NewtonFailure<2>> {
        // x² + y² = 4 and x = y meet at (√2, √2).
        let solution = solve(
            |&[x, y]| {
                (
                    [x * x + y * y - 4.0, x - y],
                    [[2.0 * x, 2.0 * y], [1.0, -1.0]],
                )
            },
            [1.0, 0.5],
            &SETTINGS,
        )?;
        let [x, y] = solution.root;
        assert!((x - SQRT_2).abs() <= SETTINGS.residual_tolerance);
        assert!((y - SQRT_2).abs() <= SETTINGS.residual_tolerance);
        Ok(())
    }

    #[test]
    fn a_root_at_the_start_takes_no_steps() -> Result<(), NewtonFailure<1>> {
        let solution = solve_1d(|x| (x - 3.0, 1.0), 3.0, &SETTINGS)?;
        assert_eq!(solution.iterations, 0);
        assert_eq!(solution.root, [3.0]);
        Ok(())
    }

    #[test]
    fn running_out_of_budget_is_a_failure() {
        let settings = NewtonSettings {
            max_iterations: 2,
            ..SETTINGS
        };
        let failure = solve_1d(|x| (x * x - 2.0, 2.0 * x), 100.0, &settings).err();
        assert_eq!(
            failure.map(|f| (f.reason, f.iterations)),
            Some((NewtonFailureReason::BudgetExhausted, 2))
        );
    }

    #[test]
    fn a_singular_jacobian_is_a_failure() {
        let failure = solve_1d(|x| (x * x + 1.0, 2.0 * x), 0.0, &SETTINGS).err();
        assert_eq!(
            failure.map(|f| f.reason),
            Some(NewtonFailureReason::SingularJacobian)
        );
    }

    #[test]
    fn a_function_without_a_root_fails_without_descent() {
        // x² + 1 has no real root. Near its minimum the Newton step
        // overshoots by so much that no halving within budget helps.
        let failure = solve_1d(|x| (x * x + 1.0, 2.0 * x), 1.0e-6, &SETTINGS).err();
        let failure = failure.map(|f| (f.reason, f.last, f.iterations));
        assert_eq!(failure, Some((NewtonFailureReason::NoDescent, [1.0e-6], 0)));
    }

    #[test]
    fn a_non_finite_start_is_a_failure() {
        let failure = solve_1d(|x| (x.sqrt(), 0.5 / x.sqrt()), -1.0, &SETTINGS).err();
        assert_eq!(
            failure.map(|f| f.reason),
            Some(NewtonFailureReason::NonFinite)
        );
    }

    #[test]
    fn non_finite_trial_points_are_halved_away() -> Result<(), NewtonFailure<1>> {
        // sqrt(x) − 1 is NaN for x < 0; the full step from 9 lands at −3.
        let solution = solve_1d(|x| (x.sqrt() - 1.0, 0.5 / x.sqrt()), 9.0, &SETTINGS)?;
        assert!((solution.root[0] - 1.0).abs() <= SETTINGS.residual_tolerance);
        Ok(())
    }

    #[test]
    fn error_codes_are_stable() {
        let codes = [
            NewtonFailureReason::BudgetExhausted,
            NewtonFailureReason::NoDescent,
            NewtonFailureReason::SingularJacobian,
            NewtonFailureReason::NonFinite,
        ]
        .map(NewtonFailureReason::code);
        assert_eq!(
            codes,
            [
                "E_NEWTON_BUDGET_EXHAUSTED",
                "E_NEWTON_NO_DESCENT",
                "E_NEWTON_SINGULAR_JACOBIAN",
                "E_NEWTON_NON_FINITE",
            ]
        );
    }

    #[test]
    fn linear_solve_pivots_and_detects_singularity() {
        // A zero leading entry needs a row swap.
        assert_eq!(
            solve_linear([[0.0, 1.0], [2.0, 0.0]], [3.0, 4.0]),
            Some([2.0, 3.0])
        );
        assert_eq!(solve_linear([[1.0, 2.0], [2.0, 4.0]], [1.0, 2.0]), None);
    }
}
