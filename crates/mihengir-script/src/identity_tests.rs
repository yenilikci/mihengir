//! Resolve saved faces and edges against independently known geometry after edits.

use std::sync::Arc;

use mihengir_kernel::geom::{Curve, Sense, Surface};
use mihengir_kernel::model::{Evaluator, Graph};
use mihengir_kernel::topo::{Body, EdgeId, EdgeResolutionError, FaceId, FaceResolutionError};

use crate::evaluate;
use crate::tests::options;

fn build(cache: &mut Evaluator, source: &str) -> Arc<Body> {
    let result = evaluate("part.star", source, &options(), cache);
    assert_eq!(result.diagnostics, [], "{source}");
    result.parts[0].built.as_ref().unwrap().body.clone()
}

fn fresh(source: &str) -> Arc<Body> {
    build(&mut Evaluator::default(), source)
}

// Position along one coordinate and corresponding outward normal component.
fn plane(body: &Body, id: FaceId, axis: usize) -> Option<(f64, f64)> {
    let face = body.face(id).unwrap();
    let Surface::Plane(p) = body.surfaces().get(face.surface()).unwrap() else {
        return None;
    };
    let sign = if face.sense() == Sense::Same { 1. } else { -1. };
    let frame = p.frame();
    let normal = sign * frame.z_axis().to_dvec3()[axis];
    (normal.abs() > 0.).then_some((frame.origin().to_mm_dvec3()[axis], normal))
}

fn at(body: &Body, axis: usize, target: (f64, f64)) -> FaceId {
    let mut faces = body
        .faces()
        .map(|(id, _)| id)
        .filter(|&id| plane(body, id, axis) == Some(target));
    let only = faces.next().unwrap();
    assert!(faces.next().is_none());
    only
}

#[test]
fn mirrored_faces_follow_their_placement() {
    let script = |offset: i32, sum: &str| {
        format!(
            "s = box(2, 4, 6).move(x={offset}, y=9)\na = s.mirror('x')\nb = s.mirror('y')\npart('pair', {sum})"
        )
    };
    let mut cache = Evaluator::default();
    let original = build(&mut cache, &script(5, "a + b"));
    for (offset, sum) in [(5, "b + a"), (-5, "a + b"), (-5, "b + a")] {
        let source = script(offset, sum);
        let edited = build(&mut cache, &source);
        let cached = build(&mut cache, &source);
        assert!(Arc::ptr_eq(&edited, &cached));
        for body in [edited, cached, fresh(&source)] {
            for side in [-1., 1.] {
                // The +X face lies one millimetre beyond the centre before reflection.
                let id = at(&original, 0, (side * 6., side));
                let saved = original.face_handle(id).unwrap();
                let actual = body.resolve_face(&saved).unwrap();
                assert_eq!(
                    plane(&body, actual, 0),
                    Some((side * (f64::from(offset) + 1.), side)),
                    "{offset} {sum}"
                );
            }
        }
    }
}

fn corner(body: &Body, id: FaceId) -> [f64; 3] {
    let boundary = body.boundary(body.face(id).unwrap().loops()[0]).unwrap();
    boundary
        .coedges()
        .iter()
        .map(|&c| {
            let edge = body.edge(body.coedge(c).unwrap().edge()).unwrap();
            body.vertex(edge.start()).unwrap().point().to_mm_dvec3()
        })
        .reduce(glam::DVec3::min)
        .unwrap()
        .to_array()
}

#[test]
fn nested_members_keep_both_indices_and_the_placement_site() {
    let grid = |n, step| {
        fresh(&format!(
            "part('grid',box(2,2,2).linear_pattern({n},x={step}).linear_pattern(2,y=5))"
        ))
    };
    let small = grid(2, 5);
    let large = grid(3, 7);
    for (id, _) in small.faces() {
        let found = large.resolve_face(&small.face_handle(id).unwrap()).unwrap();
        let mut want = corner(&small, id);
        if want[0] > 1. {
            want[0] += 2.;
        }
        assert_eq!(corner(&large, found), want);
    }
    for (id, _) in small.edges() {
        let saved = small.edge_handle(id).unwrap();
        let found = large.resolve_edge(&saved).unwrap();
        let want = endpoints(&small, id).map(|mut p| {
            if p.x > 1. {
                p.x += 2.;
            }
            p
        });
        assert_eq!(endpoints(&large, found), want);
    }
    let (lost_edge, _) = large
        .edges()
        .find(|(id, _)| endpoints(&large, *id)[0].x > 10.)
        .unwrap();
    assert_eq!(
        small.resolve_edge(&large.edge_handle(lost_edge).unwrap()),
        Err(EdgeResolutionError::Face(FaceResolutionError::Missing))
    );
    let (removed, _) = large
        .faces()
        .find(|&(id, _)| plane(&large, id, 0) == Some((15., 1.)))
        .unwrap();
    let lost = large.face_handle(removed).unwrap();
    assert_eq!(small.resolve_face(&lost), Err(FaceResolutionError::Missing));
}

