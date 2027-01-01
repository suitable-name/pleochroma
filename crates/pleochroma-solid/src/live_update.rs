//! Which geometry to hand the solid preview after an edit, chosen automatically among
//! four outcomes.
//!
//! Pure: no threads and no `RedrawGate`. [`plan_preview_limited`] is a plain function, and the
//! desktop's plan worker (`apps/pleochroma-cut`, `preview_state`) is its caller.
//!
//! # The outcomes
//!
//! 1. **Pinned.** Every tier is
//!    [`pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference`] with a finite
//!    mast and the design holds no tier target ([`is_pinned`]) -- each mast is read
//!    directly off its own constraint, no solver call, so the design previews instantly
//!    regardless of tier count. Checked first. A design with a target is never pinned: its
//!    target tier holds a placeholder mast that only the solve resolves.
//! 2. **Fresh.** At least one tier is free and the solve finished: the planes, the tools
//!    and the masts handed back are those of the solve of this design, however long it
//!    took. The [`PlanBasis`] says what the masts at hand are: [`PlanBasis::Current`] is the
//!    solve of this very design (only `preview::view::replan_basis` builds it, from the
//!    design the masts were solved for, `Design::solves_like`): no solver is called and
//!    they are drawn as they are. [`PlanBasis::Chain`] is the masts of an earlier design
//!    and the tiers the edit touched: [`DirtySolver::resolve_dirty`] runs, whatever the
//!    dirty set holds (an empty set included, because an edit outside the tiers, the
//!    preform or the girdle width, moves masts too). The real solver's `resolve_dirty` is
//!    a full solve of the design (neither the masts nor the dirty set changes its result
//!    or its cost).
//! 3. **Failed tiers.** The solve finished but the solver could not place a tier (the
//!    design is above the solver's plane cap, so every free tier carries a placeholder
//!    mast): [`Freshness::FailedTiers`], planned like an unsolvable design.
//! 4. **Unsolvable.** The solve returned a [`pleochroma_cut_core::DesignSolveError`]:
//!    [`Freshness::Unsolvable`].
//!
//! Masts missing or misaligned (an `AddTier`/`RemoveTier` edit, which can
//! never resolve against the earlier masts) fall back to a full
//! [`pleochroma_cut_core::Design::solve`]. Either path failing with
//! [`pleochroma_cut_core::DesignSolveError`], or finishing with failed tiers, reports
//! [`Freshness::Unsolvable`] / [`Freshness::FailedTiers`], falling back to the
//! previous masts' planes when they still describe this design. Masts that do
//! not (they predate an add or remove) cannot be drawn, so `PreviewPlan::planes` is then
//! empty and the renderer keeps its last closed stone; it never panics, since the plan
//! worker runs this. The plan then carries no masts.
//!
//! # The Cut slider
//!
//! [`CutLimit`] says how much of the cut to draw: the finished stone, or the stone after k
//! cutting steps with `0` the rough ([`plan_preview_limited`]). [`display_geometry`] gives
//! any redraw path the same planes and tools for a limit, so they cannot disagree.
//!
//! The rough needs no masts, so it is drawn from the design alone and is a valid stone
//! whatever the solve says: [`PreviewPlan::held_over`] is `false` there.
//!
//! # No clock
//!
//! The solver call is synchronous and cannot be interrupted, so the planner never
//! measures how long it took: the finished solve is always the one drawn. This crate also
//! stays `Instant::now`-free (`std::time::Instant::now()` panics at runtime on
//! `wasm32-unknown-unknown` -- see the crate README).

use glam::{DVec3, DVec4, Vec3};
use pleochroma::geometry::{
    ToolPrimitive,
    meet_solver::{MeetConstraint, SolveStrategy, SolvedTier},
};
use pleochroma_cut_core::{
    AlignedMasts, Design, DesignSolveError,
    design::{TierRef, ToolPlacements},
};
use std::collections::BTreeSet;

