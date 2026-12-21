//! Resolve saved faces against independently known geometry after edits.

use std::sync::Arc;

use mihengir_kernel::geom::{Sense, Surface};
use mihengir_kernel::model::{Evaluator, Graph};
use mihengir_kernel::topo::{Body, FaceId, FaceResolutionError};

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