#[test]
fn adjacent_faces_distinguish_the_two_sides_of_a_cut() {
    let part = |cut: &str| {
        fresh(&format!(
            "s=box(12,4,2)\nt=box(2,8,4).move(x=2)\npart('plate',{cut})"
        ))
    };
    let uncut = part("s");
    let top = uncut.face_handle(at(&uncut, 2, (1., 1.))).unwrap();
    let split = part("s-t");
    let Err(FaceResolutionError::Ambiguous { candidates }) = split.resolve_face(&top) else {
        panic!("split top must not select a side")
    };
    assert_eq!(candidates.len(), 2);
    let (id, _) = uncut
        .edges()
        .find(|(id, _)| endpoints(&uncut, *id) == [-2., 2.].map(|y| glam::DVec3::new(-6., y, 1.)))
        .unwrap();
    let saved = uncut.edge_handle(id).unwrap();
    assert_eq!(
        split.resolve_edge(&saved),
        Err(EdgeResolutionError::Face(FaceResolutionError::Ambiguous {
            candidates: candidates.clone()
        }))
    );
    let edited = fresh("s=box(12,4,2)\nt=box(2,8,4).move(x=-2)\npart('plate',s-t)");
    for id in candidates {
        let side = split.face_handle(id).unwrap();
        let found = edited.resolve_face(&side).unwrap();
        assert_eq!(plane(&edited, found, 2), Some((1., 1.)));
        assert_eq!(
            corner(&edited, found)[0],
            if corner(&split, id)[0] < 0. { -6. } else { -1. }
        );
        assert_eq!(uncut.resolve_face(&side), Err(FaceResolutionError::Missing));
    }
}

#[test]
fn a_merged_face_remembers_both_contributors() {
    let model = |expr| {
        fresh(&format!(
            "a=box(4,4,2)\nb=box(4,4,2).move(x=4)\npart('plate',{expr})"
        ))
    };
    let merged = model("b+a");
    for part in ["a", "b"] {
        let body = model(part);
        let top = body.face_handle(at(&body, 2, (1., 1.))).unwrap();
        assert_eq!(merged.resolve_face(&top), Ok(at(&merged, 2, (1., 1.))));
    }
}

#[test]
fn a_growing_overlapping_row_never_rebinds_a_cylinder_side() {
    let row = |n| {
        fresh(&format!(
            "part('row',cylinder(3,2).linear_pattern({n},x=3))"
        ))
    };
    let first = row(4);
    let next = row(5);
    let centre = |body: &Body, id| {
        let face = body.face(id).unwrap();
        match body.surfaces().get(face.surface()).unwrap() {
            Surface::Cylinder(c) => Some(c.frame().origin().to_mm_dvec3().x),
            _ => None,
        }
    };
    let mut checked = 0;
    for (id, _) in first.faces() {
        if let Some(x) = centre(&first, id) {
            checked += 1;
            let saved = first.face_handle(id);
            let body = if saved.is_ok() { &next } else { &first };
            match saved.and_then(|h| next.resolve_face(&h)) {
                Ok(found) => assert_eq!(centre(&next, found), Some(x)),
                Err(FaceResolutionError::Ambiguous { candidates }) => {
                    assert!(candidates.len() > 1);
                    assert!(candidates.iter().all(|&c| centre(body, c) == Some(x)));
                }
                Err(FaceResolutionError::Missing) => panic!("missing cylinder at {x}"),
            }
        }
    }
    assert!(checked >= 4);
}

#[test]
fn placement_identity_survives_graph_io() {
    let script = "s=box(2,2,2)\npart('pair',s.move(x=4)+s.move(x=-4))";
    let result = crate::tests::run(script);
    assert_eq!(result.diagnostics, []);
    let json = serde_json::to_string(&result.graph).unwrap();
    assert_eq!(Graph::from_json(&json).unwrap(), result.graph);
}

