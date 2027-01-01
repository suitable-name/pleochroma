//! Exact single-stone fitting in convex rough regions.
//!
//! Fits candidate library designs into modelled rough geometry using their true convex
//! outline, arbitrary 3D rotation, and dense LP translation/scaling. Uses a three-stage
//! search: coarse screening with proxy polyhedra, exact evaluation on full geometry over
//! fine orientations, and local pattern-search polishing.
//!
//! The stages are exposed separately so a caller can spread designs over several lanes and
//! still get exactly the result of one sequential run:
//!
//! 1. [`screen_designs`] scores every design of a chunk against the coarse region;
//! 2. [`shortlist`] picks the designs worth an exact search from the scores of ALL chunks
//!    (the cut-off is global, never per chunk);
//! 3. [`fit_shortlisted`] runs the exact search and the polish on the shortlisted designs of
//!    a chunk;
//! 4. [`merge_fits`] ranks the fits of all chunks and keeps the best.
//!
//! [`fit_single_stones`] is the sequential composition of the four.
//!
//! # Coarse and fine regions
//!
//! Screening runs against the coarse region (a 16-gon cylinder, a 42-plane pebble), the
//! exact stage against the fine one (a 64-gon cylinder, a 162-plane pebble). Both are
//! polytopes inscribed in the true curved solid; the coarse one is smaller (a 16-gon has
//! about 2.5 % less area than a 64-gon) and neither contains the other exactly. Screening is
//! therefore pessimistic on average about what will fit, which is fine for ranking designs
//! but means a coarse score is not an upper bound on the fine fit. The shortlist keeps a
//! generous margin (at least 48 designs) to absorb that.
//!
//! For the same reason the exact stage cannot skip a fine LP because the coarse LP of the
//! same orientation was poor: the coarse planes are not a subset of the fine ones (the
//! offsets differ, and so do the plane counts), so a coarse scale is neither an upper nor a
//! lower bound on the fine one and such a branch-and-bound would change the result.
//!
//! # Basins
//!
//! The best grid orientations of a design usually are neighbours of one optimum. Both the
//! screening stage and the exact stage therefore keep only the best orientation of each
//! basin (two orientations closer than about 15 degrees are one basin), so the polish
//! starts in several different optima instead of polishing one of them three times.

mod objective;
mod orient;
mod polish;
mod ruled;
mod support;

pub use ruled::{
    FitInput, FitPass, fit_shortlisted_for_pass, fit_single_stones_by_rule,
    fit_single_stones_ruled, merge_fits_scored, merge_pass_fits, merge_rule_passes, rescale_pose,
    rule_passes, screen_designs_for_pass,
};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_edge;
#[cfg(test)]
mod tests_mesh;
#[cfg(test)]
mod tests_scored;
#[cfg(test)]
mod tests_search;

use glam::DVec3;

use objective::{Objective, OrientCandidate, insert_candidate, would_enter};
use orient::{EXACT_LEVEL, EXACT_SPINS, Quat, generate_orientations, screening_orientations};
#[cfg(test)]
use orient::{EXACT_ORIENTATIONS, SCREEN_LEVEL, SCREEN_ORIENTATIONS, SCREEN_SPINS};
use polish::polish_orientation;
#[cfg(test)]
use polish::{POLISH_DIAGONAL_BELOW, POLISH_MIN_STEP, POLISH_START_STEP, polish_moves};
use ruled::{FitLimits, PoseLimits, fit_pass};
use support::{StoneGuard, SupportWorkspace, compute_proxy_vertices, opposite_pairs};

use crate::{
    rough_plan::{
        shape::RoughMesh,
        types::{PlanProgress, PlanSettings},
    },
    yield_metrics::carat_weight,
};

/// Smallest number of designs that get an exact search.
pub(crate) const SHORTLIST_MIN: usize = 48;
/// Orientation basins kept per design by the exact stage.
const TOP_KEEP: usize = 4;
/// Orientation basins of the screening stage that are re-scored with the full outline.
const SCREEN_REFINE: usize = 4;
/// Two orientations whose quaternion alignment `|q1 . q2|` is at least this are one basin:
/// `cos(7.5 degrees)`, the half-angle of a 15 degree rotation.
const BASIN_ALIGNMENT: f64 = 0.991_444_861_373_81;
/// The exact stage checks for a cancel every this many orientations of a design.
const POLL_EVERY: usize = 256;
/// Relative slack on the scale bound before an orientation is skipped; covers the LP's own
/// feasibility tolerance and the tolerance on "opposite" normals.
const PRUNE_SLACK: f64 = 1e-6;

