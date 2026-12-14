//! A loop traced in its face's parameter plane, shared by the validity
//! check and by tessellation.
//!
//! There are no parameter-space curves (ADR 0006): a loop's trace comes from
//! projecting points of its edges onto the face's surface and unwrapping
//! periodic parameters by continuity along the loop.

use crate::geom::{ParametricSurface, Surface};
use crate::tol;

/// A point of a loop traced in its face's parameter plane.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sample {
    /// The parameters (u, v), each in its domain.
    pub(crate) at: [f64; 2],
    /// Whether the surface's u derivative vanishes there, as at the poles of
    /// a sphere or the apex of a cone, so that u is arbitrary.
    pub(crate) singular: bool,
}

impl Sample {
    /// The sample at (`u`, `v`) of `surface`.
    pub(crate) fn on(surface: &Surface, u: f64, v: f64) -> Self {
        let (du, _) = surface.derivatives(u, v);
        Self {
            at: [u, v],
            singular: du.length() <= tol::LINEAR_RESOLUTION,
        }
    }
}

/// A corner of a traced polygon.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Corner {
    /// The unwrapped parameters.
    pub(crate) at: [f64; 2],
    /// The index of the sample the corner comes from. The two corners that
    /// close a trace along a singular line both name the singular sample.
    pub(crate) sample: usize,
}

/// What tracing a loop in the parameter plane gives.
pub(crate) enum Outline {
    /// A closed polygon whose winding is the loop's.
    Polygon(Vec<Corner>),
    /// The loop goes around a periodic direction of the surface, so it bounds
    /// no region of the parameter plane.
    Winds,
    /// The loop passes through two or more singular points, where the trace
    /// may jump by a period that the samples do not determine.
    Undetermined,
}

/// The periods of `surface`'s parameters.
pub(crate) fn periods(surface: &Surface) -> [Option<f64>; 2] {
    [surface.domain_u().period(), surface.domain_v().period()]
}

/// `raw` shifted by whole periods to lie nearest to `previous`, coordinate by
/// coordinate.
pub(crate) fn unwrap(previous: [f64; 2], raw: [f64; 2], periods: [Option<f64>; 2]) -> [f64; 2] {
    [0, 1].map(|i| match periods[i] {
        Some(period) => raw[i] + period * ((previous[i] - raw[i]) / period).round(),
        None => raw[i],
    })
}

/// The loop through `samples` as a polygon in the parameter plane.
///
/// Periodic parameters are unwrapped by continuity from one sample to the
/// next. Without a singular sample, the trace must come back to where it
/// started: a loop that does not bounds no region and winds around the
/// surface. At a single singular sample u is arbitrary, so the trace starts
/// and ends there and closes along the singular line, at the sample's v.
pub(crate) fn outline(samples: &[Sample], periods: [Option<f64>; 2]) -> Outline {
    let singular: Vec<usize> = (0..samples.len())
        .filter(|&i| samples[i].singular)
        .collect();
    match singular[..] {
        [] => {
            let Some(first) = samples.first() else {
                return Outline::Undetermined;
            };
            let mut corners = vec![Corner {
                at: first.at,
                sample: 0,
            }];
            let mut previous = first.at;
            for (index, sample) in samples.iter().enumerate().skip(1) {
                previous = unwrap(previous, sample.at, periods);
                corners.push(Corner {
                    at: previous,
                    sample: index,
                });
            }
            let back = unwrap(previous, first.at, periods);
            let winds = (0..2)
                .any(|i| periods[i].is_some_and(|p| ((back[i] - first.at[i]) / p).round() != 0.0));
            if winds {
                Outline::Winds
            } else {
                Outline::Polygon(corners)
            }
        }
        [pole] => {
            let rest: Vec<usize> = (pole + 1..samples.len()).chain(0..pole).collect();
            let Some(&first) = rest.first() else {
                return Outline::Undetermined;
            };
            let v = samples[pole].at[1];
            let on_line = |at: [f64; 2]| Corner {
                at: unwrap(at, [at[0], v], periods),
                sample: pole,
            };
            let mut previous = samples[first].at;
            let mut corners = vec![
                on_line(previous),
                Corner {
                    at: previous,
                    sample: first,
                },
            ];
            for &index in &rest[1..] {
                previous = unwrap(previous, samples[index].at, periods);
                corners.push(Corner {
                    at: previous,
                    sample: index,
                });
            }
            corners.push(on_line(previous));
            Outline::Polygon(corners)
        }
        _ => Outline::Undetermined,
    }
}

/// The signed area of a closed polygon, positive if it runs
/// counter-clockwise. Coordinates are taken relative to the first vertex.
pub(crate) fn signed_area(points: &[[f64; 2]]) -> f64 {
    let Some(&[x0, y0]) = points.first() else {
        return 0.0;
    };
    let following = points.iter().cycle().skip(1);
    let twice: f64 = points
        .iter()
        .zip(following)
        .map(|(&[xa, ya], &[xb, yb])| (xa - x0) * (yb - y0) - (xb - x0) * (ya - y0))
        .sum();
    twice / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(u: f64, v: f64) -> Sample {
        Sample {
            at: [u, v],
            singular: false,
        }
    }

    #[test]
    fn the_unit_square_has_unit_area() {
        let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert_eq!(signed_area(&square), 1.0);
        let mut clockwise = square;
        clockwise.reverse();
        assert_eq!(signed_area(&clockwise), -1.0);
    }

    #[test]
    fn unwrapping_follows_the_nearest_period() {
        let tau = core::f64::consts::TAU;
        let periods = [Some(tau), None];
        assert_eq!(unwrap([6.0, 1.0], [0.1, 2.0], periods), [0.1 + tau, 2.0]);
        assert_eq!(unwrap([0.1, 1.0], [6.0, 2.0], periods), [6.0 - tau, 2.0]);
        assert_eq!(unwrap([3.0, 1.0], [2.0, 2.0], periods), [2.0, 2.0]);
    }

    #[test]
    fn a_trace_around_the_period_winds() {
        let tau = core::f64::consts::TAU;
        let samples: Vec<Sample> = (0..8)
            .map(|k| sample(f64::from(k) * tau / 8.0, 0.0))
            .collect();
        assert!(matches!(
            outline(&samples, [Some(tau), None]),
            Outline::Winds
        ));
        assert!(matches!(
            outline(&samples, [None, None]),
            Outline::Polygon(_)
        ));
    }

    #[test]
    fn a_trace_through_one_singular_point_closes_along_its_line() {
        let tau = core::f64::consts::TAU;
        // A pointed cone's side: apex at v = 0, base circle at v = 1.
        let mut samples = vec![Sample {
            at: [0.0, 0.0],
            singular: true,
        }];
        samples.extend((0..=4).map(|k| sample(f64::from(k) * tau / 4.0, 1.0)));
        let Outline::Polygon(corners) = outline(&samples, [Some(tau), None]) else {
            panic!("expected a polygon");
        };
        assert_eq!(
            corners.first().map(|c| (c.at, c.sample)),
            Some(([0.0, 0.0], 0))
        );
        assert_eq!(
            corners.last().map(|c| (c.at, c.sample)),
            Some(([tau, 0.0], 0))
        );
        assert_eq!(corners.len(), samples.len() + 1);
    }
}
