//! `intersect_polyhedron` GPU self-test: a case-bank check, because the output is a discrete
//! `Option<HitRecord>` (a facet index), not a smooth scalar.
//!
//! Runs the megakernel's own `intersect_ray` through the tool probe (`gpu::tool_check`) with no
//! tools, so its planar arm answers, against the 57-facet Standard Round Brilliant plane set,
//! taken from `geometry::cuts::StandardGemCuts::standard_round_brilliant`. Rays come
//! from outside the stone, and separately from inside it (the exit branch), plus adversarial
//! cases: rays exactly on a facet plane, rays perpendicular to the girdle facets' normals, and
//! near-silhouette grazing rays.
//!
//! Grazing rays where two facets have the same `t` within rounding can legitimately pick
//! different facets on CPU and GPU. These are counted as whitelisted ties, not failures; see
//! [`CaseOutcome`].

use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::raytracer::{Ray, intersect_polyhedron},
    renderer::{
        buffers::GpuHitRecord,
        gpu::{
            self_check_error::SelfCheck,
            tool_check::probe::{ProbeCase, ProbeOut, ToolProbe},
            ulp::ulp_distance,
        },
    },
};
use glam::Vec3;

/// A hit's `(t, facet_idx, normal)` summary, or `None` for a miss -- shared by
/// [`PolyhedronMismatch`]'s `cpu_hit`/`gpu_hit` fields and [`classify_case`]'s return.
type HitSummary = Option<(f32, i64, Vec3)>;

/// ULP budget for `t` and `normal` components once facet identity is established (an
/// exact facet match, or a whitelisted tie).
///
/// CPU and GPU run the same dot-product and division sequence over up to 57 planes, so a
/// difference beyond this budget points at the arithmetic, not at which facet won a tie. The
/// winning `t` is one dot product and one division, but a `t` near zero (an origin on a plane)
/// has little relative precision and the budget absorbs that; it stays far below the change a
/// wrong epsilon or a dropped branch makes (geometry-scale changes of `t`).
pub const HIT_ULP_BUDGET: u32 = 512;

/// The `t` at which `ray` meets one facet plane, with the rounding error of that `t`, both in
/// `f64` from the `f32` inputs.
///
/// `t = -(n . o + d) / (n . dir)`; the error is `8 * f32::EPSILON * (|n_x o_x| + |n_y o_y| +
/// |n_z o_z| + |d| + |t| * (|n_x dir_x| + |n_y dir_y| + |n_z dir_z|)) / |n . dir|`: a few units of
/// `f32` rounding on every product and sum of the plane test, divided by the denominator.
#[derive(Debug, Clone, Copy)]
struct PlaneHit {
    t: f64,
    error: f64,
}

