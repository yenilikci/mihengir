//! Running corpus cases and checking the acceptance criteria.

use core::fmt;
use core::ops::Range;

use mihengir_kernel::boolean::{BooleanOp, mesh_boolean};
use mihengir_kernel::math::{Area, Volume};
use mihengir_kernel::mesh::TriMesh;
use mihengir_kernel::tol;

use crate::corpus::{Case, Family, case};
use crate::solid::{Plane, intersection_volume};

/// The three operations every pair is run through.
pub const OPS: [BooleanOp; 3] = [
    BooleanOp::Union,
    BooleanOp::Intersection,
    BooleanOp::Difference,
];

/// One failed criterion.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// The case.
    pub index: u64,
    /// Its family.
    pub family: Family,
    /// The operation.
    pub op: BooleanOp,
    /// What failed, with the numbers.
    pub reason: String,
}

/// Counts for one family.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FamilyCounts {
    /// Boolean operations run.
    pub runs: usize,
    /// Operations that failed a criterion.
    pub failed: usize,
    /// Results that were empty.
    pub empty: usize,
    /// Result triangles whose tag came from a plane lookup.
    pub plane_lookups: usize,
}

/// The outcome of a range of cases.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// The cases run.
    pub cases: Range<u64>,
    /// Counts per family, in the order of [`Family::ALL`].
    pub families: [FamilyCounts; 4],
    /// Every failure, in case order.
    pub failures: Vec<Failure>,
    /// Result triangles in total.
    pub triangles: usize,
    /// The largest volume error seen, as a fraction of its tolerance.
    pub worst_volume_ratio: f64,
    /// FNV-1a hash of every result: vertex bits, triangles and tags, in case
    /// and operation order.
    pub hash: u64,
}

impl Summary {
    /// Operations run in total.
    #[must_use]
    pub fn runs(&self) -> usize {
        self.families.iter().map(|f| f.runs).sum()
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "cases {}..{}: {} operations, {} failed, {} result triangles, worst volume error {:.3} of tolerance, hash {:016x}",
            self.cases.start,
            self.cases.end,
            self.runs(),
            self.failures.len(),
            self.triangles,
            self.worst_volume_ratio,
            self.hash
        )?;
        for (family, counts) in Family::ALL.iter().zip(&self.families) {
            writeln!(
                f,
                "  {family:?}: {} operations, {} failed, {} empty results, {} plane lookups",
                counts.runs, counts.failed, counts.empty, counts.plane_lookups
            )?;
        }
        for failure in self.failures.iter().take(20) {
            writeln!(
                f,
                "  FAIL case {} {:?} {:?}: {}",
                failure.index, failure.family, failure.op, failure.reason
            )?;
        }
        Ok(())
    }
}

/// Runs cases `cases` of the corpus with `seed` and checks every result.
#[must_use]
pub fn run(seed: u64, cases: Range<u64>) -> Summary {
    let mut summary = Summary {
        cases: cases.clone(),
        hash: FNV_OFFSET,
        ..Summary::default()
    };
    for index in cases {
        check_case(&case(seed, index), &mut summary);
    }
    summary
}

fn check_case(case: &Case, summary: &mut Summary) {
    let a_tags = u32::try_from(case.a.face_count()).unwrap_or(u32::MAX);
    let (a, b) = (case.a.mesh(0), case.b.mesh(a_tags));
    let planes: Vec<Plane> = case.a.planes().into_iter().chain(case.b.planes()).collect();
    let (va, vb) = (case.a.volume(), case.b.volume());
    let both = intersection_volume(&case.a, &case.b);
    let tolerance = tol::volume_resolution(Area::from_mm2(a.area().mm2() + b.area().mm2()));
    let family = usize::try_from(case.index % 4).unwrap_or(0);
    for op in OPS {
        let expected = match op {
            BooleanOp::Union => va + vb - both,
            BooleanOp::Intersection => both,
            BooleanOp::Difference => va - both,
        };
        let counts = &mut summary.families[family];
        counts.runs += 1;
        let outcome = mesh_boolean(&a, &b, op).map_err(|e| format!("{}: {e}", e.code()));
        let verdict = outcome.and_then(|result| {
            counts.plane_lookups += result.plane_lookups();
            let mesh = result.mesh();
            if mesh.is_empty() {
                counts.empty += 1;
            }
            summary.triangles += mesh.triangles().len();
            hash_mesh(&mut summary.hash, mesh);
            let ratio = check_mesh(mesh, Volume::from_mm3(expected), tolerance, &planes)?;
            summary.worst_volume_ratio = summary.worst_volume_ratio.max(ratio);
            Ok(())
        });
        if let Err(reason) = verdict {
            summary.families[family].failed += 1;
            summary.failures.push(Failure {
                index: case.index,
                family: case.family,
                op,
                reason,
            });
        }
    }
}

/// Checks one result against the criteria and returns its volume error as a
/// fraction of the tolerance.
fn check_mesh(
    mesh: &TriMesh,
    expected: Volume,
    tolerance: Volume,
    planes: &[Plane],
) -> Result<f64, String> {
    mesh.check_closed_manifold()
        .map_err(|e| format!("not a closed manifold: {}: {e}", e.code()))?;
    let volume = mesh.signed_volume();
    let error = (volume - expected).abs();
    if error > tolerance {
        return Err(format!(
            "volume {volume}, expected {expected}, error {error} above tolerance {tolerance}"
        ));
    }
    for (t, (&corners, tag)) in mesh.triangles().iter().zip(mesh.tags()).enumerate() {
        let plane = usize::try_from(tag.get())
            .ok()
            .and_then(|i| planes.get(i))
            .ok_or_else(|| format!("triangle {t} has unknown tag {}", tag.get()))?;
        for i in corners {
            let distance = plane.distance(mesh.positions()[i as usize].to_mm_dvec3());
            if distance.abs() > tol::LINEAR_RESOLUTION.mm() {
                return Err(format!(
                    "triangle {t} lies {distance} mm off the plane of its source face {}",
                    tag.get()
                ));
            }
        }
    }
    Ok(error.mm3() / tolerance.mm3())
}

const FNV_OFFSET: u64 = 0xCBF2_9CE4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01B3;

fn hash_u64(hash: &mut u64, value: u64) {
    for byte in value.to_le_bytes() {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

/// Feeds the exact bits of a mesh into an FNV-1a hash.
pub fn hash_mesh(hash: &mut u64, mesh: &TriMesh) {
    hash_u64(hash, mesh.positions().len() as u64);
    for p in mesh.positions() {
        for c in p.to_mm_dvec3().to_array() {
            hash_u64(hash, c.to_bits());
        }
    }
    hash_u64(hash, mesh.triangles().len() as u64);
    for (corners, tag) in mesh.triangles().iter().zip(mesh.tags()) {
        for &i in corners {
            hash_u64(hash, u64::from(i));
        }
        hash_u64(hash, u64::from(tag.get()));
    }
}
