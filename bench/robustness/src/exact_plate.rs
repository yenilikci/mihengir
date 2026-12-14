//! The plate with round holes as exact bodies, for the full boolean
//! pipeline: a cuboid less one body holding a cylinder per hole (ADR 0014).

use glam::DVec3;
use mihengir_kernel::math::{Length, RigidTransform, Vector3};
use mihengir_kernel::ops::{self, PrimitiveError};
use mihengir_kernel::topo::{Body, BodyBuilder, FeatureId, TopoError};

use crate::plate::{HOLE_RADIUS, SIDE, THICKNESS};

/// The operands of the exact plate: the plate, and every hole as one body.
#[derive(Clone, Debug)]
pub struct ExactPlate {
    /// The plate, a cuboid.
    pub plate: Body,
    /// One solid cylinder per hole, through the plate.
    pub holes: Body,
    /// The volume of the plate less the holes, in mm³.
    pub expected_volume: f64,
}

/// One body holding every solid of `bodies`, which must be disjoint.
///
/// # Errors
///
/// The builder's error, which disjoint valid bodies never cause.
pub fn disjoint(bodies: &[Body]) -> Result<Body, TopoError> {
    let mut b = BodyBuilder::new();
    for body in bodies {
        let vertices = body
            .vertices()
            .map(|(_, v)| b.add_vertex(v.point()))
            .collect::<Result<Vec<_>, _>>()?;
        let edges = body
            .edges()
            .map(|(_, e)| {
                b.add_edge(
                    e.curve().clone(),
                    e.range(),
                    vertices[e.start().get() as usize],
                    vertices[e.end().get() as usize],
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (_, solid) in body.solids() {
            let solid_id = b.add_solid()?;
            for &shell_id in solid.shells() {
                let shell = b.add_shell(solid_id)?;
                let faces = body.shell(shell_id).map_or(&[][..], |s| s.faces());
                for &face_id in faces {
                    let Some(face) = body.face(face_id) else {
                        continue;
                    };
                    let Some(surface) = body.surfaces().get(face.surface()) else {
                        continue;
                    };
                    let added = b.add_face(shell, surface.clone(), face.sense(), *face.origin())?;
                    for &loop_id in face.loops() {
                        let coedges: Vec<_> = body
                            .boundary(loop_id)
                            .map_or(&[][..], |l| l.coedges())
                            .iter()
                            .filter_map(|&c| body.coedge(c))
                            .map(|c| (edges[c.edge().get() as usize], c.sense()))
                            .collect();
                        b.add_loop(added, &coedges)?;
                    }
                }
            }
        }
    }
    b.build()
}

/// The exact plate with `holes × holes` holes in a square grid, as in
/// [`plate`](crate::plate::plate).
///
/// # Errors
///
/// A primitive's or the builder's error, which these sizes never cause.
pub fn exact_plate(holes: u32) -> Result<ExactPlate, Box<dyn std::error::Error>> {
    let mm = Length::from_mm;
    let plate = ops::cuboid(FeatureId::new(1), mm(SIDE), mm(SIDE), mm(THICKNESS))?;
    let pitch = SIDE / f64::from(holes);
    let mut cylinders = Vec::new();
    for i in 0..holes {
        for j in 0..holes {
            let feature = FeatureId::new(2 + u64::from(i * holes + j));
            let rod: Result<Body, PrimitiveError> =
                ops::cylinder(feature, mm(HOLE_RADIUS), mm(THICKNESS + 2.0));
            let at = DVec3::new(
                (f64::from(i) + 0.5) * pitch,
                (f64::from(j) + 0.5) * pitch,
                -1.0,
            );
            cylinders
                .push(rod?.transformed(RigidTransform::translation(Vector3::from_mm_dvec3(at))));
        }
    }
    let count = f64::from(holes * holes);
    Ok(ExactPlate {
        plate,
        holes: disjoint(&cylinders)?,
        expected_volume: SIDE * SIDE * THICKNESS
            - count * core::f64::consts::PI * HOLE_RADIUS * HOLE_RADIUS * THICKNESS,
    })
}