#[test]
fn equal_matrices_at_different_sites_do_not_alias_in_the_cache() {
    let script =
        |result| format!("s=box(2,2,2)\na=s.move(x=4)\nb=s.move(x=4)\npart('one',{result})");
    let mut cache = Evaluator::default();
    let a = build(&mut cache, &script("a"));
    let b = build(&mut cache, &script("b"));
    let handle = a.face_handle(at(&a, 0, (5., 1.))).unwrap();
    assert_eq!(b.resolve_face(&handle), Err(FaceResolutionError::Missing));
}

#[test]
fn merged_top_loses_a_contributor_when_its_region_is_cut_away() {
    let part = |x, y| {
        fresh(&format!(
            "a=box(4,4,2)\nb=box(4,4,2).move(x={x})\nc=box(6,8,6).move(x={y})\npart('p',(a+b)-c)"
        ))
    };
    let old = part(8, -10);
    let new = part(4, 0);
    let remaining = at(&new, 2, (1., 1.));
    assert_eq!(corner(&new, remaining), [3., -2., 1.]);
    check_top_sources(&old, &new, |x| x < 0.);
}

fn check_top_sources(old: &Body, new: &Body, removed: impl Fn(f64) -> bool) {
    let remaining = at(new, 2, (1., 1.));
    let mut outcomes = Vec::new();
    for (id, _) in old
        .faces()
        .filter(|&(id, _)| plane(old, id, 2) == Some((1., 1.)))
    {
        let saved = old.face_handle(id).unwrap();
        let gone = removed(corner(old, id)[0]);
        let want = if gone {
            Err(FaceResolutionError::Missing)
        } else {
            Ok(remaining)
        };
        assert_eq!(new.resolve_face(&saved), want);
        outcomes.push(gone);
    }
    outcomes.sort_unstable();
    assert_eq!(outcomes, [false, true]);
}

#[test]
fn coincident_boxes_keep_both_sources_in_either_order() {
    let part = |expr| fresh(&format!("a=box(4,4,2)\nb=box(4,4,2)\npart('p',{expr})"));
    let forward = part("a+b");
    let reverse = part("b+a");
    for original in [part("a"), part("b"), forward.clone(), reverse.clone()] {
        let saved = original.face_handle(at(&original, 2, (1., 1.))).unwrap();
        for edited in [&forward, &reverse] {
            assert_eq!(edited.resolve_face(&saved), Ok(at(edited, 2, (1., 1.))));
        }
    }
}

#[test]
fn a_hole_removes_the_inner_source_after_mirroring_and_moving() {
    let make = |x, y| {
        fresh(&format!(
            "a=box(2,2,2)\nb=box(10,10,2).move(x={x})\nc=box(4,4,6).move(x={y})\npart('p',(a+b).mirror('x').move(x=8)-c)"
        ))
    };
    let old = make(20, 20);
    let new = make(0, 8);
    check_top_sources(&old, &new, |x| x > 0.);
}

#[test]
fn a_round_cut_cannot_transfer_a_removed_source_to_its_neighbour() {
    let make = |x, y| {
        fresh(&format!(
            "a=box(2,2,2)\nb=box(10,10,2).move(x={x})\nc=cylinder(6,4).move(x={y})\npart('p',(a+b)-c)"
        ))
    };
    let old = make(20, -10);
    let new = make(0, 0);
    check_top_sources(&old, &new, |x| x < 0.);
}

fn cylinder_sides(body: &Body) -> impl Iterator<Item = (FaceId, f64)> + '_ {
    body.faces().filter_map(|(id, face)| {
        let Surface::Cylinder(_) = body.surfaces().get(face.surface()).unwrap() else {
            return None;
        };
        // Coaxial walls can share the same surface frame.
        Some((id, corner(body, id)[2]))
    })
}

#[test]
fn a_cut_after_joining_cylinders_keeps_only_the_surviving_wall() {
    let make = |x, y| {
        fresh(&format!(
            "a=cylinder(3,2)\nb=cylinder(3,2).move(z={x})\nc=box(10,10,6).move(z={y})\npart('p',(a+b)-c)"
        ))
    };
    let old = make(8, -10);
    let new = make(3, -1);
    let [(wall, _)] = cylinder_sides(&new).collect::<Vec<_>>()[..] else {
        panic!("expected one surviving wall")
    };
    let mut outcomes = Vec::new();
    for (id, z) in cylinder_sides(&old) {
        let saved = old.face_handle(id).unwrap();
        assert!([-1.5, 6.5].contains(&z));
        let gone = z < 0.;
        let want = if gone {
            Err(FaceResolutionError::Missing)
        } else {
            Ok(wall)
        };
        assert_eq!(new.resolve_face(&saved), want);
        outcomes.push(gone);
    }
    outcomes.sort_unstable();
    assert_eq!(outcomes, [false, true]);
}