/// What [`plan_preview_limited`] starts from: the masts at hand and what they are.
#[derive(Debug, Clone, Copy)]
pub enum PlanBasis<'a> {
    /// These masts are the solve of this very design: nothing is solved. Built only from
    /// the design the masts were solved for (`preview::view::replan_basis`).
    Current(&'a [SolvedTier]),
    /// The masts of an earlier design and the tiers the edit touched. Always solves
    /// ([`DirtySolver::resolve_dirty`]), also with an empty set: an edit outside the tiers
    /// moves masts too.
    Chain {
        /// The earlier design's masts.
        previous: &'a [SolvedTier],
        /// The tiers the edit touched.
        dirty: &'a BTreeSet<usize>,
    },
    /// No masts: only a full [`pleochroma_cut_core::Design::solve`] can plan this design.
    FullSolve,
}

impl<'a> PlanBasis<'a> {
    /// The masts at hand, the stone held over when nothing solves.
    #[must_use]
    pub const fn masts(self) -> Option<&'a [SolvedTier]> {
        match self {
            Self::Current(masts) => Some(masts),
            Self::Chain { previous, .. } => Some(previous),
            Self::FullSolve => None,
        }
    }
}

/// Abstracts the solves [`plan_preview_limited`] makes, so it is testable.
///
/// The two calls are [`pleochroma_cut_core::Design::solve`] and
/// [`pleochroma_cut_core::Design::resolve_dirty`]; a fake implementation can return canned
/// results and count its calls.
pub trait DirtySolver {
    /// The full solve of `design`, for a plan with no masts that line up with it.
    ///
    /// # Errors
    ///
    /// See [`pleochroma_cut_core::Design::solve`]'s own `# Errors` section.
    fn solve(&self, design: &Design) -> Result<Vec<SolvedTier>, DesignSolveError> {
        design.solve()
    }

    /// # Errors
    ///
    /// See [`pleochroma_cut_core::Design::resolve_dirty`]'s own `# Errors` section.
    fn resolve_dirty(
        &self,
        design: &Design,
        previous: &[SolvedTier],
        dirty: &BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError>;
}

/// The real [`DirtySolver`], delegating to [`pleochroma_cut_core::Design::resolve_dirty`].
/// Every other implementation in this crate exists solely for this module's tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealSolver;

impl DirtySolver for RealSolver {
    fn resolve_dirty(
        &self,
        design: &Design,
        previous: &[SolvedTier],
        dirty: &BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        design.resolve_dirty(previous, dirty)
    }
}

/// One tier the solver could not place: it carries a placeholder mast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedTier {
    /// The tier's index in `Design::tiers`.
    pub index: usize,
    /// The tier's name (`tier N` when the index is past the tier list).
    pub name: String,
    /// The solver's own reason, [`SolvedTier::detail`].
    pub detail: String,
}

/// Which of the module doc comment's outcomes [`plan_preview_limited`] chose, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Freshness {
    /// No solver call was made.
    Pinned,
    /// Solved, or the masts were already current.
    Fresh,
    /// The solve finished with tiers the solver could not place; the stone is not drawn
    /// as solved.
    FailedTiers(Vec<FailedTier>),
    /// See [`pleochroma_cut_core::DesignSolveError`].
    Unsolvable(DesignSolveError),
}

impl Freshness {
    /// The status line of a plan that is not drawn as solved: `Preview cannot be
    /// solved: <reason>.`, `None` for [`Self::Pinned`] and [`Self::Fresh`].
    ///
    /// A failed solve gives the error's own words; failed tiers name each tier with the
    /// solver's reason, tiers with the same reason together.
    #[must_use]
    pub fn unsolvable_status(&self) -> Option<String> {
        let reason = match self {
            Self::Pinned | Self::Fresh => return None,
            Self::Unsolvable(err) => err.to_string(),
            Self::FailedTiers(failed) => failed_tiers_reason(failed),
        };
        Some(format!(
            "Preview cannot be solved: {}.",
            reason.trim_end_matches('.')
        ))
    }
}