type ExactCandidate = (usize, Vec<OrientCandidate>);

/// The region of the exact search and the opposite plane pairs of it (the pruning bound; no
/// pairs turn the pruning off).
#[derive(Clone, Copy)]
struct OrientRegion<'a> {
    region: &'a [(DVec3, f64)],
    pairs: &'a [(usize, usize)],
}

/// A non-convex rough solid and the clearance a stone keeps from its surface.
///
/// The fit works inside the convex region (the rough's hull and cut planes); with a mesh
/// it also verifies every stone it would accept against the mesh and shrinks or drops
/// the ones that reach into air (a cutting-plane loop over the triangles that block it).
#[derive(Debug, Clone, Copy)]
pub struct FitMesh<'a> {
    /// The rough's mesh, in the frame of the region.
    pub mesh: &'a RoughMesh,
    /// Skin plus allowance in mm: the clearance between a stone and the surface.
    pub inset_mm: f64,
}

/// How one design's poses are checked against the rough's mesh.
enum Check<'a> {
    /// There is no mesh: the convex region is all there is.
    Off,
    /// Every pose that would be accepted is verified.
    On(StoneGuard<'a>),
    /// There is a mesh but the design's outline spans no volume, so a pose cannot be
    /// verified: the design gets no fit.
    Unfit,
}

impl<'a> Check<'a> {
    /// The check of `hull` against `mesh`.
    fn of(mesh: Option<FitMesh<'a>>, hull: &DesignHull) -> Self {
        mesh.map_or(Self::Off, |mesh| {
            StoneGuard::new(mesh, &hull.vertices).map_or(Self::Unfit, Self::On)
        })
    }

    /// The guard, `None` when there is no mesh (or the design is unfit).
    const fn guard(&self) -> Option<&StoneGuard<'a>> {
        match self {
            Self::On(guard) => Some(guard),
            Self::Off | Self::Unfit => None,
        }
    }

    const fn is_unfit(&self) -> bool {
        matches!(self, Self::Unfit)
    }
}

/// A design's convex outline for exact single-stone fitting.
///
/// Outline vertices in the caliper frame, centred on the bounding box, with the design's volume
/// and caliper width, all in model units.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DesignHull {
    /// The design's library entry ID.
    pub entry_id: i64,
    /// Convex outline vertices in model units, centered at the bounding-box center.
    pub vertices: Vec<[f64; 3]>,
    /// Design volume in model units cubed.
    pub volume: f64,
    /// Caliper width in model units.
    pub width: f64,
}

/// Where one stone sits. `axes[1]` is the table normal.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StonePose {
    /// Caliper-frame origin in the rough frame in mm.
    pub center_mm: [f64; 3],
    /// Three unit vectors: the caliper frame's x, y, z axes in the rough frame.
    /// `axes[1]` is the table normal.
    pub axes: [[f64; 3]; 3],
    /// Millimetres per model unit.
    pub mm_per_unit: f64,
}

/// One design's best single-stone fit.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SingleFit {
    /// The design's library entry ID.
    pub entry_id: i64,
    /// Spatial placement of the stone in the rough.
    pub pose: StonePose,
    /// Finished volume in mm^3.
    pub volume_mm3: f64,
    /// Finished weight in carats.
    pub carat: f64,
}

/// Stages of single-stone fitting for progress reporting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitStage {
    /// Coarse screening of all candidate designs using proxy hulls.
    Screen,
    /// Exact search over fine orientation grid for shortlisted designs.
    Exact,
    /// Local continuous polishing of top orientations.
    Polish,
}

/// Whether `hull` describes a solid the fit can work with: at least one vertex, all
/// coordinates finite, and a finite, positive volume and width.
///
/// A design failing this scores `0.0` in screening and never gets a fit; it is not an
/// error, because a catalogue may well hold a design whose outline could not be measured.
fn usable_hull(hull: &DesignHull) -> bool {
    !hull.vertices.is_empty()
        && hull
            .vertices
            .iter()
            .flatten()
            .all(|coord| coord.is_finite())
        && hull.volume.is_finite()
        && hull.volume > 0.0
        && hull.width.is_finite()
        && hull.width > 0.0
}