#[test]
fn coincident_cylinders_keep_both_wall_sources_in_either_order() {
    let part = |expr| {
        fresh(&format!(
            "a=cylinder(3,2)\nb=cylinder(3,2)\npart('p',{expr})"
        ))
    };
    let wall = |body: &Body| cylinder_sides(body).next().unwrap().0;
    let forward = part("a+b");
    let reverse = part("b+a");
    for original in [part("a"), part("b"), forward.clone(), reverse.clone()] {
        let saved = original.face_handle(wall(&original)).unwrap();
        for edited in [&forward, &reverse] {
            assert_eq!(edited.resolve_face(&saved), Ok(wall(edited)));
        }
    }
}

#[test]
fn repeated_self_union_adds_constant_cache_cost() {
    use std::fmt::Write;
    let mut code = String::from("a=box(4,4,2)\nb=box(4,4,2)\nu0=a+b\n");
    let mut cache = Evaluator::default();
    let mut first = None;
    for i in 0..=20 {
        let before = cache.cached_bytes().get();
        let body = build(&mut cache, &format!("{code}part('p',u{i})"));
        assert_eq!(body.faces().count(), 6);
        if i > 0 {
            let cost = cache.cached_bytes().get() - before;
            assert_eq!(cost, *first.get_or_insert(cost), "union {i}");
        }
        writeln!(code, "u{}=u{i}+u{i}", i + 1).unwrap();
    }
}

#[test]
fn narrow_split_keeps_both_sides_with_a_disjoint_cylinder() {
    let make = |x: f64| {
        fresh(&format!(
            "a=box(10,10,2)\nb=box(10,10,2)\nc=cylinder(4,2).move(x=20)\nd=box(1,20,6).move(x={x})\npart('p',((a+b)+c)-d)"
        ))
    };
    let old = make(12.);
    let top = old.face_handle(at(&old, 2, (1., 1.))).unwrap();
    let split = make(4.4);
    let edited = make(-4.4);
    let Err(FaceResolutionError::Ambiguous { candidates }) = split.resolve_face(&top) else {
        panic!("both pieces must retain the original top")
    };
    assert_eq!(candidates.len(), 2);
    for id in candidates {
        let saved = split.face_handle(id).unwrap();
        let found = edited.resolve_face(&saved).unwrap();
        assert_eq!(plane(&edited, found, 2), Some((1., 1.)));
        assert_eq!(corner(&split, id)[0] < -4., corner(&edited, found)[0] < -4.);
    }
}

#[test]
fn a_missing_sample_on_a_split_ring_cannot_prove_uniqueness() {
    let make = |x: f64| {
        fresh(&format!(
            "a=box(10,10,2)\nb=box(10,10,2)\nc=cylinder(4,1)\nd=box(1,20,6).move(x={x})\npart('p',((a+b)-c)-d)"
        ))
    };
    let old = make(12.);
    let top = old.face_handle(at(&old, 2, (1., 1.))).unwrap();
    let split = make(4.49);
    assert!(matches!(
        split.resolve_face(&top),
        Err(FaceResolutionError::Ambiguous { .. })
    ));
}

fn endpoints(body: &Body, id: EdgeId) -> [glam::DVec3; 2] {
    let edge = body.edge(id).unwrap();
    let [a, b] = [edge.start(), edge.end()].map(|v| body.vertex(v).unwrap().point().to_mm_dvec3());
    if a.to_array() <= b.to_array() {
        [a, b]
    } else {
        [b, a]
    }
}

#[test]
fn diagonal_endpoints_preserve_coordinate_pairs() {
    let body = fresh("part('wedge',extrude(outline([(0,0),(1,0),(0,1)]),2))");
    let top = |x, y| glam::DVec3::new(x, y, 1.);
    let diagonal = body
        .edges()
        .map(|(id, _)| endpoints(&body, id))
        .find(|[a, b]| a.z > 0. && b.z > 0. && a.x < b.x && (a.y - b.y).abs() > 0.)
        .unwrap();
    assert_eq!(diagonal, [top(0., 1.), top(1., 0.)]);
}