/// `tier A, B failed: <reason>` for each distinct reason, joined by `; `.
fn failed_tiers_reason(failed: &[FailedTier]) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for tier in failed {
        match groups
            .iter_mut()
            .find(|(detail, _)| *detail == tier.detail.as_str())
        {
            Some((_, names)) => names.push(tier.name.as_str()),
            None => groups.push((tier.detail.as_str(), vec![tier.name.as_str()])),
        }
    }
    groups
        .iter()
        .map(|(detail, names)| {
            let noun = if names.len() == 1 { "tier" } else { "tiers" };
            format!("{noun} {} failed: {detail}", names.join(", "))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// [`plan_preview_limited`]'s result: what to draw, what to remember as `last_solved` next
/// call, and why.
#[derive(Debug, Clone)]
pub struct PreviewPlan {
    /// The plane arrangement to draw THIS frame, in the same `(normal, offset)` `f32`
    /// convention `mesh_cache::MeshCache::get_or_build` takes.
    pub planes: Vec<(Vec3, f32)>,
    /// The concave tools subtracted from `planes`, from the same masts as `planes`;
    /// empty for a planar design.
    pub tools: Vec<ToolPrimitive>,
    /// `(concave tier, placement)` of each tool, parallel to `tools`.
    pub placements: ToolPlacements,
    /// The mast list to pass as `last_solved` next call. `None` when nothing solved (an
    /// unsolvable design or failed tiers): the planes, if any, are then those of the
    /// `last_solved` the call was given.
    pub solved: Option<Vec<SolvedTier>>,
    /// How the plan came about.
    pub freshness: Freshness,
    /// Whether the drawn planes rest on masts that are not the masts of this design: the
    /// plan is [`Freshness::Unsolvable`] or [`Freshness::FailedTiers`] and the limit shows
    /// at least one tier ([`CutLimit::shows_a_tier`]). The rough rests on no mast, so it is
    /// never held over, and a picture that is held over is dimmed.
    pub held_over: bool,
}

/// Narrows a [`pleochroma_cut_core::Design::planes_from_solved`] result to the `f32`
/// convention used across the preview modules.
fn narrow_planes(planes: Vec<(DVec3, f64)>) -> Vec<(Vec3, f32)> {
    planes
        .into_iter()
        .map(|(n, m)| {
            let narrowed = DVec4::new(n.x, n.y, n.z, m).as_vec4();
            (narrowed.truncate(), narrowed.w)
        })
        .collect()
}

/// Which tiers the stone of a partial cut has, flat and concave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutTiers {
    /// Per flat tier (indexed like `design.tiers`), whether the cut has it.
    pub flat: Vec<bool>,
    /// Per concave tier (indexed like `design.concave_tiers`), whether the cut has it.
    pub concave: Vec<bool>,
}

impl CutTiers {
    /// Whether the cut hides `tier`. A tier the cut does not know is not hidden.
    #[must_use]
    pub fn hides(&self, tier: TierRef) -> bool {
        let kept = match tier {
            TierRef::Flat(index) => self.flat.get(index),
            TierRef::Concave(index) => self.concave.get(index),
        };
        kept.copied() == Some(false)
    }
}

/// Which tiers, of both kinds, the stone of `limit` contains, `None` for the finished stone
/// (every tier).
#[must_use]
pub fn limit_cut_tiers(design: &Design, limit: CutLimit) -> Option<CutTiers> {
    let CutLimit::Steps(steps) = limit else {
        return None;
    };
    let order = design.preview_steps();
    if steps >= order.len() {
        return None;
    }
    let mut cut = CutTiers {
        flat: vec![false; design.tiers.len()],
        concave: vec![false; design.concave_tiers.len()],
    };
    for step in &order[..steps] {
        let slot = match *step {
            TierRef::Flat(index) => cut.flat.get_mut(index),
            TierRef::Concave(index) => cut.concave.get_mut(index),
        };
        if let Some(slot) = slot {
            *slot = true;
        }
    }
    Some(cut)
}

/// Which flat tiers (indexed like `design.tiers`) the planes of `limit` contain, `None`
/// for the finished stone (every tier).
///
/// The same rule [`planes_for_display`] draws with, so a [`crate::facet_map::FacetMap`]
/// built from it numbers the facets the way the drawn planes are numbered: the planes of
/// a partly cut stone are the finished stone's planes with the hidden tiers' slices
/// removed, in order.
#[must_use]
pub fn limit_visible_tiers(design: &Design, limit: CutLimit) -> Option<Vec<bool>> {
    limit_cut_tiers(design, limit).map(|cut| cut.flat)
}

/// How much of the cut the preview draws: the Cut slider's position, in the one
/// vocabulary [`plan_preview_limited`] and [`display_geometry`] understand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CutLimit {
    /// Every tier: the finished stone.
    #[default]
    Finished,
    /// The stone after this many cutting steps ([`Design::preview_steps`]); `0` is
    /// the rough, the preform alone. A count at or past the last step is the
    /// finished stone.
    Steps(usize),
}

