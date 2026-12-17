//! The ruled solid through several [`Profile`]s at different heights.

use super::primitives::{PrimitiveError, ROLE_BOTTOM, ROLE_TOP};
use super::revolve::surface as turned;
use super::spans::{Side, Span, Station, build, sense_of};
use crate::geom::{GeomError, ParametricSurface, Plane, Sense, Surface};
use crate::math::{Frame, Length, Point3, RigidTransform, UnitVector3, Vector3};
use crate::profile::{Point2, Profile, ProfileCurve, ProfileEdge};
use crate::tol;
use crate::topo::{Body, FeatureId};
use crate::work::{Halt, Work};

/// The solid through `sections`, profiles that each lie at a height z, as they
/// are drawn in x and y. Between two neighbours every point of one is joined to
/// the matching point of the other by a straight line.
///
/// Two sections match if they have the same loops, and in each the same edges
/// by their [index](ProfileEdge::index), in the same order. Every face is exact:
/// two lines must run in the same direction and give a plane; two arcs must have
/// the same centre in x and y, the same angles and the same turn, and give a
/// cylinder or a cone.
///
/// The faces are `bottom`, `top`, and `side[i]` for the edges of index *i*. The
/// ordinal of a side is the number of the section below it, counted from zero.
/// Neighbouring sides on one surface are one face with the lower ordinal.
///
/// # Errors
///
/// - [`PrimitiveError::TooFewSections`] for fewer than two sections.
/// - [`PrimitiveError::SectionOrder`] unless the heights increase.
/// - [`PrimitiveError::InvalidDimension`] for a height further from zero than
///   [`tol::MAX_MODEL_EXTENT`].
/// - [`PrimitiveError::SectionsDiffer`] if two sections have different loops or
///   edges.
/// - [`PrimitiveError::UnmatchedSides`] for two edges that no surface of the
///   kernel joins.
/// - [`PrimitiveError::Topology`] if the body does not pass [`Body::check`], as
///   where the walls cross between two sections.
pub fn loft(feature: FeatureId, sections: &[(Length, Profile)]) -> Result<Body, PrimitiveError> {
    loft_within(feature, sections, &Work::UNBOUNDED).map_err(Halt::into_failed)
}

/// [`loft`] within `work`, which is asked once for each section and face and
/// then as [`Body::check`] goes on.
pub(crate) fn loft_within<E>(
    feature: FeatureId,
    sections: &[(Length, Profile)],
    work: &Work<'_, E>,
) -> Result<Body, Halt<PrimitiveError, E>> {
    if sections.len() < 2 {
        return Err(Halt::Failed(PrimitiveError::TooFewSections {
            sections: sections.len(),
        }));
    }
    let mut stations: Vec<Station> = Vec::with_capacity(sections.len());
    let mut spans = Vec::with_capacity(sections.len() - 1);
    for (section, (height, profile)) in sections.iter().enumerate() {
        work.check()?;
        if !height.mm().is_finite() || height.abs() > tol::MAX_MODEL_EXTENT {
            return Err(Halt::Failed(PrimitiveError::InvalidDimension {
                name: "height",
                value: *height,
            }));
        }
        let origin = Point3::from_mm(0.0, 0.0, height.mm());
        let frame =
            Frame::new(origin, UnitVector3::Z, UnitVector3::X).map_err(PrimitiveError::from)?;
        let loops = match stations.first() {
            None => profile
                .loops()
                .iter()
                .map(|one| one.edges().to_vec())
                .collect(),
            Some(first) => {
                matched(&first.loops, profile).ok_or_else(|| PrimitiveError::SectionsDiffer {
                    section,
                    found: described(profile),
                    expected: described(&sections[0].1),
                })?
            }
        };
        let station = Station { frame, loops };
        if let Some(below) = stations.last() {
            let heights = [sections[section - 1].0, *height];
            let gap = heights[1] - heights[0];
            if gap <= tol::LINEAR_RESOLUTION {
                return Err(Halt::Failed(PrimitiveError::SectionOrder {
                    section,
                    height: heights[1],
                    below: heights[0],
                }));
            }
            spans.push(Span {
                number: u32::try_from(section - 1).unwrap_or(u32::MAX),
                flat: u32::try_from(section - 1).unwrap_or(u32::MAX),
                sides: sides(&below.loops, &station.loops, heights, section - 1)?,
            });
        }
        stations.push(station);
    }
    build(feature, &stations, &spans, [ROLE_BOTTOM, ROLE_TOP], work)
}

/// The loops of `profile`, each beginning with the edge that has the index of
/// the first one in `first`, if it has the same loops and edges.
fn matched(first: &[Vec<ProfileEdge>], profile: &Profile) -> Option<Vec<Vec<ProfileEdge>>> {
    if first.len() != profile.loops().len() {
        return None;
    }
    first
        .iter()
        .zip(profile.loops())
        .map(|(model, boundary)| {
            let mut edges = boundary.edges().to_vec();
            let begin = edges
                .iter()
                .position(|edge| edge.index() == model[0].index())?;
            edges.rotate_left(begin);
            let indices = |edges: &[ProfileEdge]| -> Vec<u32> {
                edges.iter().map(ProfileEdge::index).collect()
            };
            (indices(model) == indices(&edges)).then_some(edges)
        })
        .collect()
}