#[test]
fn mirrored_edges_follow_their_placement() {
    let script = |x, sum| {
        format!(
            "s=box(2,4,6).move(x={x},y=9)\na=s.mirror('x')\nb=s.mirror('y')\npart('pair',{sum})"
        )
    };
    let mut cache = Evaluator::default();
    let original = build(&mut cache, &script(5, "a+b"));
    let segment = |x| [7., 11.].map(|y| glam::DVec3::new(x, y, 3.));
    let (id, _) = original
        .edges()
        .find(|&(id, _)| endpoints(&original, id) == segment(-6.))
        .unwrap();
    let saved = original.edge_handle(id).unwrap();
    for x in [5, -5] {
        let source = script(x, "b+a");
        let edited = build(&mut cache, &source);
        let cached = build(&mut cache, &source);
        assert!(Arc::ptr_eq(&edited, &cached));
        for body in [edited, cached, fresh(&source)] {
            let found = body.resolve_edge(&saved).unwrap();
            let faces = body
                .coedges()
                .filter(|(_, c)| c.edge() == found)
                .map(|(_, c)| body.boundary(c.loop_id()).unwrap().face())
                .collect::<Vec<_>>();
            assert!(faces.iter().any(|&f| plane(&body, f, 2) == Some((3., 1.))));
            assert!(
                faces
                    .iter()
                    .any(|&f| plane(&body, f, 0) == Some((-f64::from(x) - 1., -1.)))
            );
            assert_eq!(endpoints(&body, found), segment(-f64::from(x) - 1.));
        }
    }
}

#[test]
fn a_closed_rim_survives_resizing_but_a_seam_is_unsupported() {
    let old = fresh("part('c',cylinder(4,2))");
    let edited = fresh("part('c',cylinder(8,3))").mirrored();
    assert_eq!(old.edges().count(), 3);
    for (id, edge) in old.edges() {
        let Curve::Circle(circle) = edge.curve() else {
            assert_eq!(old.edge_handle(id), Err(EdgeResolutionError::Seam));
            continue;
        };
        let saved = old.edge_handle(id).unwrap();
        let found = edited.resolve_edge(&saved).unwrap();
        let Curve::Circle(rim) = edited.edge(found).unwrap().curve() else {
            panic!("expected a circular rim")
        };
        let z = circle.frame().origin().to_mm_dvec3().z;
        assert_eq!(
            rim.frame().origin().to_mm_dvec3(),
            glam::DVec3::Z * (2. * z)
        );
        assert_eq!(rim.frame().z_axis().to_dvec3().abs(), glam::DVec3::Z);
        assert_eq!(rim.radius(), mihengir_kernel::math::Length::from_mm(3.));
        assert_eq!(edited.edge_handle(found).unwrap(), saved);
    }
}

#[test]
fn a_notch_can_split_or_remove_the_common_edge() {
    let make = |width| {
        fresh(&format!(
            "s=box(10,10,4)\nt=box({width},4,4).move(y=5,z=2)\npart('p',s-t)"
        ))
    };
    let old = fresh("s=box(10,10,4)\npart('p',s)");
    let shared = |body: &Body| {
        body.edges()
            .filter(|(id, _)| {
                endpoints(body, *id)
                    .iter()
                    .all(|p| glam::DVec2::new(p.y, p.z) == glam::DVec2::new(5., 2.))
            })
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
    };
    let saved = old.edge_handle(shared(&old)[0]).unwrap();
    let split = make(2);
    let candidates = shared(&split);
    assert_eq!(candidates.len(), 2);
    let error = EdgeResolutionError::Ambiguous {
        candidates: candidates.clone(),
    };
    assert_eq!(split.resolve_edge(&saved), Err(error.clone()));
    for id in candidates {
        assert_eq!(split.edge_handle(id), Err(error.clone()));
    }
    assert_eq!(
        make(12).resolve_edge(&saved),
        Err(EdgeResolutionError::Missing)
    );
    let merged = fresh("s=box(10,10,4)\nt=box(10,10,4).move(y=10)\npart('p',s+t)");
    assert_eq!(
        merged.resolve_edge(&saved),
        Err(EdgeResolutionError::Face(FaceResolutionError::Missing))
    );
}

// Read the actual script value before the temporary Starlark heap is dropped.
fn selected(cache: &mut Evaluator, source: &str) -> (Arc<Body>, EdgeId) {
    let mut selected = None;
    let result = crate::eval::run("part.star", source, &options(), cache, |module| {
        selected = module
            .get("edge")
            .and_then(crate::values::EdgeRef::from_value)
            .and_then(|edge| edge.0.clone());
    });
    assert_eq!(result.diagnostics, [], "{source}");
    let selected = selected.unwrap();
    assert_eq!(selected.0, result.parts[0].node);
    let body = result.parts[0].built.as_ref().unwrap().body.clone();
    let id = body.resolve_edge(&selected.1).unwrap();
    (body, id)
}