impl CutLimit {
    /// Whether the limit draws at least one tier of the cut: everything but the rough.
    ///
    /// The rough is the preform alone and rests on no mast, so a design that does not solve
    /// still has a valid rough to show ([`PreviewPlan::held_over`]).
    #[must_use]
    pub const fn shows_a_tier(self) -> bool {
        !matches!(self, Self::Steps(0))
    }
}

/// What a viewport draws for a design under a [`CutLimit`]: the planes, the concave
/// tools cut into them and where each tool came from.
#[derive(Debug, Clone, Default)]
pub struct DisplayGeometry {
    /// The plane arrangement, in `Design::planes_from_solved`'s `n . x <= m` form.
    pub planes: Vec<(DVec3, f64)>,
    /// The concave tools subtracted from `planes`; empty for a planar design.
    pub tools: Vec<ToolPrimitive>,
    /// `(concave tier, placement)` of each tool, parallel to `tools`.
    pub placements: ToolPlacements,
}

/// The geometry a viewport draws for `design` under `limit`, from a solved mast list.
///
/// The one entry every redraw path (the planner, the background-solve push, the full
/// refresh, the optimise ghost) goes through, so they cannot disagree about what a Cut
/// slider position shows.
///
/// Never panics. A `solved` that is not aligned with `design.tiers` (a stale list after
/// an add or remove) has nothing to draw, so the result is empty -- except the rough
/// ([`CutLimit::Steps`] of `0`), which needs no masts. Tools that do not resolve (an
/// invalid concave tier, too many placements) are left out: the flat stone is truthful,
/// a half-resolved set of tools is not.
///
/// The finished stone builds the flat arrangement once, for the planes and for the tools
/// that are measured against it ([`Design::geometry_from_solved`]).
#[must_use]
pub fn display_geometry(
    design: &Design,
    solved: &[SolvedTier],
    limit: CutLimit,
) -> DisplayGeometry {
    display_geometry_with(design, solved, limit, &flat_planes)
}

/// [`Design::planes_from_aligned`] of `solved`, or no planes when `solved` is not aligned
/// with `design.tiers` (the empty value this module draws for an unusable mast list).
fn flat_planes(design: &Design, solved: &[SolvedTier]) -> Vec<(DVec3, f64)> {
    AlignedMasts::new(design, solved).map_or_default(|masts| design.planes_from_aligned(&masts))
}

/// Builds the flat arrangement of planes of a design from its solved tiers.
type PlaneBuilder<'a> = dyn Fn(&Design, &[SolvedTier]) -> Vec<(DVec3, f64)> + 'a;

/// [`display_geometry`] with the builder of the flat arrangement as a parameter (production
/// passes the design's own [`Design::planes_from_solved`]), so a test can count how often
/// the finished stone builds it: once, for the planes and for the tools measured against
/// them.
fn display_geometry_with(
    design: &Design,
    solved: &[SolvedTier],
    limit: CutLimit,
    build_planes: &PlaneBuilder<'_>,
) -> DisplayGeometry {
    if matches!(limit, CutLimit::Finished) && solved.len() == design.tiers.len() {
        let planes = build_planes(design, solved);
        return match design.concave_tools_from_planes(&planes) {
            Ok((tools, placements)) => DisplayGeometry {
                planes,
                tools,
                placements,
            },
            Err(_) => DisplayGeometry {
                planes,
                ..DisplayGeometry::default()
            },
        };
    }
    let planes = planes_for_display(design, solved, limit);
    let (tools, placements) = display_tools(design, solved, limit);
    DisplayGeometry {
        planes,
        tools,
        placements,
    }
}

