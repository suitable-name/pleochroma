//! The exact single-stone fit under an orientation rule, and the one-pose re-scale behind
//! "Free Orientation".
//!
//! # The rule in the search
//!
//! `fit/orient.rs` is the only orientation search of the planner, so the rule reaches it here:
//!
//! - **Required**: the orientation tables are filtered to the cone of the rule BEFORE the spins
//!   (a table direction is kept or dropped as a whole, the order of the rest is unchanged, so
//!   the result is deterministic), and the polish rejects every step that leaves the cone.
//! - **Preferred**: the cone pass and a scored pass over every orientation that ranks poses,
//!   basins and designs by `volume * factor` in every stage (screening, shortlist, exact search,
//!   polish); a pose in the penalty zone past the tolerance is searched too. The cone pass is
//!   the cone of the rule at its tolerance, a small part of the orientations, so it is cheap; it
//!   also gives a tight cone the table directions the coarse grid lacks. Per design the pose
//!   with the larger `volume * factor` is kept, and designs are ranked by that value
//!   ([`merge_fits_scored`]). A pose inside the tolerance has factor 1, so the cone fit competes
//!   at its true volume against a larger fit that pays the penalty.
//!
//! With no rule every entry point here is the plain fit, bit for bit.

use glam::DVec3;

use super::{
    Check, DesignHull, FitMesh, SingleFit, StonePose, fit_shortlisted_over, merge_fits,
    objective::Objective,
    orient::{
        Orientation, SCREEN_SPINS, generate_orientations, orientations_for, screening_orientations,
    },
    screen_designs_over, shortlist,
    support::{StoneGuard, SupportWorkspace},
    usable_hull,
};
use crate::{
    rough_plan::{
        orientation::{ResolvedRule, RuleHold},
        types::{PlanProgress, PlanSettings},
    },
    yield_metrics::carat_weight,
};

/// What a fit must satisfy besides the convex region: the rough's mesh and, for a rule-restricted
/// fit, the cone of its Required orientation rule; and what it maximises.
#[derive(Clone, Copy)]
pub(super) struct FitLimits<'a> {
    /// The rough's mesh, when it is not convex.
    pub(super) mesh: Option<FitMesh<'a>>,
    /// The cone a pose must stay in.
    pub(super) cone: Option<&'a ResolvedRule>,
    /// What the search ranks poses by.
    pub(super) objective: Objective<'a>,
}

/// What one pose must satisfy while it is polished: the mesh guard of its design and the cone;
/// and what the polish maximises.
#[derive(Clone, Copy)]
pub(super) struct PoseLimits<'a, 'g> {
    /// The mesh check of the design.
    pub(super) guard: Option<&'a StoneGuard<'g>>,
    /// The cone a pose must stay in.
    pub(super) cone: Option<&'a ResolvedRule>,
    /// What the polish ranks poses by.
    pub(super) objective: Objective<'a>,
}

impl PoseLimits<'_, '_> {
    /// Whether a pose with caliper-frame `axes` stays inside the cone (always, without one).
    ///
    /// The pose is judged as it is: an exact fit has one pose and is delivered in it.
    pub(super) fn allows(&self, axes: &[[f64; 3]; 3]) -> bool {
        self.cone
            .is_none_or(|rule| rule.factor_for_exact_axes(axes) > 0.0)
    }
}

/// What a single-stone fit is given: the regions, the designs, the settings, the number of fits
/// wanted and the rough's mesh.
#[derive(Debug, Clone, Copy)]
pub struct FitInput<'a> {
    /// The rough's usable region for the exact stage, already inset by skin and allowance.
    pub region: &'a [(DVec3, f64)],
    /// The coarse region for screening.
    pub coarse_region: &'a [(DVec3, f64)],
    /// The designs.
    pub hulls: &'a [DesignHull],
    /// The planner's settings.
    pub settings: &'a PlanSettings,
    /// The number of fits the caller keeps at the end (the shortlist is sized from it).
    pub keep: usize,
    /// The rough's mesh, when it is not convex.
    pub mesh: Option<FitMesh<'a>>,
}

/// Spins around a table normal the top-up of a rule with an azimuth target takes: about 1.4
/// degrees apart, so a tight azimuth tolerance still finds a spin inside it. A power of two, as
/// every spin count is (`unit_circle` builds the spins by halving angles).
const AZIMUTH_TOP_UP_SPINS: usize = 256;
const _: () = assert!(AZIMUTH_TOP_UP_SPINS.is_power_of_two() && AZIMUTH_TOP_UP_SPINS <= 1024);

