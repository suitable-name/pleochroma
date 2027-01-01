//! "Retarget for material" -- proposing and applying a new set of facet angles when
//! a design's material changes.
//!
//! Pure Rust, no Slint types: [`build_proposal`] takes a `Design` and a resolved
//! target material and returns a [`RetargetProposal`] the dialog shows for review;
//! [`apply`] turns an accepted proposal into one validated `Edit::Batch` the caller
//! pushes through `History`, exactly like every other edit in this crate. Both are the
//! legacy, angle-only interface: they can only represent a change that keeps the
//! original meets WITHOUT moving any mast, so they refuse a design whose crown and
//! pavilion facets are pinned (every imported design). Those go through [`check`]
//! ([`check::check_retarget`]) and [`apply_with_anchors`], which carry the projected
//! masts too.
//!
//! The desktop dialog uses the richer pieces on top of that:
//!
//! - [`plan`]: [`build_shift_plan`] is the cheap synchronous half (how far the pavilion has
//!   to move, which tiers move, the guarded new angles, the per-row margin and risk).
//!   Nothing in it solves the design. [`build_plan`] is the same plan for the whole change
//!   of the critical angle.
//! - [`check`]: the half that needs a solved stone and runs on a worker thread. It
//!   seeds the masts so every facet turns about its girdle corners, projects that
//!   seed back onto the ORIGINAL meet network (the girdle keeps its outline and height),
//!   puts every tier that met a point back on it and refits the table and culet heights
//!   that do not meet a point, judges the result with [`validity`]'s gate and measures
//!   the optics ([`metrics`]). The web app reaches it through the solve Worker.
//! - [`anchors`]: [`apply_with_anchors`] turns a proposal plus the re-anchored masts
//!   into ONE undoable `Edit::Batch` (angles and masts together).
//! - [`search`] starts from the Shift result and searches eligible crown and pavilion
//!   angles, including pinned facets with measured hinges. It runs the validity gate on
//!   the ranked results. [`RetargetMode::Optimize`] is the angle-only path. It refuses
//!   explicit masts in scope and searches only the independent angles available to it.
//!
//! # The two algorithms
//!
//! - [`RetargetMode::Shift`] (default; [`build_proposal`] additionally requires the
//!   angle-only result to keep the original meets): every pavilion tier's angle moves by
//!   the same part of the change of the critical angle, and only as far as safety asks
//!   ([`plan::shift_part`]): until every pavilion facet has the margin over the target's
//!   critical angle it had, or 2 degrees of it. `retarget_angle_deg` is the whole change,
//!   which keeps every margin exactly; a move to a smaller critical angle needs none of
//!   it and changes no angle. Every crown tier moves by [`CrownShift`]'s policy -- by
//!   default it follows the pavilion's vertical stretch so the stone keeps its
//!   silhouette, with a fraction of the shift or the critical-angle ratio as opt-ins. A shifted angle
//!   never crosses the horizontal and stays within 1 to 89.5 degrees, never steeper than 89.5
//!   degrees unless it already was, and a facet at 89.5 degrees or steeper is not changed (see
//!   `pleochroma_cut_core::optics_hints::guard_retargeted_angle_deg`). Flat tiers (the
//!   table, the culet) are never changed: the plan lists them, the proposal does not.
//!   Girdle tiers are never touched -- not even listed: a tier at (or near)
//!   plus-or-minus 90 degrees from the girdle plane classifies as `Block::Girdle`,
//!   structural rather than optical.
//! - [`RetargetMode::Optimize`] searches from the original design against the target
//!   material under the grading tray with the strict Retarget preservation policy. This angle-only
//!   interface refuses pinned tiers because it cannot transport coordinated mast
//!   changes. The desktop uses [`search`] and carries the complete candidate state.
//!
//! # Why `apply` also takes the `Design`
//!
//! Apply checks the proposal's previous angles and validates the exact reconstructed
//! geometry against the current original before producing an undoable edit. Invalid
//! or stale rows fail explicitly. The desktop additionally retains the operation-start
//! baseline and design generation, including changes to otherwise untouched tiers.