#[test]
fn script_selects_the_bracket_corner() {
    let mut cache = Evaluator::default();
    for (width, t, sum) in [(40, 4, "base+wall"), (60, 6, "wall+base")] {
        let source = format!(
            "base=box({width},20,{t})
wall=box({t},20,25).align(base,x='min',z='min')
joined={sum}
a=base.face('top')
b=wall.face('+x')
corner=joined.edges(between=(a,b))
edge=corner.one()
expect(len(corner)==1)
expect(edge==joined.edges((b,a)).one())
part('bracket',joined)"
        );
        for evaluator in [&mut cache, &mut Evaluator::default()] {
            for _ in 0..2 {
                let (body, id) = selected(evaluator, &source);
                let x = f64::from(t - width / 2);
                let z = f64::from(t) / 2.;
                assert_eq!(
                    endpoints(&body, id),
                    [-10., 10.].map(|y| glam::DVec3::new(x, y, z))
                );
                let top = at(&body, 2, (z, 1.));
                let side = at(&body, 0, (x, 1.));
                assert_eq!(body.shared_edges(top, side).unwrap(), [id]);
            }
        }
    }
}

#[test]
fn script_roles_follow_local_axes_and_closed_rims() {
    let mut cache = Evaluator::default();
    let (body, id) = selected(
        &mut cache,
        "s=box(4,6,8).rotate('z',90)\nedge=s.edges((s.face('top'),s.face('+x'))).one()\npart('p',s)",
    );
    assert_eq!(
        body.shared_edges(at(&body, 1, (2., 1.)), at(&body, 2, (4., 1.)))
            .unwrap(),
        [id]
    );
    for r in [2, 4] {
        let (body, id) = selected(
            &mut cache,
            &format!(
                "s=cylinder(6,{r})\nedge=s.edges((s.face('side'),s.face('top'))).one()\npart('p',s)"
            ),
        );
        let Curve::Circle(rim) = body.edge(id).unwrap().curve() else {
            panic!("expected a rim")
        };
        assert_eq!(
            rim.frame().origin().to_mm_dvec3(),
            glam::DVec3::new(0., 0., 3.)
        );
        assert_eq!([rim.radius().mm()], [f64::from(r)]);
    }
}

#[test]
fn script_distinguishes_cardinality_from_lost_faces() {
    use crate::tests::{output, problems};
    let source = "s=box(10,10,4)\nt=box(2,4,4).move(y=5,z=2)\na=s.face('top')\nempty=s.edges((a,s.face('bottom')))\npair=(s-t).edges((a,s.face('+y')))";
    assert_eq!(
        output(&format!("{source}\nprint(len(empty),len(pair))")).trim(),
        "0 2"
    );
    for (query, reason) in [
        ("empty.one()", "0 matches"),
        ("pair.one()", "2 matches"),
        ("s.edges((a,a))", "same face"),
        ("s.edges((a,box(10,10,4).face('+x')))", "unrelated"),
        ("s.linear_pattern(2,x=20).face('top')", "2 matches"),
        ("(s-box(2,20,8)).edges((a,s.face('+y')))", "2 matches"),
        (
            "(s-box(20,20,4).move(z=2)).edges((a,s.face('+y')))",
            "0 matches",
        ),
        ("s.face('unknown')", "available roles"),
        (
            "c=cylinder(4,2)\nc.edges((c.face('side'),c.face('side')))",
            "same face",
        ),
        ("s.edges((a,1))", "two faces"),
        ("s.edges((a,))", "two faces"),
        ("s.face(1)", "string"),
    ] {
        let script = format!("{source}\n{query}");
        let message = problems(&script);
        assert!(message.contains(reason), "{script}: {message}");
        assert_eq!(message, problems(&script));
    }
}

#[test]
fn script_counts_a_merged_face_once_and_keeps_both_sources() {
    let source = "a=box(4,4,2)
b=box(4,4,2).move(x=4)
s=b+a
end=s.face('+x')
edge=s.edges((s.face('top'),end)).one()
expect(edge==s.edges((a.face('top'),end)).one())
expect(edge==s.edges((b.face('top'),end)).one())
part('plate',s)";
    let (body, id) = selected(&mut Evaluator::default(), source);
    assert_eq!(
        endpoints(&body, id),
        [-2., 2.].map(|y| glam::DVec3::new(6., y, 1.))
    );
    let errors = crate::tests::problems(
        "a=box(4,4,2)\nb=box(4,4,2).move(x=4)\n(a+b).edges((a.face('top'),b.face('top')))",
    );
    assert!(errors.contains("same face"), "{errors}");
}