/// The single choice of "the full arrangement" vs. "truncated" (the Cut slider), shared by
/// every branch of [`plan_preview_limited`] so the decision lives in one place.
///
/// [`CutLimit::Finished`] reproduces [`Design::planes_from_solved`] exactly.
/// [`CutLimit::Steps`] follows [`Design::try_planes_after_steps`].
///
/// A `solved` that is not aligned with `design.tiers` yields no planes instead of
/// panicking: this runs on the plan worker, which a panic would silently kill.
fn planes_for_display(
    design: &Design,
    solved: &[SolvedTier],
    limit: CutLimit,
) -> Vec<(DVec3, f64)> {
    if let CutLimit::Steps(steps) = limit {
        return design
            .try_planes_after_steps(solved, steps)
            .unwrap_or_default();
    }
    flat_planes(design, solved)
}

/// The concave tools to draw with [`display_geometry`]'s planes, and their placements.
///
/// Empty for a design without concave tiers (and so for every planar design, leaving the
/// frame byte-identical), when `solved` is not aligned with the flat tiers, and when the
/// concave tiers do not resolve.
///
/// [`CutLimit::Steps`] takes the concave tiers among its first steps, so a groove is never
/// drawn into planes the slider has removed.
#[must_use]
pub fn display_tools(
    design: &Design,
    solved: &[SolvedTier],
    limit: CutLimit,
) -> (Vec<ToolPrimitive>, ToolPlacements) {
    if design.concave_tiers.is_empty() || solved.len() != design.tiers.len() {
        return (Vec::new(), Vec::new());
    }
    let resolved = match limit {
        CutLimit::Finished => design.concave_tools_from_solved(solved),
        CutLimit::Steps(steps) => design.concave_tools_after_steps(solved, steps),
    };
    resolved.unwrap_or_default()
}

/// Whether `design` takes the pinned fast path: no solver call, masts read off the tiers.
///
/// True only when every tier is a [`MeetConstraint::ScaleReference`] and the design holds no
/// tier target. A tier with a target (a depth, a table width, a girdle thickness, a share of
/// the width, a center point) is authored as `ScaleReference(0.0)`, a placeholder, and
/// `Design::solve` resolves the real mast from `tier_targets`; reading that tier off its
/// constraint would draw it at mast 0.0. So a design with a target is never pinned.
///
/// A pinned design whose mast is not finite is still reported pinned here, but
/// [`plan_preview_limited`] plans it through the solve, which names the non-finite input.
#[must_use]
pub fn is_pinned(design: &Design) -> bool {
    design.tier_targets.is_empty()
        && design
            .tiers
            .iter()
            .all(|tier| matches!(tier.constraint, MeetConstraint::ScaleReference(_)))
}

/// Every tier's mast read directly off its own [`MeetConstraint::ScaleReference`] --
/// the pinned outcome of the module doc comment -- as the solver reports it
/// ([`SolvedTier::given`]: the absolute value, the solver's own detail text).
///
/// `None` when a tier is not a `ScaleReference` or its mast is not finite: only a solve
/// can say what to do with such a design.
fn masts_from_pinned_tiers(design: &Design) -> Option<Vec<SolvedTier>> {
    design
        .tiers
        .iter()
        .map(|tier| match &tier.constraint {
            MeetConstraint::ScaleReference(mast) if mast.is_finite() => {
                Some(SolvedTier::given(mast.abs()))
            }
            _ => None,
        })
        .collect()
}