use crate::{
    material_lookup::{MaterialProblem, StoneMaterial},
    rating::PreparedStone,
};
#[cfg(test)]
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma::{
    geometry::meet_solver::{Block, classify_blocks},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    AngleChange, Design, DesignSolveError, Edit, OptimizeConfig, OptimizeOptions, Risk,
    SearchHooks, critical_angle_deg, free_tier_indices_with, is_horizontal_angle,
};

pub mod anchors;
pub mod apply_batch;
pub mod check;
pub mod keep_meets;
pub mod look;
pub mod metrics;
pub mod plan;
pub mod refit;
pub mod search;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod test_fixtures;
#[cfg(test)]
mod tests;
pub mod validity;
pub mod view;

pub use anchors::{AnchorChange, apply_with_anchors};
pub use apply_batch::{retarget_edit, take_target_material};
pub use check::GirdleAllowance;
pub use plan::{PlanRow, PlanTarget, RetargetPlan, build_plan, build_shift_plan};

/// How a crown tier's angle follows the pavilion critical-angle shift.
///
/// There are three rules; when more than one is set the precedence is
/// `scale_by_ratio` > `follow_pavilion` > `fraction`.
///
/// - **Follow the pavilion** (`follow_pavilion`, the default): the pavilion's steeper or
///   shallower angle stretches the stone vertically at the girdle edge by
///   `s = tan(P') / tan(P)` (`P` the representative pavilion angle, `P'` its shifted
///   one). Every crown angle gets the same stretch, `theta' = atan(s * tan(theta))`, so the
///   stone keeps its silhouette (crown height against pavilion depth) and its table size.
///   A design without a pavilion, or one whose pavilion does not move, has `s = 1`.
/// - **Fraction** (`fraction`): the crown moves by that fraction of the same delta every
///   pavilion tier shifts by: `critical_angle_deg(n_to) - critical_angle_deg(n_from)` is
///   one constant number, not per-tier, because the margin-preserving shift formula
///   reduces to that constant added to `theta` regardless of a tier's starting angle.
///   `0.0` leaves the crown alone.
/// - **Ratio** (`scale_by_ratio`): scale the raw angle by the ratio of the two critical
///   angles: `theta' = theta * critical_angle_deg(n_to) / critical_angle_deg(n_from)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrownShift {
    /// The fraction of the pavilion critical-angle delta a crown tier moves by (used
    /// only when neither of the other two rules is set).
    pub fraction: f64,
    /// Scale the crown angle by the critical-angle ratio instead (wins over both other
    /// rules).
    pub scale_by_ratio: bool,
    /// Let every crown angle follow the pavilion's vertical stretch (wins over
    /// `fraction`).
    pub follow_pavilion: bool,
}

impl CrownShift {
    /// The policy that leaves every crown angle where it is.
    #[must_use]
    pub const fn fixed() -> Self {
        Self {
            fraction: 0.0,
            scale_by_ratio: false,
            follow_pavilion: false,
        }
    }
}

impl Default for CrownShift {
    fn default() -> Self {
        Self {
            fraction: 0.0,
            scale_by_ratio: false,
            follow_pavilion: true,
        }
    }
}

/// Which of the two algorithms builds the proposal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RetargetMode {
    /// The deterministic critical-angle preference, accepted only if its authored
    /// result solves and preserves the original meets.
    Shift,
    /// Searches the original design under the Retarget preservation policy with
    /// `config` against the resolved target material. The grading tray overrides its lighting.
    Optimize(OptimizeConfig),
}

/// One reviewable row of a [`RetargetProposal`] -- one per pavilion or crown tier that
/// actually moves (flat tiers and girdle tiers are never listed, see the module doc
/// comment).
#[derive(Debug, Clone, PartialEq)]
pub struct RetargetRow {
    /// This tier's position in `design.tiers`.
    pub tier_index: usize,
    /// The tier's block (never `Block::Girdle`).
    pub block: Block,
    /// The tier's name.
    pub name: String,
    /// The tier's angle when the proposal was built.
    pub old_angle: f64,
    /// The proposed angle.
    pub new_angle: f64,
    /// `new_angle`'s margin in the TARGET material: the critical-angle margin for a
    /// pavilion row, the crown-window estimate for a crown row.
    pub margin_deg: f64,
    /// `margin_deg`'s windowing risk in the target material.
    pub risk: Risk,
}