/// Fewer distinct table directions than this inside a cone count as "too few": the table is
/// topped up with the rule's own table normals.
const MIN_TABLE_DIRECTIONS: usize = 16;

/// The number of distinct table directions (runs of equal table normals) in `orients`.
pub(super) fn table_direction_count(orients: &[Orientation]) -> usize {
    let mut directions = 0;
    let mut previous: Option<[f64; 3]> = None;
    for orient in orients {
        if previous != Some(orient.axes[1]) {
            directions += 1;
            previous = Some(orient.axes[1]);
        }
    }
    directions
}

/// Whether a table with `directions` distinct table directions is too small for the search and
/// is topped up (fewer than [`MIN_TABLE_DIRECTIONS`]; a count of directions, whatever the spins).
pub(super) const fn table_is_starved(directions: usize) -> bool {
    directions < MIN_TABLE_DIRECTIONS
}

/// `orients` (a table of `spins` spins per table direction) without the orientations the rule's
/// cone does not allow (order kept).
///
/// A coarse table may have almost no direction inside a tight cone (a few degrees wide): when
/// fewer than [`MIN_TABLE_DIRECTIONS`] distinct table directions are left, the orientations of the rule's
/// own table normals (`ResolvedRule::table_directions`) that stay in the cone are appended, so the
/// shortlist and the exact fit are never starved of a pose the rule allows.
pub(super) fn within_cone(
    mut orients: Vec<Orientation>,
    cone: &ResolvedRule,
    spins: usize,
) -> Vec<Orientation> {
    orients.retain(|orient| cone.factor_for_exact_axes(&orient.axes) > 0.0);
    if table_is_starved(table_direction_count(&orients)) {
        let top_up_spins = if cone.needs_azimuth() {
            spins.max(AZIMUTH_TOP_UP_SPINS)
        } else {
            spins
        };
        let mut extra = orientations_for(&cone.table_directions(), top_up_spins);
        extra.retain(|orient| cone.factor_for_exact_axes(&orient.axes) > 0.0);
        if !cone.needs_azimuth() {
            // Tilt rules ignore the spin: a normal the table already has adds nothing.
            let has = |orient: &Orientation, known: &[Orientation]| {
                known.iter().any(|other| other.axes[1] == orient.axes[1])
            };
            extra.retain(|orient| !has(orient, &orients));
        }
        orients.extend(extra);
    }
    orients
}

/// One pass of the fit of a design under an orientation rule.
///
/// A pass differs in the orientations it searches and in what it ranks poses by (volume or
/// volume times the rule's factor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FitPass {
    /// Every orientation, ranked by volume: the plain fit, bit for bit.
    Plain,
    /// The cone of a Required rule (the rule held as Required), ranked by volume; the polish
    /// stays inside the cone.
    Cone(ResolvedRule),
    /// Every orientation, ranked by `volume * factor` of the Preferred rule in every stage
    /// (screening, shortlist, exact search, polish), so a pose in the penalty zone is searched.
    Scored(ResolvedRule),
}

impl FitPass {
    /// The cone the pass stays in, if it is a cone pass.
    const fn cone(&self) -> Option<&ResolvedRule> {
        match self {
            Self::Cone(cone) => Some(cone),
            Self::Plain | Self::Scored(_) => None,
        }
    }

    /// What the pass ranks poses by.
    const fn objective(&self) -> Objective<'_> {
        match self {
            Self::Scored(rule) => Objective::Scored(rule),
            Self::Plain | Self::Cone(_) => Objective::Volume,
        }
    }
}