/// [`PlaneHit`] of `plane` along `ray`, or `None` for a ray parallel to the plane.
fn plane_hit(plane: &GpuFacetPlane, ray: Ray) -> Option<PlaneHit> {
    let n = plane.normal.map(f64::from);
    let origin = ray.origin.to_array().map(f64::from);
    let dir = ray.dir.to_array().map(f64::from);
    let d = f64::from(plane.d);
    let dot = |a: &[f64; 3], b: &[f64; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let abs_dot =
        |a: &[f64; 3], b: &[f64; 3]| a.iter().zip(b).map(|(x, y)| (x * y).abs()).sum::<f64>();
    let denom = dot(&n, &dir);
    if denom == 0.0 {
        return None;
    }
    let t = -(dot(&n, &origin) + d) / denom;
    let scale = t
        .abs()
        .mul_add(abs_dot(&n, &dir), abs_dot(&n, &origin) + d.abs());
    Some(PlaneHit {
        t,
        error: 8.0 * f64::from(f32::EPSILON) * scale / denom.abs(),
    })
}

/// The spacing of `f32` values at `x` (one ULP), in `f64`.
fn f32_spacing(x: f64) -> f64 {
    let exponent = i32::try_from((x.abs().to_bits() >> 52) & 0x7ff).unwrap_or(0) - 1023;
    2.0_f64.powi(exponent.max(-126) - 23)
}

/// Whether the GPU's different facet `gpu_hit` is a genuine tie with the CPU's facet
/// `cpu_facet` for `ray`: the two planes meet the ray at the same `t` within their own rounding
/// errors, the GPU reported that plane's normal, and the `t` it reported is that plane's `t`
/// within its error and [`HIT_ULP_BUDGET`] ULP.
fn is_geometric_tie(
    cpu_facet: usize,
    gpu_hit: &GpuHitRecord,
    ray: Ray,
    planes: &[GpuFacetPlane],
) -> bool {
    let gpu_plane = usize::try_from(gpu_hit.facet_idx)
        .ok()
        .and_then(|idx| planes.get(idx));
    let (Some(cpu_plane), Some(gpu_plane)) = (planes.get(cpu_facet), gpu_plane) else {
        return false;
    };
    let (Some(a), Some(b)) = (plane_hit(cpu_plane, ray), plane_hit(gpu_plane, ray)) else {
        return false;
    };
    let t_gap = (f64::from(gpu_hit.t) - b.t).abs();
    let ulp_allowance = f64::from(HIT_ULP_BUDGET) * f32_spacing(b.t);
    (a.t - b.t).abs() <= a.error + b.error
        && gpu_facet_is_consistent(gpu_hit, planes)
        && t_gap <= b.error + ulp_allowance
}

/// The number of cases in which the CPU's winning plane has a runner-up plane meeting the ray.
///
/// It meets the ray within the rounding error of both: the cases in which the CPU and the GPU
/// may legitimately name different facets. CPU only; it needs no GPU.
#[must_use]
pub fn tie_capable_cases(cases: &[PolyhedronCase], planes: &[GpuFacetPlane]) -> usize {
    cases
        .iter()
        .filter(|case| {
            let ray = Ray {
                origin: case.origin,
                dir: case.dir,
            };
            let Some(winner) = intersect_polyhedron(ray, planes) else {
                return false;
            };
            let Some(a) = planes.get(winner.facet_idx).and_then(|p| plane_hit(p, ray)) else {
                return false;
            };
            planes.iter().enumerate().any(|(idx, plane)| {
                idx != winner.facet_idx
                    && plane_hit(plane, ray).is_some_and(|b| (a.t - b.t).abs() <= a.error + b.error)
            })
        })
        .count()
}

/// One ray case: origin + direction, plus a human-readable label for diagnostics.
#[derive(Clone, Copy, Debug)]
pub struct PolyhedronCase {
    /// Short name of the check.
    pub label: &'static str,
    /// Ray origin.
    pub origin: Vec3,
    /// Ray direction.
    pub dir: Vec3,
}

/// `n` well-spaced directions on the unit sphere (a Fibonacci-sphere lattice), used to build
/// both outside-looking-in and inside-looking-out rays.
fn fibonacci_sphere(n: usize) -> Vec<Vec3> {
    let golden_angle = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    (0..n)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f32) / ((n - 1).max(1) as f32);
            let radius = y.mul_add(-y, 1.0).max(0.0).sqrt();
            let theta = golden_angle * i as f32;
            Vec3::new(theta.cos() * radius, y, theta.sin() * radius)
        })
        .collect()
}