/// What [`build_proposal`] returns: one row per retargeted tier, the resolved
/// target material the rows were computed against, and any caller-facing notes.
#[derive(Debug, Clone, PartialEq)]
pub struct RetargetProposal {
    /// One row per retargeted tier, in schedule order.
    pub rows: Vec<RetargetRow>,
    /// The resolved target material the rows were computed against.
    pub target: PlanTarget,
    /// Caller-facing notes (the material move, rows held at a limit, the Optimize
    /// caveat).
    pub notes: Vec<String>,
}

/// Why [`build_proposal`] could not build a proposal.
#[derive(Debug, Clone, PartialEq)]
pub enum RetargetError {
    /// A material selection or a supplied refractive index is unusable.
    Material(MaterialProblem),
    /// Both modes require a valid baseline and preserved candidate geometry;
    /// Optimize additionally propagates search/solve errors.
    Solve(DesignSolveError),
    /// Invalid shift parameters, unverified pavilion floors or a stone that cannot be measured.
    Optics(String),
    /// Explicit masts the angle-only Optimize path cannot move, in scope order.
    AnchoredTiers(Vec<(usize, String)>),
    /// The scope refers to a missing tier or block.
    InvalidScope(usize),
    /// A nonempty Optimize scope has no independent angle the search can vary.
    NoMovableTiers,
}

impl std::fmt::Display for RetargetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Material(problem) => write!(f, "{problem}"),
            Self::Solve(err) => write!(f, "design does not solve: {err}"),
            Self::Optics(reason) => f.write_str(reason),
            Self::InvalidScope(_) => f.write_str(
                "The tier selection no longer matches the design. Select the tiers again.",
            ),
            Self::NoMovableTiers => f.write_str(
                "Optimize cannot vary any independent angle in this selection. Choose other tiers.",
            ),
            Self::AnchoredTiers(tiers) => {
                write!(f, "adopt these tiers' meet constraint before optimizing: ")?;
                for (i, (index, name)) in tiers.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "#{index} \"{name}\"")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for RetargetError {}

impl From<MaterialProblem> for RetargetError {
    fn from(problem: MaterialProblem) -> Self {
        Self::Material(problem)
    }
}

/// The guarded shift for tier `index` under its own [`Block`] -- see
/// [`plan::shift_angle`]. Girdle tiers and flat tiers come back unchanged, so this stays
/// a total function. `stretch` is the design's [`plan::pavilion_stretch`], which the
/// caller works out once for all the tiers.
fn shifted_angle(
    design: &Design,
    index: usize,
    block: Block,
    n_from: f64,
    n_to: f64,
    crown: CrownShift,
    stretch: f64,
) -> f64 {
    plan::shift_angle(
        design.tiers[index].angle_deg,
        block,
        n_from,
        n_to,
        crown,
        stretch,
    )
    .angle_deg
}

/// Every pavilion or crown tier a retarget can reach, plus its [`Block`] classification.
///
/// Girdle tiers and flat tiers are excluded (see the module doc comment). A tier whose angle
/// follows a relation stays in the list, but the Optimize search never varies it
/// (`free_tier_indices_with` leaves driven tiers out), so `build_proposal` and
/// `rows_from_outcome` build no row for it.
///
/// Shared with `callbacks::retarget_actions`'s off-thread `RetargetMode::Optimize` wiring
/// so that module never reimplements `Block` classification itself.
///
/// The scope only ever holds positions in `design.tiers`: concave tiers (their own list,
/// `design.concave_tiers`) have no angle the material retarget could shift (a concave
/// tier's angle is authored against the tool, not a critical-angle margin), so they are
/// never part of it. The returned `Block` list has one entry per tier of `design.tiers`.
#[must_use]
pub fn retarget_scope(design: &Design) -> (Vec<usize>, Vec<Block>) {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    let scope = (0..design.tiers.len())
        .filter(|&i| blocks[i] != Block::Girdle && !is_horizontal_angle(design.tiers[i].angle_deg))
        .collect();
    (scope, blocks)
}

/// Lists explicit masts that the angle-only Optimize path cannot move.
/// Target depths are never returned as masts.
///
/// # Errors
///
/// [`RetargetError::InvalidScope`] for a missing tier.
pub fn anchored_tiers_in(
    design: &Design,
    scope: &[usize],
) -> Result<Vec<(usize, String)>, RetargetError> {
    let mut anchored = Vec::new();
    for &index in scope {
        let tier = design
            .tiers
            .get(index)
            .ok_or(RetargetError::InvalidScope(index))?;
        if anchors::scale_reference_mast(design, index).is_some() {
            anchored.push((index, tier.name.clone()));
        }
    }
    Ok(anchored)
}