#[test]
fn a_deleted_branch_face_cannot_rebind_to_its_sibling() {
    let source = "s=box(10,4,4)
l=s-box(8,8,8).move(x=2)
r=s-box(8,8,8).move(x=-2)
low=l-box(20,20,4).move(z=2)
u=low+r
edge=u.edges((l.face('top'),s.face('+x'))).one()
part('out',u)";
    for sum in ["low+r", "r+low"] {
        let source = source.replace("low+r", sum);
        let mut cache = Evaluator::default();
        for _ in 0..2 {
            let result = evaluate("part.star", &source, &options(), &mut cache);
            assert_eq!(crate::tests::code(&result), crate::codes::SELECTION);
            assert!(result.diagnostics[0].message.contains("across branches"));
        }
        let valid = source.replace("l.face", "r.face");
        let (body, id) = selected(&mut cache, &valid);
        assert_eq!(
            endpoints(&body, id),
            [-2., 2.].map(|y| glam::DVec3::new(5., y, 2.))
        );
    }
}

#[test]
fn a_separate_placement_of_the_same_source_is_not_a_competing_branch() {
    let source = "s=box(10,4,4)
l=s-box(8,8,8).move(x=2)
u=l+s.move(x=20)
edge=u.edges((l.face('top'),s.face('-x'))).one()
part('out',u)";
    let (body, id) = selected(&mut Evaluator::default(), source);
    assert_eq!(
        endpoints(&body, id),
        [-2., 2.].map(|y| glam::DVec3::new(-5., y, 2.))
    );
}

#[test]
fn selector_regression_thin_unsampled_top_is_a_second_candidate() {
    let source = "a=box(10,10,2)
b=box(10,10,2)
c=cylinder(4,1)
d=box(1,20,6).move(x=4.49)
s=((a+b)-c)-d
f=s.face('top')
edge=s.edges((f,a.face('-x'))).one()
part('p',s)";
    let mut cache = Evaluator::default();
    for _ in 0..2 {
        let result = evaluate("part.star", source, &options(), &mut cache);
        assert_eq!(crate::tests::code(&result), crate::codes::SELECTION);
        assert!(result.diagnostics[0].message.contains("2 matches"));
    }
}

#[test]
fn selector_regression_invalid_roles_have_bounded_diagnostics() {
    let source = format!(
        "s=box(1,1,1)\nr='x'+'ğ'*10000\n{}",
        "s.face(r)\n".repeat(20)
    );
    let result = crate::tests::run(&source);
    assert_eq!(result.diagnostics.len(), 20);
    for diagnostic in result.diagnostics {
        assert_eq!(diagnostic.code, crate::codes::SELECTION);
        assert!(
            diagnostic.message.len() < 512,
            "{}",
            diagnostic.message.len()
        );
    }
}

#[test]
fn an_unsampled_role_alone_cannot_confirm_a_face() {
    let source = "a=box(10,10,2)
b=box(10,10,2)
c=cylinder(4,1)
d=box(10,20,6).move(x=-0.01)
s=((a+b)-c)-d
f=s.face('top')
part('p',s)";
    let result = crate::tests::run(source);
    assert_eq!(crate::tests::code(&result), crate::codes::SELECTION);
    let message = &result.diagnostics[0].message;
    assert!(message.contains("cannot be confirmed"), "{message}");
}

#[test]
fn radius_query_follows_the_hole_across_edits() {
    let mut cache = Evaluator::default();
    for (left, right, tools, rotation, x, y) in [
        (2., 2.75, "left,right", "", 10., 0.),
        (2., 2.75, "right,left", "", 10., 0.),
        (2.75, 2., "right,left", "", -10., 0.),
        (2.75, 2., "left,right", ".rotate('z',90)", 0., -10.),
    ] {
        let source = format!(
            "base=box(40,20,4)
left=cylinder(h=6,r={left}).move(x=-10)
right=cylinder(h=6,r={right}).move(x=10)
plate=(base-[{tools}]){rotation}
walls=plate.faces(type='cylinder',r=approx(2.75*mm,abs=0.01*mm))
expect(len(walls)==1)
edge=plate.edges(between=(plate.face('top'),walls.one())).one()
part('plate',plate)"
        );
        for _ in 0..2 {
            let (body, id) = selected(&mut cache, &source);
            let Curve::Circle(rim) = body.edge(id).unwrap().curve() else {
                panic!("expected a circular rim")
            };
            assert_eq!(
                rim.frame().origin().to_mm_dvec3(),
                glam::DVec3::new(x, y, 2.)
            );
            assert_eq!([rim.radius().mm()], [2.75]);
            let top = at(&body, 2, (2., 1.));
            let walls = body
                .faces()
                .filter_map(|(wall, face)| {
                    let Surface::Cylinder(c) = body.surfaces().get(face.surface()).unwrap() else {
                        return None;
                    };
                    let centre = c.frame().origin().to_mm_dvec3();
                    (centre.truncate() == glam::DVec2::new(x, y) && c.radius() == rim.radius())
                        .then_some(wall)
                })
                .collect::<Vec<_>>();
            assert_eq!(walls.len(), 1);
            assert_eq!(body.shared_edges(top, walls[0]).unwrap(), [id]);
        }
    }
}