/// The best single-stone fit of every design in `hulls` inside `region` (already inset by
/// skin + allowance), best first, at most `keep` results. `None` when cancelled.
///
/// This is [`screen_designs`], [`shortlist`], [`fit_shortlisted`] and [`merge_fits`] run in
/// sequence over all of `hulls`.
pub fn fit_single_stones(
    region: &[(DVec3, f64)],
    coarse_region: &[(DVec3, f64)],
    hulls: &[DesignHull],
    settings: &PlanSettings,
    keep: usize,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<SingleFit>> {
    fit_single_stones_with(
        region,
        coarse_region,
        hulls,
        settings,
        keep,
        None,
        on_progress,
    )
}

/// [`fit_single_stones`] for a rough that may have a non-convex `mesh`.
///
/// Every stone it returns lies in the mesh's material, `mesh.inset_mm` clear of its surface (see
/// [`fit_shortlisted_with`]). With `None` it is [`fit_single_stones`], bit for bit.
pub fn fit_single_stones_with(
    region: &[(DVec3, f64)],
    coarse_region: &[(DVec3, f64)],
    hulls: &[DesignHull],
    settings: &PlanSettings,
    keep: usize,
    mesh: Option<FitMesh<'_>>,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<SingleFit>> {
    let input = FitInput {
        region,
        coarse_region,
        hulls,
        settings,
        keep,
        mesh,
    };
    let fits = fit_pass(&input, &ruled::FitPass::Plain, on_progress)?;
    Some(merge_fits(fits, keep))
}

/// Scores every design in `hulls` against `coarse_region`.
///
/// The score is the volume of the largest copy of the design that the screening found in
/// the coarse region, returned as `(entry_id, volume_mm3)` in the order of `hulls`. A
/// design that does not fit at all, or whose outline is unusable, scores `0.0`. `None` when
/// cancelled.
///
/// The orientations are searched with the design's 26-point proxy (the extreme vertices
/// along 26 fixed directions), which is cheap but sits inside the design and so fits
/// larger than the design does. The best orientation of each of the [`SCREEN_REFINE`]
/// best basins is therefore evaluated again with the full outline, and the score is
/// `k^3 * volume` of the best of those: the volume of a stone that really fits, never the
/// inflated proxy figure. The orientation table is the octahedral grid plus the proxy's own
/// directions ([`screening_orientations`]).
///
/// The score of a design depends only on that design and the region, so the scores of
/// several chunks can simply be concatenated.
pub fn screen_designs(
    coarse_region: &[(DVec3, f64)],
    hulls: &[DesignHull],
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<(i64, f64)>> {
    screen_designs_in_mesh(coarse_region, hulls, None, on_progress)
}

/// [`screen_designs`] for a rough that may have a non-convex `mesh`.
///
/// The proxy search that finds the basins is unchanged (it only ranks orientations); the
/// full-outline evaluation that decides the score is checked against the mesh, so the
/// score is the volume of a stone that lies in the material. With `None` it is
/// [`screen_designs`], bit for bit.
pub fn screen_designs_in_mesh(
    coarse_region: &[(DVec3, f64)],
    hulls: &[DesignHull],
    mesh: Option<FitMesh<'_>>,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<(i64, f64)>> {
    screen_designs_over(
        coarse_region,
        hulls,
        mesh,
        &screening_orientations(),
        Objective::Volume,
        on_progress,
    )
}

/// [`screen_designs_in_mesh`] over the orientation table `screen_orients` (the rule-restricted fit
/// passes its own, see `ruled`), ranking poses by `objective`: the score is then the volume, or
/// for a scored pass the volume times the rule's factor.
fn screen_designs_over(
    coarse_region: &[(DVec3, f64)],
    hulls: &[DesignHull],
    mesh: Option<FitMesh<'_>>,
    screen_orients: &[orient::Orientation],
    objective: Objective<'_>,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<(i64, f64)>> {
    let total_hulls = hulls.len();
    if !on_progress(PlanProgress::Fit {
        stage: FitStage::Screen,
        done: 0,
        total: total_hulls,
    }) {
        return None;
    }

    let mut workspace = SupportWorkspace::new(coarse_region.len());
    let mut scores = Vec::with_capacity(total_hulls);
    for (hull_idx, hull) in hulls.iter().enumerate() {
        let score = screening_score(
            hull,
            screen_orients,
            coarse_region,
            &mut workspace,
            (mesh, objective),
        );
        scores.push((hull.entry_id, score));

        if !on_progress(PlanProgress::Fit {
            stage: FitStage::Screen,
            done: hull_idx + 1,
            total: total_hulls,
        }) {
            return None;
        }
    }
    Some(scores)
}

/// The screening score of one design: see [`screen_designs`].
fn screening_score(
    hull: &DesignHull,
    orients: &[orient::Orientation],
    coarse_region: &[(DVec3, f64)],
    workspace: &mut SupportWorkspace,
    (mesh, objective): (Option<FitMesh<'_>>, Objective<'_>),
) -> f64 {
    if !usable_hull(hull) {
        return 0.0;
    }
    let check = Check::of(mesh, hull);
    if check.is_unfit() {
        return 0.0;
    }
    let proxy_verts = compute_proxy_vertices(&hull.vertices);

    let mut basins: Vec<OrientCandidate> = Vec::with_capacity(SCREEN_REFINE + 1);
    for orient in orients {
        let weight = objective.scored_weight(&orient.axes);
        if weight == Some(0.0) {
            continue;
        }
        if let Some((k, center)) = workspace.evaluate(&orient.axes, coarse_region, &proxy_verts)
            && k > 0.0
        {
            let candidate = OrientCandidate::new(k, weight, orient.quat, center);
            insert_candidate(&mut basins, candidate, SCREEN_REFINE);
        }
    }

    let mut best_key = 0.0_f64;
    for basin in &basins {
        let axes = basin.quat.columns();
        let fit = match check.guard() {
            Some(guard) => workspace.evaluate_in_mesh(&axes, coarse_region, &hull.vertices, guard),
            None => workspace.evaluate(&axes, coarse_region, &hull.vertices),
        };
        if let Some((k, _)) = fit {
            let key = objective.key(k, &axes);
            if key > best_key {
                best_key = key;
            }
        }
    }
    best_key * best_key * best_key * hull.volume
}

/// Picks the designs that get an exact search from the scores of ALL designs.
///
/// `scores` are `(entry_id, volume)` pairs: the pass's screening values, the volume, or the
/// volume times the factor of a Preferred rule's scored pass. The best `max(48, 4 * keep)` by volume
/// are chosen (descending, ties by ascending `entry_id`), or all of them when there
/// are fewer. Returned best first.
///
/// The cut-off is over the whole candidate set, so a caller that screened in chunks must
/// concatenate every chunk's scores before calling this.
#[must_use]
pub fn shortlist(scores: &[(i64, f64)], keep: usize) -> Vec<i64> {
    if keep == 0 {
        return Vec::new();
    }
    let cap = keep.saturating_mul(4).max(SHORTLIST_MIN).min(scores.len());
    let mut ranked = scores.to_vec();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.into_iter().take(cap).map(|(id, _)| id).collect()
}

/// Runs the exact orientation search and the polish for every design in `hulls` (normally
/// the shortlisted designs of one chunk) inside `region`.
///
/// Returns one [`SingleFit`] per design that fits with at least the minimum width, in the
/// order of `hulls`, not ranked and not truncated; [`merge_fits`] ranks and truncates.
/// `None` when cancelled.
///
/// Besides one [`PlanProgress::Fit`] event per finished design, the exact stage reports
/// one with `done == 0` every `POLL_EVERY` orientations of a design, so a cancel is seen
/// within a fraction of a design. Such an event does not advance the stage.
pub fn fit_shortlisted(
    region: &[(DVec3, f64)],
    hulls: &[DesignHull],
    settings: &PlanSettings,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<SingleFit>> {
    fit_shortlisted_with(region, hulls, settings, None, on_progress)
}

/// [`fit_shortlisted`] for a rough that may have a non-convex `mesh`.
///
/// The LP of an orientation is solved against the convex region as before. A result that
/// would enter the held basins (exact stage) or improve the polish is then verified
/// against the mesh by a cutting-plane loop (each round adds one blocking wall at the centre,
/// at most `MESH_ROUNDS` rounds) and replaced by the verified, smaller pose, or dropped.
/// Every fit returned therefore lies in the material, `mesh.inset_mm` clear of the surface;
/// near a notch it may be smaller than the best possible. With `None` it is
/// [`fit_shortlisted`], bit for bit.
pub fn fit_shortlisted_with(
    region: &[(DVec3, f64)],
    hulls: &[DesignHull],
    settings: &PlanSettings,
    mesh: Option<FitMesh<'_>>,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<SingleFit>> {
    let limits = FitLimits {
        mesh,
        cone: None,
        objective: Objective::Volume,
    };
    fit_shortlisted_over(
        region,
        hulls,
        settings,
        &generate_orientations(EXACT_LEVEL, EXACT_SPINS),
        limits,
        on_progress,
    )
}

/// [`fit_shortlisted_with`] over the orientation table `exact_orients`, under `limits`: the
/// polish is kept inside the cone when there is one (a Required rule's fit, see `ruled`), and
/// poses are ranked by the objective of the limits.
fn fit_shortlisted_over(
    region: &[(DVec3, f64)],
    hulls: &[DesignHull],
    settings: &PlanSettings,
    exact_orients: &[orient::Orientation],
    limits: FitLimits<'_>,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<SingleFit>> {
    let pairs = opposite_pairs(region);
    let mut workspace = SupportWorkspace::new(region.len());

    let exact_candidates = exact_search(
        hulls,
        exact_orients,
        OrientRegion {
            region,
            pairs: &pairs,
        },
        &mut workspace,
        limits,
        on_progress,
    )?;
    polish_exact_candidates(
        hulls,
        exact_candidates,
        region,
        settings,
        &mut workspace,
        limits,
        on_progress,
    )
}

/// Ranks `fits` by finished volume (descending, ties by ascending `entry_id`) and keeps the
/// best `keep`.
#[must_use]
pub fn merge_fits(mut fits: Vec<SingleFit>, keep: usize) -> Vec<SingleFit> {
    fits.sort_by(|fit_a, fit_b| {
        fit_b
            .volume_mm3
            .total_cmp(&fit_a.volume_mm3)
            .then(fit_a.entry_id.cmp(&fit_b.entry_id))
    });
    fits.truncate(keep);
    fits
}

fn exact_search(
    hulls: &[DesignHull],
    exact_orients: &[orient::Orientation],
    space: OrientRegion<'_>,
    workspace: &mut SupportWorkspace,
    limits: FitLimits<'_>,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<ExactCandidate>> {
    let mesh = limits.mesh;
    let exact_total = hulls.len();
    if !on_progress(PlanProgress::Fit {
        stage: FitStage::Exact,
        done: 0,
        total: exact_total,
    }) {
        return None;
    }

    let mut exact_candidates = Vec::with_capacity(exact_total);
    for (hull_idx, hull) in hulls.iter().enumerate() {
        let check = Check::of(mesh, hull);
        let basins = if usable_hull(hull) && !check.is_unfit() {
            let mut poll = || {
                on_progress(PlanProgress::Fit {
                    stage: FitStage::Exact,
                    done: 0,
                    total: exact_total,
                })
            };
            let (basins, _solves) = search_orientations(
                hull,
                exact_orients,
                space,
                workspace,
                check.guard(),
                limits.objective,
                &mut poll,
            )?;
            basins
        } else {
            Vec::new()
        };

        exact_candidates.push((hull_idx, basins));

        if !on_progress(PlanProgress::Fit {
            stage: FitStage::Exact,
            done: hull_idx + 1,
            total: exact_total,
        }) {
            return None;
        }
    }
    Some(exact_candidates)
}

/// The best orientation of each of the best [`TOP_KEEP`] basins of `hull` over `orients`,
/// best first, and the number of LPs solved. `None` when `poll` (asked every
/// [`POLL_EVERY`] orientations) says to stop. Orientations are ranked by their key under
/// `objective` (the scale for the volume objective, the scale times the weight of a scored
/// one); a scored pass skips an orientation of weight zero before its LP is prepared.
///
/// Once [`TOP_KEEP`] basins are held, an orientation whose key bound (the scale bound, see
/// [`SupportWorkspace::scale_bound`], times the weight for a scored pass, with
/// [`PRUNE_SLACK`]) does not exceed the key of the worst held basin is skipped without solving
/// its LP. The result is bit-identical to solving every LP: such an orientation's key is at
/// most its bound (the scale is at most the scale bound, and the weight is not negative), and
/// [`insert_candidate`] ignores a candidate that does not beat the worst held key, whether
/// or not it lies in a held basin. For the volume objective the key is the scale and the bound
/// is not multiplied. Passing no `pairs` turns the pruning off.
///
/// With a `guard` (a rough with a mesh) the pruning stays valid: a verified scale is at most
/// the LP's. The mesh check is spent only on a result that would enter the held basins
/// (see [`would_enter`]); it is replaced by the verified pose (its key recomputed from the
/// verified scale), or skipped when none exists.
fn search_orientations(
    hull: &DesignHull,
    orients: &[orient::Orientation],
    space: OrientRegion<'_>,
    workspace: &mut SupportWorkspace,
    guard: Option<&StoneGuard<'_>>,
    objective: Objective<'_>,
    poll: &mut dyn FnMut() -> bool,
) -> Option<(Vec<OrientCandidate>, usize)> {
    let OrientRegion { region, pairs } = space;
    let mut basins: Vec<OrientCandidate> = Vec::with_capacity(TOP_KEEP + 1);
    let mut solves = 0_usize;
    for (index, orient) in orients.iter().enumerate() {
        if index > 0 && index % POLL_EVERY == 0 && !poll() {
            return None;
        }
        let weight = objective.scored_weight(&orient.axes);
        if weight == Some(0.0) {
            continue;
        }
        if !workspace.prepare(&orient.axes, region, &hull.vertices) {
            continue;
        }
        if basins.len() >= TOP_KEEP
            && let Some(worst) = basins.last()
        {
            let mut bound = workspace.scale_bound(pairs);
            if let Some(weight) = weight {
                bound *= weight;
            }
            if bound.mul_add(PRUNE_SLACK, bound) <= worst.key {
                continue;
            }
        }
        solves += 1;
        if let Some((mut k, mut center)) = workspace.solve()
            && k > 0.0
        {
            if let Some(guard) = guard {
                let candidate = OrientCandidate::new(k, weight, orient.quat, center);
                if !would_enter(&basins, candidate, TOP_KEEP) {
                    continue;
                }
                let Some(verified) =
                    workspace.verify_in_mesh(&orient.axes, &hull.vertices, guard, (k, center))
                else {
                    continue;
                };
                (k, center) = verified;
            }
            let candidate = OrientCandidate::new(k, weight, orient.quat, center);
            insert_candidate(&mut basins, candidate, TOP_KEEP);
        }
    }
    Some((basins, solves))
}

fn polish_exact_candidates(
    hulls: &[DesignHull],
    exact_candidates: Vec<ExactCandidate>,
    region: &[(DVec3, f64)],
    settings: &PlanSettings,
    workspace: &mut SupportWorkspace,
    limits: FitLimits<'_>,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<SingleFit>> {
    let mesh = limits.mesh;
    let polish_total = exact_candidates.len();
    if !on_progress(PlanProgress::Fit {
        stage: FitStage::Polish,
        done: 0,
        total: polish_total,
    }) {
        return None;
    }

    let mut fits = Vec::new();
    for (p_idx, (hull_idx, basins)) in exact_candidates.into_iter().enumerate() {
        let hull = &hulls[hull_idx];
        let check = Check::of(mesh, hull);
        let mut best_fit: Option<(f64, [f64; 3], Quat, f64)> = None;

        for basin in basins {
            let (k_pol, t_pol, q_pol, key_pol) = polish_orientation(
                basin.quat,
                basin.k,
                basin.center,
                &hull.vertices,
                region,
                workspace,
                PoseLimits {
                    guard: check.guard(),
                    cone: limits.cone,
                    objective: limits.objective,
                },
            );
            if best_fit.as_ref().is_none_or(|(_, _, _, bk)| key_pol > *bk) {
                best_fit = Some((k_pol, t_pol, q_pol, key_pol));
            }
        }

        if let Some((k, center_mm, best_q, _)) = best_fit {
            let stone_width = k * hull.width;
            if stone_width >= settings.min_width_mm {
                let volume_mm3 = k * k * k * hull.volume;
                let carat = carat_weight(volume_mm3, settings.specific_gravity);
                let axes = best_q.columns();
                fits.push(SingleFit {
                    entry_id: hull.entry_id,
                    pose: StonePose {
                        center_mm,
                        axes,
                        mm_per_unit: k,
                    },
                    volume_mm3,
                    carat,
                });
            }
        }

        if !on_progress(PlanProgress::Fit {
            stage: FitStage::Polish,
            done: p_idx + 1,
            total: polish_total,
        }) {
            return None;
        }
    }
    Some(fits)
}