/// Checks the angle-only search and restricts it to the optimizer's independent angles.
fn optimize_scope(
    design: &Design,
    scope: &[usize],
) -> Result<(OptimizeOptions, Vec<usize>), RetargetError> {
    let anchored = anchored_tiers_in(design, scope)?;
    if !anchored.is_empty() {
        return Err(RetargetError::AnchoredTiers(anchored));
    }
    let options = OptimizeOptions {
        only_tiers: Some(scope.iter().copied().collect()),
        preservation_policy: pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
        ..OptimizeOptions::default()
    };
    let free = free_tier_indices_with(design, &options);
    if !scope.is_empty() && free.is_empty() {
        return Err(RetargetError::NoMovableTiers);
    }
    Ok((options, free))
}

/// Clones the design and applies the deterministic shift to the given tiers.
///
/// # Errors
///
/// [`RetargetError::Material`] for an unusable index or [`RetargetError::InvalidScope`]
/// for a missing tier or block.
pub fn seed_shift_design(
    design: &Design,
    scope: &[usize],
    blocks: &[Block],
    n_from: f64,
    n_to: f64,
    crown: CrownShift,
) -> Result<Design, RetargetError> {
    plan::schedule_index(n_from)?;
    plan::schedule_index(n_to)?;
    let mut seeded = design.clone();
    let stretch = plan::pavilion_stretch(design, n_from, n_to);
    for &i in scope {
        let tier = seeded
            .tiers
            .get_mut(i)
            .ok_or(RetargetError::InvalidScope(i))?;
        let block = *blocks.get(i).ok_or(RetargetError::InvalidScope(i))?;
        tier.angle_deg = shifted_angle(design, i, block, n_from, n_to, crown, stretch);
    }
    Ok(seeded)
}

/// Turns an angle-only Optimize result into rows for the eligible tiers.
///
/// Each row starts at the original design's angle and ends at the search result,
/// or at the seed angle if the search left that tier unchanged.
///
/// # Errors
///
/// An unusable target index, missing tier or block, explicit mast or nonempty scope
/// without a movable tier.
pub fn rows_from_outcome(
    original: &Design,
    seeded: &Design,
    scope: &[usize],
    blocks: &[Block],
    n_to: f64,
    changes: &[AngleChange],
) -> Result<Vec<RetargetRow>, RetargetError> {
    plan::schedule_index(n_to)?;
    for &index in scope {
        if index >= seeded.tiers.len() || index >= blocks.len() {
            return Err(RetargetError::InvalidScope(index));
        }
    }
    let (_, free) = optimize_scope(original, scope)?;
    let entries: Vec<_> = free
        .into_iter()
        .map(|index| {
            let angle = changes
                .iter()
                .rev()
                .find(|change| change.index == index)
                .map_or(seeded.tiers[index].angle_deg, |change| change.to_deg);
            (index, blocks[index], angle)
        })
        .collect();
    Ok(plan::legacy_rows(original, &entries, n_to))
}

/// A one-line summary of the material move, plus (for `Optimize`) a note that
/// the search only ever touches free tiers.
///
/// Public so the desktop's off-thread completion handler builds the same notes as
/// [`build_proposal`].
///
/// `stretch` is the design's [`plan::pavilion_stretch`]; when the crown follows the pavilion
/// ([`CrownShift::follow_pavilion`], and `scale_by_ratio` is not set) and the stretch is not
/// `1.0`, a note says so.
///
/// # Errors
///
/// Returns [`RetargetError::Material`] for an unusable source or target index and
/// [`RetargetError::Optics`] for a nonfinite stretch.
pub fn build_notes(
    mode: RetargetMode,
    n_from: f64,
    n_to: f64,
    crown: CrownShift,
    stretch: f64,
) -> Result<Vec<String>, RetargetError> {
    plan::schedule_index(n_from)?;
    plan::schedule_index(n_to)?;
    if !stretch.is_finite() {
        return Err(RetargetError::Optics(
            "The pavilion stretch must be finite.".to_owned(),
        ));
    }
    Ok(notes_for_valid_indices(mode, n_from, n_to, crown, stretch))
}