#[test]
fn geometric_faces_count_topology_and_check_identity_only_on_one() {
    use crate::tests::{output, problems};
    output(
        "s=cylinder(4,2)
expect(len(s.faces('plane'))==2)
expect(s.faces('cylinder').one()==s.face('side'))
expect(len(cone(4,2).faces('cone'))==1)
expect(len(sphere(2).faces('sphere'))==1)
expect(len(torus(5,1).faces('torus'))==1)
expect(len(thread(10,1.5,0.8,1).faces('screw'))==2)
expect(len(extrude(rectangle(3,4),2).faces('extrusion'))==0)
expect(len(revolve(outline([(3,0),arc((1,2),center=(1,0)),(1,0)])).faces('revolution'))==1)
a=box(4,4,2)
b=box(4,4,2).move(x=4)
expect(len((a+b).faces('plane'))==6)
expect(len((s-box(1,8,8)).faces('cylinder'))==2)",
    );
    let pair = "s=cylinder(4,2).linear_pattern(2,x=10)\nf=s.faces('cylinder',r=approx(2*mm,rel=0))";
    output(&format!("{pair}\nexpect(len(f)==2)"));
    let error = problems(&format!("{pair}\nf.one()"));
    assert!(error.contains("2 matches"), "{error}");
    let miss = problems("cylinder(4,2).faces('cylinder',r=approx(3*mm,rel=0)).one()");
    assert!(miss.contains("nearest radius 2 mm"), "{miss}");
}

#[test]
fn geometric_radius_uses_the_inclusive_explicit_tolerance() {
    use crate::tests::{output, problems};
    for (r, n) in [
        (2.5_f64.next_down(), 1),
        (2.5, 1),
        (2.5_f64.next_up(), 0),
        (1.5, 1),
        (1.5_f64.next_down(), 0),
    ] {
        output(&format!(
            "s=cylinder(4,{r})\nexpect(len(s.faces('cylinder',r=approx(0.2*cm,rel=0.25,abs=0.1*mm)))=={n})\nexpect(len(s.faces('cylinder',r=approx(2*mm,abs=0.5*mm)))=={n})"
        ));
    }
    for query in [
        "s.faces('unknown')",
        "s.faces('plane',r=approx(1*mm,rel=0))",
        "s.faces('cylinder',r=2*mm)",
        "s.faces('cylinder',r=approx(2,rel=0))",
        "s.faces('cylinder',r=approx(2*deg,rel=0))",
        "s.faces('cylinder',r=approx(0*mm,rel=0))",
        "s.faces('cylinder',r=approx(2*mm,rel=1e308))",
        "s.faces('cylinder',r=approx(2*mm))",
    ] {
        let message = problems(&format!("s=cylinder(4,2)\n{query}"));
        assert!(
            message.contains("E_TYPE") || message.contains("E_CALL_ARGUMENTS"),
            "{query}: {message}"
        );
    }
}

#[test]
fn geometric_faces_do_not_hide_an_uncertain_identity() {
    let source = "a=cylinder(4,2)
b=cylinder(4,2)
s=((a+b)&box(4,8,8).move(x=3))&box(8,8,4).move(z=3.99)
f=s.faces('cylinder')
expect(len(f)==1)";
    crate::tests::output(source);
    let message = crate::tests::problems(&format!("{source}\nf.one()"));
    assert!(
        message.contains("identity cannot be confirmed"),
        "{message}"
    );
}

#[test]
fn geometric_face_selections_obey_the_memory_limit() {
    let mut limits = options();
    limits.limits.heap_bytes = 1 << 20;
    let result = crate::tests::run_with(
        "s=cylinder(4,2)\nfor i in range(10000):\n  f=s.faces('cylinder')",
        &limits,
    );
    assert_eq!(
        crate::tests::code(&result),
        crate::codes::MEMORY_BUDGET_EXCEEDED
    );
}