/// The tiers of `solved` the solver could not place, in tier order.
fn failed_tiers(design: &Design, solved: &[SolvedTier]) -> Vec<FailedTier> {
    solved
        .iter()
        .enumerate()
        .filter(|(_, tier)| tier.strategy == SolveStrategy::Failed)
        .map(|(index, tier)| FailedTier {
            index,
            name: design
                .tiers
                .get(index)
                .map_or_else(|| format!("tier {}", index + 1), |t| t.name.clone()),
            detail: tier.detail.clone(),
        })
        .collect()
}

/// The plan that draws `solved` (the masts of this design) under `limit`.
fn solved_plan(
    design: &Design,
    solved: Vec<SolvedTier>,
    limit: CutLimit,
    freshness: Freshness,
) -> PreviewPlan {
    let geometry = display_geometry(design, &solved, limit);
    PreviewPlan {
        planes: narrow_planes(geometry.planes),
        tools: geometry.tools,
        placements: geometry.placements,
        solved: Some(solved),
        freshness,
        held_over: false,
    }
}

/// The plan of a design that is not drawn as solved: the stone of `held` (the caller's
/// `last_solved`) when it still describes this design, else nothing but the rough, and
/// no masts. The renderer dims it and shows the status.
fn held_over_plan(
    design: &Design,
    held: &[SolvedTier],
    limit: CutLimit,
    freshness: Freshness,
) -> PreviewPlan {
    let geometry = display_geometry(design, held, limit);
    PreviewPlan {
        planes: narrow_planes(geometry.planes),
        tools: geometry.tools,
        placements: geometry.placements,
        solved: None,
        freshness,
        held_over: limit.shows_a_tier(),
    }
}

/// Chooses which geometry to draw after an edit -- see the module doc comment for the
/// outcomes this implements.
///
/// `basis` is what the caller holds: [`PlanBasis::Current`] masts are the solve of this
/// design and are drawn without a solver call; a [`PlanBasis::Chain`] (the previous call's
/// [`PreviewPlan::solved`] and the tiers the edit touched) always solves, also with an
/// empty dirty set; [`PlanBasis::FullSolve`] is for an `AddTier`/`RemoveTier` edit or no
/// masts at all. The solve is a full solve of the design either way: the dirty set does not
/// make it cheaper, and only the alignment check uses the masts.
///
/// `limit` is the Cut slider's position ([`CutLimit::Steps`], `0` being the rough).
/// Whatever the limit, `solved` in the result is the newest solve of the WHOLE design
/// (never truncated), so the next edit still has masts to diff against.
#[must_use]
pub fn plan_preview_limited(
    design: &Design,
    basis: PlanBasis<'_>,
    solver: &dyn DirtySolver,
    limit: CutLimit,
) -> PreviewPlan {
    if is_pinned(design)
        && let Some(pinned) = masts_from_pinned_tiers(design)
    {
        return solved_plan(design, pinned, limit, Freshness::Pinned);
    }

    // Mismatch (or no previous solve) means an `AddTier`/`RemoveTier` edit happened;
    // a full solve is the only valid path.
    let aligned = |masts: &[SolvedTier]| masts.len() == design.tiers.len();
    let result = match basis {
        // The masts of this very design.
        PlanBasis::Current(masts) if aligned(masts) => Ok(masts.to_vec()),
        PlanBasis::Chain { previous, dirty } if aligned(previous) => {
            solver.resolve_dirty(design, previous, dirty)
        }
        PlanBasis::Current(_) | PlanBasis::Chain { .. } | PlanBasis::FullSolve => {
            solver.solve(design)
        }
    };

    // The stone held over when nothing solved is the one the masts at hand describe; a list
    // that is not aligned with this design draws nothing (`display_geometry`), and the
    // renderer keeps its last closed stone. The rough needs no masts, so it is drawn.
    let held = basis.masts().unwrap_or(&[]);
    match result {
        Ok(masts) => {
            let failed = failed_tiers(design, &masts);
            if failed.is_empty() {
                solved_plan(design, masts, limit, Freshness::Fresh)
            } else {
                held_over_plan(design, held, limit, Freshness::FailedTiers(failed))
            }
        }
        Err(err) => held_over_plan(design, held, limit, Freshness::Unsolvable(err)),
    }
}

#[cfg(test)]
mod tests;