/// Plan builders have already checked both indices and compute a finite stretch.
fn notes_for_valid_indices(
    mode: RetargetMode,
    n_from: f64,
    n_to: f64,
    crown: CrownShift,
    stretch: f64,
) -> Vec<String> {
    let delta = critical_angle_deg(n_to) - critical_angle_deg(n_from);
    let mut notes = vec![format!(
        "Retargeting from n_D {n_from:.4} to n_D {n_to:.4}: critical angle moves by {delta:+.3} deg."
    )];
    // `pavilion_stretch` returns exactly 1.0 when there is nothing to stretch.
    if crown.follow_pavilion && !crown.scale_by_ratio && stretch.to_bits() != 1.0_f64.to_bits() {
        notes.push(format!(
            "Crown tiers follow the pavilion's stretch: every crown angle's tangent is scaled by {stretch:.3}, so the stone keeps its silhouette and its table size."
        ));
    }
    if matches!(mode, RetargetMode::Optimize(_)) {
        notes.push(
            "Optimize mode searches the free crown and pavilion tiers, starting from the design as it is."
                .to_string(),
        );
    }
    notes
}

/// Builds a retarget proposal for `design` against `target`, per `mode` -- see the
/// module doc comment for both algorithms.
///
/// Shift from the current catalog or typed index to `target.n_d()`. Only a
/// design without either uses its original schedule index for the geometry.
///
/// # Errors
///
/// - [`RetargetError::Material`] if the current selection or index cannot be used.
/// - [`RetargetError::Optics`] if the Shift cannot establish every pavilion floor or the
///   finished stone cannot be measured for Optimize.
/// - [`RetargetError::AnchoredTiers`] for explicit masts in the angle-only search.
/// - [`RetargetError::NoMovableTiers`] for a nonempty Optimize scope without a free angle.
/// - [`RetargetError::Solve`]: the baseline or candidate cannot be solved and
///   validated under the preservation policy. This is the answer for a design whose
///   facets are pinned (`ScaleReference`, which is every imported design): turning such a
///   facet while keeping its mast splits the meets it takes part in, and this legacy
///   interface has no way to carry the masts that would keep them. Route those through
///   [`anchored_tiers_in`] to find them, then through [`check::check_retarget`] (Shift)
///   or [`search`] (Optimize) and [`apply_with_anchors`].
///
/// Shift validates the angle-only proposal this legacy interface can represent.
/// Callers needing projected angles and masts use the richer plan/check path.
#[must_use = "a proposal must be shown to the user before it is applied"]
pub fn build_proposal(
    design: &Design,
    target: &StoneMaterial,
    crown: CrownShift,
    mode: RetargetMode,
    custom_materials: &[GemMaterial],
) -> Result<RetargetProposal, RetargetError> {
    build_proposal_impl(
        design,
        plan::source_index(design, custom_materials)?,
        target,
        crown,
        mode,
    )
}