/// Builds the full case bank: outside sweep, inside sweep, and hand-picked adversarial
/// cases. See the module doc comment for the categories.
#[must_use]
pub fn build_cases() -> Vec<PolyhedronCase> {
    let mut cases = Vec::new();
    let directions = fibonacci_sphere(1024);

    // Outside, aimed dead at the center: the common case, exercises the entry branch
    // across a dense directional sweep.
    for &d in &directions {
        cases.push(PolyhedronCase {
            label: "outside_aimed_at_center",
            origin: d * 5.0,
            dir: -d,
        });
    }

    // Outside, aimed with a small lateral perturbation: pushes many rays toward the
    // silhouette edge where two facets' `t` values are nearly tied -- exactly the
    // scenario the geometric tie test exists to whitelist.
    for &d in &directions {
        let perturb = Vec3::new(d.z, d.x, -d.y) * 0.15;
        let dir = (-d + perturb).normalize();
        cases.push(PolyhedronCase {
            label: "outside_grazing_silhouette",
            origin: d * 5.0,
            dir,
        });
    }

    // Inside, dense directional sweep from the origin (which lies inside the polyhedron
    // for every built-in cut: every facet plane's `d < 0`, so `n.dot(0) + d < 0`,
    // i.e. the origin satisfies every half-space). This is the critical exit-branch
    // case.
    for &d in &directions {
        cases.push(PolyhedronCase {
            label: "inside_exit_sweep",
            origin: Vec3::ZERO,
            dir: d,
        });
    }

    // Adversarial: straight up/down from the origin -- perpendicular to every girdle
    // facet's normal (`denom == 0` for all 16 of them), exercising the `abs(denom) >
    // 1e-7` skip branch for a large contiguous block of planes at once.
    cases.push(PolyhedronCase {
        label: "adversarial_straight_up",
        origin: Vec3::ZERO,
        dir: Vec3::Y,
    });
    cases.push(PolyhedronCase {
        label: "adversarial_straight_down",
        origin: Vec3::ZERO,
        dir: -Vec3::Y,
    });

    // Adversarial: origin exactly on the table facet plane (y = 0.32), aimed straight
    // down into the stone (numer ~ 0 for that plane).
    cases.push(PolyhedronCase {
        label: "adversarial_on_table_plane_downward",
        origin: Vec3::new(0.0, 0.32, 0.0),
        dir: -Vec3::Y,
    });
    cases.push(PolyhedronCase {
        label: "adversarial_on_table_plane_upward",
        origin: Vec3::new(0.0, 0.32, 0.0),
        dir: Vec3::Y,
    });

    // Adversarial: origin exactly on the girdle cylinder, aimed tangentially (denom ~
    // 0 for that one girdle facet, non-zero for its neighbors).
    cases.push(PolyhedronCase {
        label: "adversarial_on_girdle_tangential",
        origin: Vec3::new(1.0, 0.0, 0.0),
        dir: Vec3::new(0.0, 0.0, 1.0),
    });

    // Adversarial: grazing incidence just above and just below the `abs(denom) > 1e-7`
    // threshold against the table facet's normal (0, 1, 0).
    for &eps in &[5e-7f32, 5e-8, -5e-7, -5e-8] {
        let dir = Vec3::new(1.0, eps, 0.0).normalize();
        cases.push(PolyhedronCase {
            label: "adversarial_near_denom_epsilon",
            origin: Vec3::new(-5.0, 0.32, 0.0),
            dir,
        });
    }

    // Adversarial: a ray that misses the stone entirely (aimed away from it).
    cases.push(PolyhedronCase {
        label: "adversarial_total_miss",
        origin: Vec3::new(5.0, 5.0, 5.0),
        dir: Vec3::new(1.0, 1.0, 1.0).normalize(),
    });

    cases
}

/// One case's classification after comparing CPU and GPU results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseOutcome {
    /// Both agreed: either both missed, or both hit the same facet within
    /// [`HIT_ULP_BUDGET`].
    Agree,
    /// Both hit, but a different facet, and the two planes meet the ray at the same `t` within
    /// their own rounding errors (see `PlaneHit`), the GPU reported its facet's own normal and a
    /// `t` that is that plane's -- a legitimate grazing tie, not a bug.
    WhitelistedTie,
    /// A genuine disagreement: hit-status differed, or `t`/`normal` differed by more
    /// than [`HIT_ULP_BUDGET`], or facet indices differed and the two planes do not coincide
    /// along the ray within rounding.
    Mismatch,
}

/// One case's full comparison detail, kept for every non-`Agree` case (capped) so a
/// failure is diagnosable without re-running anything.
#[derive(Debug, Clone)]
pub struct PolyhedronMismatch {
    /// Index of the case in the generated list.
    pub case_index: usize,
    /// Input case that produced this result.
    pub case: PolyhedronCase,
    /// Outcome.
    pub outcome: CaseOutcome,
    /// Cpu hit.
    pub cpu_hit: HitSummary,
    /// Gpu hit.
    pub gpu_hit: HitSummary,
    /// Detail.
    pub detail: String,
}