/// One fit pass: screening, shortlist and exact fit with polish of every design of
/// `input.hulls` under `pass` ([`FitPass::Plain`] is the plain fit, bit for bit).
///
/// The fits are one per design that fits, not ranked and not cut to `input.keep`: the caller
/// merges them ([`merge_fits`], or [`merge_fits_scored`] for a Preferred rule, which must see
/// every fit of every pass before it cuts).
pub(super) fn fit_pass(
    input: &FitInput<'_>,
    pass: &FitPass,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<SingleFit>> {
    if input.hulls.is_empty() || input.keep == 0 {
        return Some(Vec::new());
    }
    let scores = screen_designs_for_pass(
        input.coarse_region,
        input.hulls,
        input.mesh,
        pass,
        on_progress,
    )?;
    let mut chosen = shortlist(&scores, input.keep);
    chosen.sort_unstable();
    let subset: Vec<DesignHull> = input
        .hulls
        .iter()
        .filter(|hull| chosen.binary_search(&hull.entry_id).is_ok())
        .cloned()
        .collect();
    fit_shortlisted_for_pass(
        input.region,
        &subset,
        input.settings,
        input.mesh,
        pass,
        on_progress,
    )
}

/// The fits of a pass of a rule of `rule`, cut to `keep`, as a chunk of the parallel fit joins
/// them (see [`merge_rule_passes`]).
///
/// A Preferred rule ranks by `volume * factor`, which no pass can know alone: a pass is kept
/// whole (sorted by volume) so that [`merge_rule_passes`] cuts once, after scoring. Any other
/// rule, or none, is [`merge_fits`].
#[must_use]
pub fn merge_pass_fits(
    rule: Option<&ResolvedRule>,
    fits: Vec<SingleFit>,
    keep: usize,
) -> Vec<SingleFit> {
    if rule.is_some_and(ResolvedRule::is_preferred) {
        merge_fits(fits, usize::MAX)
    } else {
        merge_fits(fits, keep)
    }
}

/// The orientation passes a design under `rule` is fitted with.
///
/// Each pass is a [`FitPass`]: no rule is one plain pass, a Required rule one pass in its cone
/// (the rule at its tolerance), a Preferred rule the pass in its cone and a scored pass over
/// every orientation. [`fit_single_stones_ruled`] runs exactly these; the parallel fit of the
/// window runs them chunk by chunk with [`screen_designs_for_pass`] and
/// [`fit_shortlisted_for_pass`] and joins the passes with [`merge_rule_passes`].
#[must_use]
pub fn rule_passes(rule: Option<&ResolvedRule>) -> Vec<FitPass> {
    rule.map_or_else(
        || vec![FitPass::Plain],
        |rule| match rule.hold {
            RuleHold::Required => vec![FitPass::Cone(rule.as_required())],
            RuleHold::Preferred { .. } => {
                vec![FitPass::Cone(rule.as_required()), FitPass::Scored(*rule)]
            }
        },
    )
}

/// [`screen_designs_in_mesh`](super::screen_designs_in_mesh) under `pass`: restricted to the cone
/// of a cone pass, ranking poses by `volume * factor` in a scored pass.
///
/// The plain pass is the plain screening. The scores of several chunks of designs can be
/// concatenated.
#[must_use]
pub fn screen_designs_for_pass(
    coarse_region: &[(DVec3, f64)],
    hulls: &[DesignHull],
    mesh: Option<FitMesh<'_>>,
    pass: &FitPass,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<(i64, f64)>> {
    let table = pass.cone().map_or_else(screening_orientations, |cone| {
        within_cone(screening_orientations(), cone, SCREEN_SPINS)
    });
    screen_designs_over(
        coarse_region,
        hulls,
        mesh,
        &table,
        pass.objective(),
        on_progress,
    )
}

/// [`fit_shortlisted_with`](super::fit_shortlisted_with) under `pass`.
///
/// The plain pass is the plain exact fit; with a cone the polish stays in it too; a scored pass
/// searches and polishes by `volume * factor`. The fits of several chunks can be concatenated.
#[must_use]
pub fn fit_shortlisted_for_pass(
    region: &[(DVec3, f64)],
    hulls: &[DesignHull],
    settings: &PlanSettings,
    mesh: Option<FitMesh<'_>>,
    pass: &FitPass,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<SingleFit>> {
    let table = generate_orientations(super::EXACT_LEVEL, super::EXACT_SPINS);
    let table = match pass.cone() {
        Some(cone) => within_cone(table, cone, super::EXACT_SPINS),
        None => table,
    };
    let limits = FitLimits {
        mesh,
        cone: pass.cone(),
        objective: pass.objective(),
    };
    fit_shortlisted_over(region, hulls, settings, &table, limits, on_progress)
}

/// Joins the fits of the passes of [`rule_passes`] into the result of the rule.
///
/// `passes[i]` holds the merged fits of pass `i`: at most `keep` each for a Required rule or no
/// rule, every fit of the pass for a Preferred rule (use [`merge_pass_fits`] to merge the chunks
/// of a pass). The one pass stands as it is, the two passes of a Preferred rule are joined by
/// `volume * factor` and cut to `keep` once, as [`fit_single_stones_ruled`] does.
#[must_use]
pub fn merge_rule_passes(
    rule: Option<&ResolvedRule>,
    passes: Vec<Vec<SingleFit>>,
    keep: usize,
) -> Vec<SingleFit> {
    match rule {
        Some(rule) if rule.is_preferred() => {
            let own = *rule;
            merge_fits_scored(passes.into_iter().flatten().collect(), keep, &move |_| {
                Some(own)
            })
        }
        _ => passes.into_iter().flatten().collect(),
    }
}

/// The value a fit counts for in the ranking: its volume times the rule's factor for its pose
/// (an exact fit is judged in the pose it is delivered in).
fn scored_volume(fit: &SingleFit, rule: Option<&ResolvedRule>) -> f64 {
    fit.volume_mm3 * rule.map_or(1.0, |rule| rule.factor_for_exact_axes(&fit.pose.axes))
}

/// Orders two poses by their numbers, the last key of a ranking so that equal values rank the
/// same whatever order the fits arrive in.
fn pose_order(a: &StonePose, b: &StonePose) -> std::cmp::Ordering {
    let key = |pose: &StonePose| {
        let mut out = [0.0; 13];
        out[..3].copy_from_slice(&pose.center_mm);
        for (slot, axis) in out[3..12].as_chunks_mut::<3>().0.iter_mut().zip(&pose.axes) {
            slot.copy_from_slice(axis);
        }
        out[12] = pose.mm_per_unit;
        out
    };
    key(a)
        .iter()
        .zip(key(b))
        .map(|(x, y)| x.total_cmp(&y))
        .find(|order| order.is_ne())
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// Keeps the best fit of every design and ranks the designs by it, best first.
///
/// The value of a fit is its `volume * factor` of its rule (`rule_of` gives the rule of an entry
/// id); ties go by ascending `entry_id`; at most `keep` fits. The fits keep their true volume and
/// carat.
#[must_use]
pub fn merge_fits_scored(
    fits: Vec<SingleFit>,
    keep: usize,
    rule_of: &dyn Fn(i64) -> Option<ResolvedRule>,
) -> Vec<SingleFit> {
    let mut scored: Vec<(f64, SingleFit)> = fits
        .into_iter()
        .map(|fit| (scored_volume(&fit, rule_of(fit.entry_id).as_ref()), fit))
        .collect();
    // Best of each design first, so the dedup below keeps it.
    scored.sort_by(|(a, fit_a), (b, fit_b)| {
        fit_a
            .entry_id
            .cmp(&fit_b.entry_id)
            .then(b.total_cmp(a))
            .then(fit_b.volume_mm3.total_cmp(&fit_a.volume_mm3))
            .then_with(|| pose_order(&fit_a.pose, &fit_b.pose))
    });
    scored.dedup_by(|later, earlier| later.1.entry_id == earlier.1.entry_id);
    scored
        .sort_by(|(a, fit_a), (b, fit_b)| b.total_cmp(a).then(fit_a.entry_id.cmp(&fit_b.entry_id)));
    scored.truncate(keep);
    scored.into_iter().map(|(_, fit)| fit).collect()
}

/// [`fit_single_stones_with`](super::fit_single_stones_with) under one orientation `rule`.
///
/// It gives the best single-stone fit of each design of `input.hulls`, best first, at most
/// `input.keep` results. `None` when cancelled.
///
/// With `rule == None` this IS the plain fit. A Required rule fits inside its cone only; a
/// Preferred one runs the cone pass and the scored pass and keeps, per design, the pose with the
/// larger `volume * factor` (see the module documentation). The fits keep their true volume;
/// the ranking uses the value with the factor.
pub fn fit_single_stones_ruled(
    input: &FitInput<'_>,
    rule: Option<&ResolvedRule>,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<SingleFit>> {
    let Some(rule) = rule else {
        let fits = fit_pass(input, &FitPass::Plain, on_progress)?;
        return Some(merge_fits(fits, input.keep));
    };
    let restricted = fit_pass(input, &FitPass::Cone(rule.as_required()), on_progress)?;
    match rule.hold {
        RuleHold::Required => Some(merge_fits(restricted, input.keep)),
        RuleHold::Preferred { .. } => {
            // Neither pass is cut before the scored merge: a cut by raw volume could drop a
            // design that belongs in the top `keep` by `volume * factor`.
            let mut all = fit_pass(input, &FitPass::Scored(*rule), on_progress)?;
            all.extend(restricted);
            let own = *rule;
            Some(merge_fits_scored(all, input.keep, &move |_| Some(own)))
        }
    }
}

/// [`fit_single_stones_ruled`] when the designs have their own rules.
///
/// `rule_of` gives the resolved rule of an entry id. The designs are grouped by rule, in the order
/// of their first appearance, each group is fitted under its rule (a group is screened and
/// shortlisted on its own, so the shortlist's cut-off is per group), and the fits are merged by
/// `volume * factor`.
///
/// With one group, or with no rules at all, this is exactly [`fit_single_stones_ruled`].
pub fn fit_single_stones_by_rule(
    input: &FitInput<'_>,
    rule_of: &dyn Fn(i64) -> Option<ResolvedRule>,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<Vec<SingleFit>> {
    let mut groups: Vec<(Option<ResolvedRule>, Vec<DesignHull>)> = Vec::new();
    for hull in input.hulls {
        let rule = rule_of(hull.entry_id);
        match groups.iter_mut().find(|(known, _)| *known == rule) {
            Some((_, members)) => members.push(hull.clone()),
            None => groups.push((rule, vec![hull.clone()])),
        }
    }
    if let [(rule, members)] = groups.as_slice() {
        let own = FitInput {
            hulls: members,
            ..*input
        };
        return fit_single_stones_ruled(&own, rule.as_ref(), on_progress);
    }
    let mut all = Vec::new();
    for (rule, members) in &groups {
        let own = FitInput {
            hulls: members,
            ..*input
        };
        all.extend(fit_single_stones_ruled(&own, rule.as_ref(), on_progress)?);
    }
    Some(merge_fits_scored(all, input.keep, rule_of))
}

/// Whether `axes` are three finite unit vectors at right angles (to `1e-6`).
fn axes_are_orthonormal(axes: &[[f64; 3]; 3]) -> bool {
    const TOLERANCE: f64 = 1e-6;
    let dot = |a: &[f64; 3], b: &[f64; 3]| a[0].mul_add(b[0], a[1].mul_add(b[1], a[2] * b[2]));
    axes.iter().flatten().all(|value| value.is_finite())
        && (0..3).all(|i| {
            (dot(&axes[i], &axes[i]) - 1.0).abs() <= TOLERANCE
                && dot(&axes[i], &axes[(i + 1) % 3]).abs() <= TOLERANCE
        })
}

/// The largest stone of `hull` that fits `region` in the orientation `axes`: one scaling LP.
///
/// The axes are the caliper-frame axes in the rough frame, `axes[1]` the table normal. This is the
/// re-scale behind Free Orientation: the cutter turns the stone, the planner answers with the
/// stone's new size and position. With locked pieces, pass the region and mesh of the rough with
/// those pieces left out (`rough_with_locked_pieces`), so the stone keeps out of their shells.
///
/// `region` is the rough's usable region, already inset by skin and allowance (as
/// [`fit_single_stones`](super::fit_single_stones) takes it); with a `mesh` the stone is also
/// kept in the material of the mesh. `None` when the hull is not usable, the axes are not three
/// orthonormal vectors, nothing fits, or the stone would be narrower than the minimum width.
#[must_use]
pub fn rescale_pose(
    region: &[(DVec3, f64)],
    hull: &DesignHull,
    axes: [[f64; 3]; 3],
    settings: &PlanSettings,
    mesh: Option<FitMesh<'_>>,
) -> Option<SingleFit> {
    if !usable_hull(hull) || !axes_are_orthonormal(&axes) {
        return None;
    }
    let check = Check::of(mesh, hull);
    if check.is_unfit() {
        return None;
    }
    let mut workspace = SupportWorkspace::new(region.len());
    let (k, center_mm) = match check.guard() {
        Some(guard) => workspace.evaluate_in_mesh(&axes, region, &hull.vertices, guard),
        None => workspace.evaluate(&axes, region, &hull.vertices),
    }?;
    if k.is_nan() || k <= 0.0 || k * hull.width < settings.min_width_mm {
        return None;
    }
    let volume_mm3 = k * k * k * hull.volume;
    Some(SingleFit {
        entry_id: hull.entry_id,
        pose: StonePose {
            center_mm,
            axes,
            mm_per_unit: k,
        },
        volume_mm3,
        carat: carat_weight(volume_mm3, settings.specific_gravity),
    })
}