/// The shared body of [`build_proposal`], taking `n_from` already resolved (see
/// [`build_proposal`] for why the catalogue is passed in rather than a `MaterialLookup`).
fn build_proposal_impl(
    design: &Design,
    n_from: f64,
    target: &StoneMaterial,
    crown: CrownShift,
    mode: RetargetMode,
) -> Result<RetargetProposal, RetargetError> {
    let baseline =
        pleochroma_cut_core::meet_preservation::MeetPreservationBaseline::capture(design)
            .map_err(|e| RetargetError::Solve(DesignSolveError::Preservation(e)))?;
    let proposal = match mode {
        RetargetMode::Shift => {
            let plan = plan::build_shift_plan_from(design, n_from, target, crown)?;
            if let Some(error) = plan.floor_error {
                return Err(RetargetError::Optics(error));
            }
            plan.proposal()
        }
        RetargetMode::Optimize(config) => {
            // Every pavilion/crown tier that moves, in schedule order. Girdle tiers and
            // flat tiers are never part of this set -- not filtered out later, never
            // considered in the first place.
            let (scope, blocks) = retarget_scope(design);
            let (free, final_angles) = build_optimized_angles(design, target, &scope, &config)?;
            let entries: Vec<(usize, Block, f64)> = free
                .iter()
                .zip(&final_angles)
                .map(|(&index, &angle)| (index, blocks[index], angle))
                .collect();
            RetargetProposal {
                rows: plan::legacy_rows(design, &entries, target.n_d()),
                target: target.clone().into(),
                // The search starts from the design as it is and scales no crown, so the
                // crown-follows note does not apply: no stretch is passed.
                notes: build_notes(mode, n_from, target.n_d(), crown, 1.0)?,
            }
        }
    };
    let mut trial = design.clone();
    for row in &proposal.rows {
        trial.tiers[row.tier_index].angle_deg = row.new_angle;
    }
    // A relation that cannot be satisfied says so; it is not a fault of the original meets.
    let followers = crate::session::checked_relations(&trial).map_err(|e| {
        RetargetError::Solve(DesignSolveError::Preservation(
            pleochroma_cut_core::meet_preservation::PreservationViolation::Relation(
                crate::session::relation_message(&e),
            ),
        ))
    })?;
    for (index, angle) in followers {
        trial.tiers[index].angle_deg = angle;
    }
    baseline
        .validate(
            &trial,
            pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
        )
        .map_err(|e| RetargetError::Solve(DesignSolveError::Preservation(e)))?;
    if matches!(mode, RetargetMode::Optimize(_)) {
        prepare_optics(&trial)?;
    }
    Ok(proposal)
}

fn prepare_optics(design: &Design) -> Result<PreparedStone, RetargetError> {
    let solved = design.solve().map_err(RetargetError::Solve)?;
    PreparedStone::new(design, &solved).map_err(RetargetError::Optics)
}

/// Searches from the original geometry, retaining only angle changes this legacy
/// proposal format can represent. Pinned tiers require the rich desktop path.
///
/// # Errors
/// See [`build_proposal`]'s `# Errors` section.
fn build_optimized_angles(
    design: &Design,
    target: &StoneMaterial,
    scope: &[usize],
    config: &OptimizeConfig,
) -> Result<(Vec<usize>, Vec<f64>), RetargetError> {
    let (options, free) = optimize_scope(design, scope)?;
    let stone = prepare_optics(design)?;
    let gem = target.rated(design, stone.finished().geometry().planes);
    let config = OptimizeConfig {
        lighting: crate::rating::RATING_LIGHTING,
        ..*config
    };
    #[cfg(test)]
    {
        tests::OPTIMIZER_CONFIG.set(Some(config));
        tests::OPTIMIZER_GEM.set(Some(gem.clone()));
    }
    let outcome = pleochroma_cut_core::optimize_design_with(
        design,
        &gem,
        &config,
        &options,
        &SearchHooks::default(),
    )
    .map_err(RetargetError::Solve)?
    .outcome;

    let mut final_angles: Vec<_> = free.iter().map(|&i| design.tiers[i].angle_deg).collect();
    for change in &outcome.changes {
        if let Some(slot) = free.iter().position(|&i| i == change.index) {
            final_angles[slot] = change.to_deg;
        }
    }
    Ok((free, final_angles))
}

/// Turns an accepted [`RetargetProposal`] into the one atomic `Edit::Batch` the caller
/// pushes through `History::apply`.
///
/// This moves angles only (it is [`apply_with_anchors`] with no masts), and it validates
/// the exact reconstructed geometry against the meets of `design` under the Retarget
/// policy, so a proposal that would detach a meet is refused. A caller that also needs
/// every facet to keep turning about its girdle corners (every pinned design) uses
/// [`apply_with_anchors`] with the masts [`check`] computed.
///
/// See the module doc comment for why `design` (the CURRENT design, not
/// necessarily the one `build_proposal` was called against) is read here rather
/// than trusting each row's `old_angle`.
///
/// # Errors
///
/// The [`PreservationViolation`](pleochroma_cut_core::meet_preservation::PreservationViolation)
/// that refuses the change: a stale row (`StaleCandidate`), a relation that cannot be
/// satisfied, or a meet that would detach.
#[must_use = "an edit that is not applied changes nothing"]
pub fn apply(
    design: &Design,
    proposal: &RetargetProposal,
) -> Result<Edit, pleochroma_cut_core::meet_preservation::PreservationViolation> {
    anchors::apply_with_anchors(design, proposal, &[])
}