/// Outcome of the `intersect_polyhedron` self-test.
#[derive(Debug, Clone)]
pub struct PolyhedronCheckResult {
    /// Total number of cases run.
    pub total_cases: usize,
    /// Whitelisted ties.
    pub whitelisted_ties: usize,
    /// Cases in which the CPU's winning plane has a runner-up within rounding
    /// ([`tie_capable_cases`]): the most ties a correct GPU could report.
    pub tie_capable_cases: usize,
    /// True count of mismatching cases -- NOT capped, unlike `mismatches` below (which
    /// holds only the first 64 for diagnostics).
    pub total_mismatches: usize,
    /// Mismatches found.
    pub mismatches: Vec<PolyhedronMismatch>,
}

impl PolyhedronCheckResult {
    /// Whether no case is a mismatch. A tie is accepted only on its own geometry
    /// ([`CaseOutcome::WhitelistedTie`]), so there is no share of the cases to cap.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.mismatches.is_empty()
    }
}

/// The [`GpuHitRecord`] of one probe answer: `a = (hit, t, facet_idx, side)`, `b = (normal, 0)`.
fn hit_record_of(out: &ProbeOut) -> GpuHitRecord {
    if out.a[0] == 0.0 {
        return GpuHitRecord::miss();
    }
    // The probe stores the facet index as an exact float.
    let facet_idx = crate::cast::f32_to_i32(out.a[2]);
    GpuHitRecord::hit(out.a[1], facet_idx, [out.b[0], out.b[1], out.b[2]])
}