/// The indices of the sides of each loop, such as `[0, 2, 4, 6] and [8]`.
fn described(profile: &Profile) -> String {
    let loops: Vec<String> = profile
        .loops()
        .iter()
        .map(|one| {
            let indices: Vec<u32> = one.edges().iter().map(ProfileEdge::index).collect();
            format!("{indices:?}")
        })
        .collect();
    format!("sides {}", loops.join(" and "))
}

/// The faces between two sections that match.
fn sides(
    below: &[Vec<ProfileEdge>],
    above: &[Vec<ProfileEdge>],
    heights: [Length; 2],
    section: usize,
) -> Result<Vec<Vec<Side>>, PrimitiveError> {
    let side = |(a, b): (&ProfileEdge, &ProfileEdge)| {
        ruled(a, b, heights)?.map_err(|problem| PrimitiveError::UnmatchedSides {
            index: a.index(),
            section,
            problem,
        })
    };
    below
        .iter()
        .zip(above)
        .map(|(a, b)| a.iter().zip(b).map(side).collect())
        .collect()
}

/// The face between two edges, or why the kernel has none.
fn ruled(
    a: &ProfileEdge,
    b: &ProfileEdge,
    heights: [Length; 2],
) -> Result<Result<Side, &'static str>, PrimitiveError> {
    let straight = |surface, sense| Side {
        surface,
        sense,
        bend: None,
    };
    let [low, high] = heights.map(Length::mm);
    match (*a.curve(), *b.curve()) {
        (ProfileCurve::Line, ProfileCurve::Line) => {
            let at = |p: Point2, z: f64| Point3::from_mm(p.x.mm(), p.y.mm(), z);
            let (a, b) = (
                [at(a.start(), low), at(a.end(), low)],
                [at(b.start(), high), at(b.end(), high)],
            );
            let [first, second] = [a[1] - a[0], b[1] - b[0]].map(Vector3::to_mm_dvec3);
            let longer = if second.length() > first.length() {
                second
            } else {
                first
            };
            let along = UnitVector3::new(Vector3::from_mm_dvec3(longer))?;
            let middle = |[p, q]: [Point3; 2]| p.to_mm_dvec3().midpoint(q.to_mm_dvec3());
            let up = (middle(b) - middle(a)).normalize();
            // Out of the material, which is on the left of the lines.
            let out = along.to_dvec3().cross(up).normalize();
            let off = |p: &Point3| (p.to_mm_dvec3() - middle(a)).dot(out).abs();
            if first.dot(second) <= 0.0
                || a.iter()
                    .chain(&b)
                    .any(|p| off(p) > tol::LINEAR_RESOLUTION.mm())
            {
                return Ok(Err("the two lines do not run in the same direction"));
            }
            let frame = Frame::new(
                Point3::from_mm_dvec3(middle(a)),
                UnitVector3::new(Vector3::from_mm_dvec3(out))?,
                along,
            )?;
            Ok(Ok(straight(Surface::Plane(Plane::new(frame)), Sense::Same)))
        }
        (
            ProfileCurve::Arc {
                centre,
                radius,
                turn,
                sweep,
                ..
            },
            ProfileCurve::Arc {
                centre: other_centre,
                radius: other_radius,
                turn: other_turn,
                sweep: other_sweep,
                ..
            },
        ) => {
            let apart = |p: Point2, q: Point2| libm::hypot((p.x - q.x).mm(), (p.y - q.y).mm());
            if apart(centre, other_centre) > tol::LINEAR_RESOLUTION.mm() {
                return Ok(Err("the two arcs have different centres"));
            }
            // Where a point of the first arc belongs on the second.
            let scale = other_radius.mm() / radius.mm();
            let image = |p: Point2| Point2 {
                x: other_centre.x + (p.x - centre.x) * scale,
                y: other_centre.y + (p.y - centre.y) * scale,
            };
            let full = core::f64::consts::TAU;
            let whole = sweep.radians() >= full && other_sweep.radians() >= full;
            let same_angles = whole
                || apart(image(a.start()), b.start()) <= tol::LINEAR_RESOLUTION.mm()
                    && apart(image(a.end()), b.end()) <= tol::LINEAR_RESOLUTION.mm()
                    && (sweep.radians() - other_sweep.radians()).abs() < core::f64::consts::PI;
            if turn != other_turn || !same_angles {
                return Ok(Err("the two arcs do not cover the same angles"));
            }
            let (surface, sense) = match turned(
                [radius.mm(), low],
                [other_radius.mm(), high],
                &ProfileCurve::Line,
            ) {
                Err(PrimitiveError::Geometry(GeomError::InvalidHalfAngle { .. })) => {
                    return Ok(Err(
                        "the cone between the two arcs is almost, but not quite, upright or flat",
                    ));
                }
                other => other?,
            };
            let centre = RigidTransform::translation(Vector3::from_mm(
                f64::midpoint(centre.x.mm(), other_centre.x.mm()),
                f64::midpoint(centre.y.mm(), other_centre.y.mm()),
                0.0,
            ));
            Ok(Ok(straight(
                surface.transformed(centre),
                sense.then(sense_of(turn)),
            )))
        }
        _ => Ok(Err("one is a line and the other an arc")),
    }
}
