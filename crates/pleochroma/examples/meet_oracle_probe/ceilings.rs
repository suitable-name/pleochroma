//! The design-wide experiments of the oracle probe: the incremental-reachability ceiling, the
//! global-solve ceiling and the comparison with the production solver.

use pleochroma::geometry::meet_solver::{
    MeetConstraint, meet_tier_inputs_from_asc, solve_meet_points,
};

use crate::{
    analyze::{Design, Realizing},
    linalg::{rank4, solve_normal_equations, total_degeneracy},
    types::{DesignResult, TierStats},
};

/// Reachability simulation: known = anchors; a tier becomes known when some realizing vertex is
/// pinned down by planes of known tiers plus the tier's own instances.
///
/// Sets `reachable` on every scored tier, and `any_scored` and `all_reachable` on `out`.
pub fn mark_reachability(
    design: &Design<'_>,
    stats: &mut [TierStats],
    realizing: &[Vec<Realizing>],
    out: &mut DesignResult,
) {
    let mut known: Vec<bool> = design.is_anchor.clone();
    loop {
        let mut progress = false;
        for tier in 0..design.tier_count() {
            if known[tier] || !stats[tier].scored {
                continue;
            }
            let pinned = realizing[tier]
                .iter()
                .any(|vertex| is_pinned(design, &known, tier, &vertex.incident));
            if pinned {
                known[tier] = true;
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }
    let mut all_reachable = true;
    for (tier_stats, &is_known) in stats.iter_mut().zip(&known) {
        if tier_stats.scored {
            out.any_scored = true;
            tier_stats.reachable = is_known;
            if !is_known {
                all_reachable = false;
            }
        }
    }
    out.all_reachable = all_reachable && out.any_scored;
}

/// Whether a realizing vertex of `tier` is pinned down by the known tiers.
///
/// "Pinned down" means the stacked system over the unknowns (vertex, mast) -- rows `[n, 0]` for a
/// known tier's incident plane, `[n, -1]` for one of the tier's own incident instances -- has
/// rank 4.
fn is_pinned(
    design: &Design<'_>,
    known: &[bool],
    tier: usize,
    incident: &[(usize, usize)],
) -> bool {
    let mut rows: Vec<[f64; 4]> = Vec::with_capacity(incident.len());
    for &(other, instance) in incident {
        let normal = design.normals[other][instance];
        if other == tier {
            rows.push([normal.x, normal.y, normal.z, -1.0]);
        } else if known[other] {
            rows.push([normal.x, normal.y, normal.z, 0.0]);
        }
    }
    rank4(&mut rows) == 4
}

/// The realizing vertex of `tier` with the smallest instance-0 error.
fn best_vertex(design: &Design<'_>, tier: usize, vertices: &[Realizing]) -> Option<usize> {
    let normal0 = design.normals[tier][0];
    let mast = design.masts[tier];
    vertices
        .iter()
        .enumerate()
        .min_by(|(_, first), (_, second)| {
            let first_err = (normal0.dot(first.position) - mast).abs();
            let second_err = (normal0.dot(second.position) - mast).abs();
            first_err.total_cmp(&second_err)
        })
        .map(|(index, _)| index)
}

/// Global-solve ceiling: with the TRUE incidence structure known, is the whole design's mast
/// vector uniquely determined by the anchors alone?
///
/// Unknowns: one 3-vector per realizing vertex plus one mast per scored tier. Rows: every
/// incident plane of every realizing vertex. Anchor masts (and near-zero masts) go to the
/// right-hand side. Solved by regularized normal equations; a rank-deficient system collapses to
/// minimum-norm and shows up as mast error.
pub fn global_solve_errors(
    design: &Design<'_>,
    stats: &mut [TierStats],
    realizing: &[Vec<Realizing>],
) {
    let tier_count = design.tier_count();
    let scored: Vec<usize> = (0..tier_count).filter(|&tier| stats[tier].scored).collect();
    // Best realizing vertex per scored tier (min instance-0 error).
    let best: Vec<Option<usize>> = (0..tier_count)
        .map(|tier| {
            if stats[tier].scored {
                best_vertex(design, tier, &realizing[tier])
            } else {
                None
            }
        })
        .collect();

    let mut mast_col: Vec<Option<usize>> = vec![None; tier_count];
    let mut unknowns = 0usize;
    for &tier in &scored {
        mast_col[tier] = Some(unknowns);
        unknowns += 1;
    }
    let mut vert_col: Vec<Option<usize>> = vec![None; tier_count];
    for &tier in &scored {
        if best[tier].is_some() {
            vert_col[tier] = Some(unknowns);
            unknowns += 3;
        }
    }

    let mut rows: Vec<Vec<f64>> = Vec::new();
    let mut rhs: Vec<f64> = Vec::new();
    for &tier in &scored {
        let Some(best_index) = best[tier] else {
            continue;
        };
        let vertex_col = vert_col[tier].expect("vertex column allocated above");
        for &(other, instance) in &realizing[tier][best_index].incident {
            let normal = design.normals[other][instance];
            let mut row = vec![0.0f64; unknowns];
            row[vertex_col] = normal.x;
            row[vertex_col + 1] = normal.y;
            row[vertex_col + 2] = normal.z;
            if let Some(col) = mast_col[other] {
                row[col] = -1.0;
            }
            rows.push(row);
            // An anchor or near-zero tier has no mast column: a known constant.
            rhs.push(mast_col[other].map_or(design.masts[other], |_| 0.0));
        }
    }

    if let Some(solution) = solve_normal_equations(&rows, &rhs, unknowns) {
        for &tier in &scored {
            let col = mast_col[tier].expect("scored tier has a mast column");
            let mast = design.masts[tier];
            stats[tier].global_err = Some((solution[col] - mast).abs() / mast);
        }
    }
}

/// Degeneracy signal: does total vertex degeneracy separate the true mast vector from the
/// solver's (possibly wrong but self-consistent) output?
///
/// The degeneracy is the sum over feasible vertices of (incident plane count - 3), computed on
/// deduplicated vertices. Also records the solver's per-design median error for correlation.
pub fn compare_with_solver(design: &Design<'_>, out: &mut DesignResult) {
    let schedule = design.schedule;
    let mut inputs = meet_tier_inputs_from_asc(schedule);
    for ((input, &anchored), tier) in inputs
        .iter_mut()
        .zip(&design.is_anchor)
        .zip(&schedule.tiers)
    {
        if anchored {
            input.constraint = MeetConstraint::ScaleReference(tier.mast);
        }
    }
    let solved = solve_meet_points(schedule.gear_teeth_abs(), &inputs);
    let solved_masts: Vec<f64> = solved.iter().map(|tier| tier.mast.abs()).collect();
    let mut errs: Vec<f64> = (0..design.tier_count())
        .filter(|&tier| !design.is_anchor[tier] && design.masts[tier] > 1e-6)
        .map(|tier| (solved_masts[tier] - design.masts[tier]).abs() / design.masts[tier])
        .collect();
    errs.sort_by(f64::total_cmp);
    out.solver_median_err = match errs.len() {
        0 => None,
        count if count % 2 == 1 => Some(errs[count / 2]),
        count => Some(f64::midpoint(errs[count / 2 - 1], errs[count / 2])),
    };
    out.degeneracy_truth = Some(total_degeneracy(&design.normals, &design.masts));
    out.degeneracy_solved = Some(total_degeneracy(&design.normals, &solved_masts));
}