/// Runs the `intersect_polyhedron` case-bank self-test against a live GPU.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the probe dispatch or readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// On `wgpu` API misuse (see [`crate::renderer::gpu::layout_check::run`]'s doc comment for the
/// same rationale).
pub fn run(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<PolyhedronCheckResult> {
    let planes: Vec<GpuFacetPlane> = StandardGemCuts::standard_round_brilliant();
    let cases = build_cases();
    let total = cases.len();

    let probe_cases: Vec<ProbeCase> = cases
        .iter()
        .map(|c| {
            ProbeCase::intersect(Ray {
                origin: c.origin,
                dir: c.dir,
            })
        })
        .collect();
    // No tools: `num_tools == 0`, so the megakernel's planar arm of `intersect_ray` runs.
    let gpu_hits: Vec<GpuHitRecord> = ToolProbe::new(ctx)
        .run(&planes, &[], &probe_cases)?
        .iter()
        .map(hit_record_of)
        .collect();

    let mut whitelisted_ties = 0usize;
    let mut total_mismatches = 0usize;
    let mut mismatches = Vec::new();

    for (idx, (case, gpu_hit)) in cases.iter().zip(gpu_hits.iter()).enumerate() {
        let ray = Ray {
            origin: case.origin,
            dir: case.dir,
        };
        let cpu_hit = intersect_polyhedron(ray, &planes);
        let (outcome, cpu_summary, gpu_summary) = classify_case(cpu_hit, gpu_hit, ray, &planes);

        match outcome {
            CaseOutcome::Agree => {}
            CaseOutcome::WhitelistedTie => whitelisted_ties += 1,
            CaseOutcome::Mismatch => {
                total_mismatches += 1;
                if mismatches.len() < 64 {
                    let detail = format!(
                        "cpu={cpu_summary:?} gpu={gpu_summary:?} origin={:?} dir={:?}",
                        case.origin, case.dir
                    );
                    mismatches.push(PolyhedronMismatch {
                        case_index: idx,
                        case: *case,
                        outcome,
                        cpu_hit: cpu_summary,
                        gpu_hit: gpu_summary,
                        detail,
                    });
                }
            }
        }
    }

    Ok(PolyhedronCheckResult {
        total_cases: total,
        whitelisted_ties,
        tie_capable_cases: tie_capable_cases(&cases, &planes),
        total_mismatches,
        mismatches,
    })
}

/// One case's CPU-vs-GPU classification, pulled out of [`run`] to keep that function's
/// line count down. See [`CaseOutcome`]'s doc comment for what each variant means.
fn classify_case(
    cpu_hit: Option<crate::optics::raytracer::HitRecord>,
    gpu_hit: &GpuHitRecord,
    ray: Ray,
    planes: &[GpuFacetPlane],
) -> (CaseOutcome, HitSummary, HitSummary) {
    let cpu_summary = cpu_hit.map(|h| {
        (
            h.t,
            i64::try_from(h.facet_idx).expect("a facet index fits i64"),
            h.normal,
        )
    });
    let gpu_summary = (gpu_hit.hit != 0).then(|| {
        (
            gpu_hit.t,
            i64::from(gpu_hit.facet_idx),
            Vec3::from_array(gpu_hit.normal),
        )
    });

    let outcome = match (cpu_hit, gpu_hit.hit != 0) {
        (None, false) => CaseOutcome::Agree,
        (None, true) | (Some(_), false) => CaseOutcome::Mismatch,
        (Some(cpu), true) => {
            if i64::try_from(cpu.facet_idx).expect("a facet index fits i64")
                == i64::from(gpu_hit.facet_idx)
            {
                let t_ulp = ulp_distance(cpu.t, gpu_hit.t);
                let n_ulp = ulp_distance(cpu.normal.x, gpu_hit.normal[0])
                    .max(ulp_distance(cpu.normal.y, gpu_hit.normal[1]))
                    .max(ulp_distance(cpu.normal.z, gpu_hit.normal[2]));
                if t_ulp <= HIT_ULP_BUDGET && n_ulp <= HIT_ULP_BUDGET {
                    CaseOutcome::Agree
                } else {
                    CaseOutcome::Mismatch
                }
            } else if is_geometric_tie(cpu.facet_idx, gpu_hit, ray, planes) {
                CaseOutcome::WhitelistedTie
            } else {
                CaseOutcome::Mismatch
            }
        }
    };

    (outcome, cpu_summary, gpu_summary)
}

/// Whether the facet the GPU reported for a grazing tie names a plane and the reported normal is
/// that plane's normal. The `t` of the tie is judged separately, on the plane's own geometry, by
/// [`is_geometric_tie`].
fn gpu_facet_is_consistent(gpu_hit: &GpuHitRecord, planes: &[GpuFacetPlane]) -> bool {
    let Some(plane) = usize::try_from(gpu_hit.facet_idx)
        .ok()
        .and_then(|idx| planes.get(idx))
    else {
        return false;
    };
    plane
        .normal
        .iter()
        .zip(gpu_hit.normal)
        .all(|(&expected, got)| ulp_distance(expected, got) <= HIT_ULP_BUDGET)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu_hit(t: f32, facet_idx: i32, normal: [f32; 3]) -> GpuHitRecord {
        let mut record: GpuHitRecord = bytemuck::Zeroable::zeroed();
        record.hit = 1;
        record.t = t;
        record.facet_idx = facet_idx;
        record.normal = normal;
        record
    }

    /// A tie on `t` is accepted only when the GPU's facet really holds the hit point and the
    /// reported normal is that facet's.
    #[test]
    fn a_tie_needs_a_facet_that_holds_the_hit_point() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let ray = Ray {
            origin: Vec3::new(0.0, 5.0, 0.0),
            dir: -Vec3::Y,
        };
        let cpu = intersect_polyhedron(ray, &planes).expect("a ray down the axis hits the table");
        let other = (0..planes.len())
            .find(|&idx| idx != cpu.facet_idx)
            .expect("the cut has more than one facet");
        let other_normal = planes[other].normal;
        let wrong = gpu_hit(
            cpu.t,
            i32::try_from(other).expect("a facet index fits i32"),
            other_normal,
        );
        let (outcome, ..) = classify_case(Some(cpu), &wrong, ray, &planes);
        assert_eq!(outcome, CaseOutcome::Mismatch);

        let out_of_range = gpu_hit(cpu.t, 10_000, cpu.normal.to_array());
        let (outcome, ..) = classify_case(Some(cpu), &out_of_range, ray, &planes);
        assert_eq!(outcome, CaseOutcome::Mismatch);
    }

    /// The `t` at which `ray` meets `plane`, in `f32` as the shader computes it.
    fn t_on_plane(plane: &GpuFacetPlane, ray: Ray) -> f32 {
        let n = Vec3::from_array(plane.normal);
        -(n.dot(ray.origin) + plane.d) / n.dot(ray.dir)
    }

    /// The facet a ray straight down at `x` (above the table) hits first.
    fn facet_below(planes: &[GpuFacetPlane], x: f32) -> Option<usize> {
        let ray = Ray {
            origin: Vec3::new(x, 0.5, 0.0),
            dir: -Vec3::Y,
        };
        intersect_polyhedron(ray, planes).map(|hit| hit.facet_idx)
    }

    /// Two facets are a tie only where their planes coincide along the ray within
    /// rounding. A ray `5e-5` beside the table edge, with the GPU naming the neighbouring facet at
    /// that facet's own correct `t`, is a mismatch (the planes are `1e-5` apart there); a ray
    /// through a corner of the culet facet, where the culet and two pavilion mains meet, with
    /// another of the three named, is a tie.
    #[test]
    fn a_tie_needs_two_facets_that_coincide_within_rounding() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let table = facet_below(&planes, 0.0).expect("a ray down the axis hits the table");
        let (mut inside, mut outside) = (0.0_f32, 0.9_f32);
        let neighbour = facet_below(&planes, outside).expect("the crown lies under x = 0.9");
        assert_ne!(neighbour, table);
        for _ in 0..60 {
            let mid = f32::midpoint(inside, outside);
            if facet_below(&planes, mid) == Some(table) {
                inside = mid;
            } else {
                outside = mid;
            }
        }
        let beside = Ray {
            origin: Vec3::new(inside - 5e-5, 0.5, 0.0),
            dir: -Vec3::Y,
        };
        let cpu = intersect_polyhedron(beside, &planes).expect("the ray hits the table");
        assert_eq!(cpu.facet_idx, table);
        let named = facet_below(&planes, outside).expect("the neighbour is hit beyond the edge");
        let gpu = gpu_hit(
            t_on_plane(&planes[named], beside),
            i32::try_from(named).expect("a facet index fits i32"),
            planes[named].normal,
        );
        let (outcome, ..) = classify_case(Some(cpu), &gpu, beside, &planes);
        assert_eq!(outcome, CaseOutcome::Mismatch);

        // The culet is a small facet (its plane cuts the pavilion mains' tip off), so a ray up
        // the axis meets it alone. At a corner of it the culet and two mains meet: the lowest
        // vertex of the true solid.
        let corner = crate::geometry::brep::GemPolyhedron::from_planes(planes.clone())
            .expect("the standard round brilliant is a valid hull")
            .vertices
            .into_iter()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .expect("the solid has vertices");
        let culet = Ray {
            origin: Vec3::new(corner.x, -5.0, corner.z),
            dir: Vec3::Y,
        };
        let cpu =
            intersect_polyhedron(culet, &planes).expect("a ray up through a culet corner hits");
        let point = culet.origin + culet.dir * cpu.t;
        let other = (0..planes.len())
            .find(|&idx| {
                idx != cpu.facet_idx
                    && (Vec3::from_array(planes[idx].normal).dot(point) + planes[idx].d).abs()
                        < 1e-5
            })
            .expect("the culet and two pavilion mains meet at a culet corner");
        let gpu = gpu_hit(
            t_on_plane(&planes[other], culet),
            i32::try_from(other).expect("a facet index fits i32"),
            planes[other].normal,
        );
        let (outcome, ..) = classify_case(Some(cpu), &gpu, culet, &planes);
        assert_eq!(outcome, CaseOutcome::WhitelistedTie);
    }

    /// Only a few cases of the bank can tie (the culet and the like), far below one
    /// percent of it, so a GPU that picks the wrong facet elsewhere cannot hide as a tie.
    #[test]
    fn the_case_bank_has_few_tie_capable_cases() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let cases = build_cases();
        let capable = tie_capable_cases(&cases, &planes);
        eprintln!("tie-capable cases: {capable} of {}", cases.len());
        assert!(
            capable >= 3,
            "rays through culet corners, where facets meet, are tie capable, found {capable}"
        );
        assert!(
            capable <= cases.len() / 100,
            "{capable} of {} cases",
            cases.len()
        );
    }
}
