//! The solve policy every editor front end shares.
//!
//! When the browser and the phone solve synchronously rather than in the background, when
//! an edit schedules a debounced auto-solve, the "Solving..." and "auto-solve off" banner
//! texts, the cancellable solve with the editor's over-plane-cap fallback, the plane-cap
//! diagnosis, and the conversion of solved masts into viewport planes.
//!
//! Only the decisions live here -- no threads, timers or clock. The desktop runs
//! the solve on a worker thread and debounces with a `slint::Timer`; the web app
//! uses a Worker and `setTimeout`. Both ask these functions what to do.

use crate::depth_rule::{DepthSource, depth_source, fixes_depth};
use pleochroma::geometry::{
    GpuFacetPlane,
    meet_solver::{
        MeetConstraint, SolveControl, SolveError, SolveStrategy, SolvedTier, solve_meet_points,
    },
};
use pleochroma_cut_core::{Design, DesignSolveError, StoneWalk};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Solve cost is driven by plane count, not tier count.
///
/// A wide-orbit round-brilliant tier emits many planes at once (the largest measured
/// design has 103 tiers but 210 planes), so a small tier count can still be an expensive,
/// UI-blocking solve.
///
/// The limit is a rough estimate, about double a 16-tier design at two planes per tier,
/// kept well under the worst measured design (210 planes, 5.9 s).
pub const SYNC_SOLVE_PLANE_LIMIT: usize = 32;

/// The longest measured solve after which the browser and the phone still solve a design
/// inline.
///
/// A design whose last solve took longer goes to the background, however small it is.
pub const SYNC_SOLVE_TIME_LIMIT: Duration = Duration::from_millis(500);

/// The most meet-derived tiers (every tier whose mast the solver has to find, as
/// opposed to an authored `ScaleReference` anchor) a design may have and still be
/// solved inline.
///
/// Anchored tiers are constants to the solver; meet-derived ones are what its
/// refinement sweeps iterate over, so this bounds the work a plane count alone
/// does not (many single-index meet tiers fit under
/// [`SYNC_SOLVE_PLANE_LIMIT`]).
pub const SYNC_SOLVE_MEET_TIER_LIMIT: usize = 8;

/// Debounce delay between an edit landing and an eligible auto-solve actually
/// dispatching.
///
/// Long enough that a burst of keystrokes (typing an angle, say) triggers only its last
/// edit, short enough to feel immediate.
pub const AUTO_SOLVE_DEBOUNCE: Duration = Duration::from_millis(150);

/// How often a running background solve's banner updates its elapsed time.
pub const SOLVING_TICK_INTERVAL: Duration = Duration::from_millis(250);

/// What a design will cost to solve, read off its tiers without solving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SolveCostEstimate {
    /// The facet planes the schedule emits: one per index of every tier. Solve
    /// cost is driven by this, not by the tier count -- a wide-orbit tier emits
    /// many planes at once.
    pub planes: usize,
    /// Tiers whose mast the solver derives (meet an unspecified vertex, or meet
    /// named facets) rather than one anchored by an authored scale value.
    pub meet_derived_tiers: usize,
    /// Whether any tier carries an authoring-level target. Resolving one runs
    /// extra solves (a bootstrap plus a bisection) on top of the design's own.
    pub has_tier_targets: bool,
}

impl SolveCostEstimate {
    /// The estimate for `design`. Linear in the tier count; never solves.
    #[must_use]
    pub fn of(design: &Design) -> Self {
        Self {
            planes: design.tiers.iter().map(|t| t.indices.len()).sum(),
            meet_derived_tiers: design
                .tiers
                .iter()
                .enumerate()
                .filter(|(index, _)| !fixes_depth(design, *index))
                .count(),
            has_tier_targets: !design.tier_targets.is_empty(),
        }
    }
}

/// Whether a design of this `cost` may be solved inline on a UI thread.
///
/// The browser and the phone ask this; the desktop solves every design on a worker.
///
/// Conservative on purpose, because an inline solve of a slow design freezes the
/// window (the corpus's worst case is 5.9 s). It is inline only when ALL hold:
/// at most [`SYNC_SOLVE_PLANE_LIMIT`] planes, at most [`SYNC_SOLVE_MEET_TIER_LIMIT`]
/// meet-derived tiers, no tier targets, and the design's last measured solve (if
/// it has one) took no longer than [`SYNC_SOLVE_TIME_LIMIT`]. Everything else runs
/// on the background worker, which can be cancelled.
///
/// The measurement is a veto, not a grant: it was taken on an earlier state of the
/// design, and the solver's cost is not monotonic in the edits between, so a fast
/// old measurement must not admit a design the estimate rules out.
#[must_use]
pub fn should_solve_synchronously_for(
    cost: SolveCostEstimate,
    last_solve: Option<Duration>,
) -> bool {
    cost.planes <= SYNC_SOLVE_PLANE_LIMIT
        && cost.meet_derived_tiers <= SYNC_SOLVE_MEET_TIER_LIMIT
        && !cost.has_tier_targets
        && last_solve.is_none_or(|last| last <= SYNC_SOLVE_TIME_LIMIT)
}

/// Whether an edit that just landed should schedule a debounced auto-solve.
///
/// `budget` `0` disables auto-solve outright. Otherwise a design with no measurement
/// (`last_solve: None`: nothing solved since New or Load, or its first solve has not
/// finished or was abandoned) is scheduled optimistically: the auto-solve runs on the
/// background worker and can be cancelled, and its time becomes the measurement. Once a
/// measurement exists, it alone decides.
#[must_use]
pub const fn should_schedule_auto_solve(last_solve: Option<Duration>, budget: Duration) -> bool {
    if budget.is_zero() {
        return false;
    }
    match last_solve {
        Some(last) => last.as_millis() < budget.as_millis(),
        None => true,
    }
}

/// A time as a banner reads it: whole milliseconds below one second (`340 ms`), and
/// seconds with one decimal from one second up (`1.2 s`).
fn duration_text(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", d.as_secs_f32())
    }
}

/// The banner text shown while auto-solve is off for this design specifically (not a
/// `0` budget): its last measured solve exceeded the budget the user chose.
///
/// `last_solve` and `budget` are named in the units [`duration_text`] gives (`340 ms`,
/// `1.2 s`), so the cause is plain, and the note names the way out with the control names
/// on screen.
#[must_use]
pub fn auto_solve_off_note(last_solve: Duration, budget: Duration) -> String {
    format!(
        "Auto-Solve is off for this design: its last solve took {}, longer than the {} you \
         chose. Press Solve, or choose a longer Auto-Solve time.",
        duration_text(last_solve),
        duration_text(budget)
    )
}

/// What the status strip reads after the cutter cancelled a solve.
pub const SOLVE_CANCELLED_TEXT: &str = "Solve cancelled. Press Solve when you are ready.";

/// What names a running solve of `tier_count` tiers: the label of its chip and the start of
/// [`solving_banner`].
#[must_use]
pub fn solving_label(tier_count: usize) -> String {
    format!(
        "Solving... ({tier_count} tier{})",
        if tier_count == 1 { "" } else { "s" }
    )
}

/// The "Solving..." banner text a running background solve shows, ticked forward
/// every [`SOLVING_TICK_INTERVAL`].
#[must_use]
pub fn solving_banner(tier_count: usize, elapsed: Duration) -> String {
    format!(
        "{} -- {:.1}s elapsed",
        solving_label(tier_count),
        elapsed.as_secs_f32()
    )
}

/// A target has no usable mast when the solver cannot resolve it. A numeric zero
/// alone never signals failure, since zero can also be the actual solution.
const TARGET_OVER_CAP: &str = "The solver cannot resolve this target above the plane limit. Reduce symmetry or split the design.";

/// A whole solid requires a current mast for every tier. Check this before
/// using even one of its measurements, including the scale of a real anchor.
pub(crate) fn usable_geometry(design: &Design, solved: &[SolvedTier]) -> bool {
    solved.len() == design.tiers.len()
        && !design.exceeds_plane_cap()
        && solved.iter().all(|tier| !failed(tier))
}

/// A walk over a usable solve. Keep the borrowed inputs together so a refresh
/// can share the walk without attaching it to a different design or solve.
pub struct SolvedWalk<'a> {
    design: &'a Design,
    solved: &'a [SolvedTier],
    walk: StoneWalk<'a>,
}

impl<'a> SolvedWalk<'a> {
    /// Build one walk for the verdict and the Meet Point rows. Returns `None`
    /// if the masts cannot be used or the stone does not close.
    #[must_use]
    pub fn new(design: &'a Design, solved: &'a [SolvedTier]) -> Option<Self> {
        if design.tiers.is_empty() || !usable_geometry(design, solved) {
            return None;
        }
        Some(Self {
            design,
            solved,
            walk: design.stone_walk(solved)?,
        })
    }

    /// The validated walk, for another view of this same refresh.
    #[must_use]
    pub const fn walk(&self) -> &StoneWalk<'a> {
        &self.walk
    }

    pub(crate) fn for_design(&self, design: &Design) -> Option<&StoneWalk<'a>> {
        std::ptr::eq(self.design, design).then_some(&self.walk)
    }

    pub(crate) fn for_solve(
        &self,
        design: &Design,
        solved: &[SolvedTier],
    ) -> Option<&StoneWalk<'a>> {
        self.for_design(design)
            .filter(|_| std::ptr::eq(self.solved, solved))
    }
}

pub(crate) const fn failed(tier: &SolvedTier) -> bool {
    matches!(tier.strategy, SolveStrategy::Failed) || !tier.mast.is_finite()
}

/// The reason a row cannot rely on its solved depth. The caller checks the
/// plane count once per list, independently of any translated solver text.
pub(crate) fn mast_failure<'a>(
    design: &Design,
    index: usize,
    tier: &'a SolvedTier,
    over_cap: bool,
) -> Option<&'a str> {
    if !over_cap && !failed(tier) {
        return None;
    }
    let source = depth_source(design, index);
    if over_cap {
        match source {
            Some(DepthSource::Target(_)) => return Some(TARGET_OVER_CAP),
            Some(DepthSource::Depth(_)) if !failed(tier) => return None,
            _ => {}
        }
    }
    if !tier.detail.trim().is_empty() && matches!(tier.strategy, SolveStrategy::Failed) {
        return Some(&tier.detail);
    }
    Some(match source {
        Some(DepthSource::Target(_)) => {
            "The solver could not resolve this target. Check the target."
        }
        _ => "The solver could not place this tier. Check its depth rule.",
    })
}

/// [`Design::solve`]'s cancellable counterpart for a background solve.
/// Above the plane limit, keep the real anchors and report unresolved
/// targets and meets in their original tier positions.
///
/// # Errors
///
/// Returns [`SolveError::Cancelled`] when cancelled, including on entry to
/// the fallback. Other errors from [`Design::solve_with`] pass through.
pub fn solve_cancellably(
    design: &Design,
    cancel: &AtomicBool,
) -> Result<Vec<SolvedTier>, DesignSolveError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(DesignSolveError::Solve(SolveError::Cancelled));
    }
    match design.solve_with(&SolveControl::with_cancel(cancel)) {
        Err(DesignSolveError::Solve(SolveError::TooManyPlanes { .. })) => {
            plane_limit_fallback(design, cancel)
        }
        other => other,
    }
}

/// Let the solver retain its own fallback for meets and explicit anchors.
/// A target's storage constraint must never enter this pass as an anchor.
fn plane_limit_fallback(
    design: &Design,
    cancel: &AtomicBool,
) -> Result<Vec<SolvedTier>, DesignSolveError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(DesignSolveError::Solve(SolveError::Cancelled));
    }
    let mut inputs = design.meet_tier_inputs();
    for (index, input) in inputs.iter_mut().enumerate() {
        if matches!(depth_source(design, index), Some(DepthSource::Target(_))) {
            input.constraint = MeetConstraint::MeetExisting;
        }
    }
    let mut solved = solve_meet_points(design.meta.gear_teeth_abs(), &inputs);
    for (index, tier) in solved.iter_mut().enumerate() {
        if let Some(reason) = mast_failure(design, index, tier, true) {
            let reason = reason.to_string();
            tier.strategy = SolveStrategy::Failed;
            tier.detail = reason;
        }
    }
    Ok(solved)
}

/// The cutter-facing message for a design over the plane cap, or `None` when the cap does
/// not apply.
///
/// Both [`Design::solve`] and [`solve_cancellably`] can return a fallback row list
/// with real anchor depths even though the solid cannot be measured.
/// A design under the cap is answered `None` from its own plane count, with no solve
/// ([`Design::exceeds_plane_cap`]); above it this runs `Design::solve_with`, which surfaces
/// [`SolveError::TooManyPlanes`] with the numbers.
#[must_use]
pub fn too_many_planes_message(design: &Design) -> Option<String> {
    if !design.exceeds_plane_cap() {
        return None;
    }
    match design.solve_with(&SolveControl::default()) {
        Err(DesignSolveError::Solve(SolveError::TooManyPlanes { planes, max })) => Some(format!(
            "This design has {planes} facet planes; the solver supports up to {max} -- reduce \
             symmetry or split the design."
        )),
        _ => None,
    }
}

/// Converts an already-solved mast list into the `GpuFacetPlane`s a viewport draws.
///
/// It goes via [`Design::planes_from_solved`] -- the `n . x <= m` half-space convention
/// flipped to `GpuFacetPlane`'s `n . x + d = 0` (`d = -m`).
///
/// Empty for mismatched, failed, nonfinite or over-limit results.
///
/// See
/// [`crate::view_model::solid_status::design_to_gpu_planes`] for the
/// solve-internally counterpart.
#[must_use]
pub fn design_to_gpu_planes_from_solved(
    design: &Design,
    solved: &[SolvedTier],
) -> Vec<GpuFacetPlane> {
    if !usable_geometry(design, solved) {
        return Vec::new();
    }
    let Some(masts) = pleochroma_cut_core::AlignedMasts::new(design, solved) else {
        return Vec::new();
    };
    gpu_planes(&design.planes_from_aligned(&masts)).unwrap_or_default()
}

/// Convert the entire arrangement or none of it. Dropping even one invalid
/// plane could let the tracer measure a different stone.
pub(crate) fn gpu_planes(planes: &[(glam::DVec3, f64)]) -> Option<Vec<GpuFacetPlane>> {
    planes
        .iter()
        .map(|&(normal, offset)| {
            let normal = normal.as_vec3();
            let distance = pleochroma::cast::f64_to_f32(-offset);
            GpuFacetPlane::try_new(normal, distance).ok()
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};

    #[test]
    fn gpu_planes_reject_nonfinite_and_overflowing_coefficients_as_a_unit() {
        let good = (glam::DVec3::Y, 1.0);
        assert!(gpu_planes(&[good]).is_some());
        for value in [f64::NAN, f64::INFINITY, f64::MAX, -f64::MAX] {
            assert!(gpu_planes(&[good, (glam::DVec3::Y, value)]).is_none());
            assert!(gpu_planes(&[good, (glam::DVec3::new(value, 0.0, 0.0), 1.0)]).is_none());
        }
    }

    /// A zero normal is a typed refusal of the whole arrangement, not a plane with a NaN
    /// normal.
    #[test]
    fn gpu_planes_reject_a_zero_normal_as_a_unit() {
        let good = (glam::DVec3::Y, 1.0);
        assert!(gpu_planes(&[good, (glam::DVec3::ZERO, 1.0)]).is_none());
    }

    #[test]
    fn a_short_mast_list_gives_no_gpu_planes() {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let solved = design.solve().expect("every tier is pinned");
        assert_ne!(design_to_gpu_planes_from_solved(&design, &solved).len(), 0);
        let short = &solved[..solved.len() - 1];
        assert_eq!(design_to_gpu_planes_from_solved(&design, short).len(), 0);
    }

    #[test]
    fn a_zero_budget_never_schedules_and_no_measurement_schedules_optimistically() {
        assert!(!should_schedule_auto_solve(None, Duration::ZERO));
        assert!(should_schedule_auto_solve(None, Duration::from_millis(1)));
        assert!(should_schedule_auto_solve(
            Some(Duration::from_millis(100)),
            Duration::from_millis(200)
        ));
        assert!(!should_schedule_auto_solve(
            Some(Duration::from_millis(200)),
            Duration::from_millis(200)
        ));
    }

    const SMALL: SolveCostEstimate = SolveCostEstimate {
        planes: 4,
        meet_derived_tiers: 2,
        has_tier_targets: false,
    };

    #[test]
    fn a_small_design_solves_inline_unless_its_last_solve_was_slow() {
        assert!(should_solve_synchronously_for(SMALL, None));
        assert!(should_solve_synchronously_for(
            SMALL,
            Some(SYNC_SOLVE_TIME_LIMIT)
        ));
        assert!(!should_solve_synchronously_for(
            SMALL,
            Some(SYNC_SOLVE_TIME_LIMIT + Duration::from_millis(1))
        ));
    }

    /// The number of tiers is not the limit: a round brilliant of eight tiers has too many
    /// facet planes to solve at once.
    #[test]
    fn a_round_brilliant_of_eight_tiers_solves_in_the_background() {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        assert_eq!(design.tiers.len(), 8);
        assert!(!should_solve_synchronously_for(
            SolveCostEstimate::of(&design),
            None
        ));
        assert!(should_solve_synchronously_for(SMALL, None));
    }

    #[test]
    fn a_fast_measurement_never_admits_a_design_the_estimate_rules_out() {
        let fast = Some(Duration::from_millis(1));
        let too_many_planes = SolveCostEstimate {
            planes: SYNC_SOLVE_PLANE_LIMIT + 1,
            ..SMALL
        };
        let too_many_meet_tiers = SolveCostEstimate {
            meet_derived_tiers: SYNC_SOLVE_MEET_TIER_LIMIT + 1,
            ..SMALL
        };
        let targeted = SolveCostEstimate {
            has_tier_targets: true,
            ..SMALL
        };
        for cost in [too_many_planes, too_many_meet_tiers, targeted] {
            assert!(!should_solve_synchronously_for(cost, None), "{cost:?}");
            assert!(!should_solve_synchronously_for(cost, fast), "{cost:?}");
        }
    }

    #[test]
    fn the_limits_themselves_are_still_inline() {
        let at_limits = SolveCostEstimate {
            planes: SYNC_SOLVE_PLANE_LIMIT,
            meet_derived_tiers: SYNC_SOLVE_MEET_TIER_LIMIT,
            has_tier_targets: false,
        };
        assert!(should_solve_synchronously_for(at_limits, None));
    }

    #[test]
    fn the_estimate_counts_indices_and_only_the_non_anchored_tiers() {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let expected_planes: usize = design.tiers.iter().map(|t| t.indices.len()).sum();
        let anchored = SolveCostEstimate::of(&design);
        assert_eq!(anchored.planes, expected_planes);
        assert!(anchored.planes > 0);
        assert_eq!(
            anchored.meet_derived_tiers, 0,
            "every template tier is anchored"
        );
        assert!(!anchored.has_tier_targets);

        design.tiers[0].constraint = MeetConstraint::MeetExisting;
        design.tiers[1].constraint = MeetConstraint::MeetNamed(vec!["P1".to_string()]);
        let mixed = SolveCostEstimate::of(&design);
        assert_eq!(mixed.meet_derived_tiers, 2);
        assert_eq!(
            mixed.planes, expected_planes,
            "a constraint change moves no plane"
        );
    }

    #[test]
    fn banners_read_as_sentences() {
        assert_eq!(
            solving_banner(1, Duration::from_millis(1300)),
            "Solving... (1 tier) -- 1.3s elapsed"
        );
        assert_eq!(
            solving_banner(3, Duration::ZERO),
            "Solving... (3 tiers) -- 0.0s elapsed"
        );
        assert_eq!(
            auto_solve_off_note(Duration::from_millis(2500), Duration::from_millis(1000)),
            "Auto-Solve is off for this design: its last solve took 2.5 s, longer than the \
             1.0 s you chose. Press Solve, or choose a longer Auto-Solve time."
        );
    }

    /// The chip and the banner word a running solve the same way.
    #[test]
    fn the_label_is_the_start_of_the_banner() {
        assert_eq!(solving_label(0), "Solving... (0 tiers)");
        assert_eq!(solving_label(1), "Solving... (1 tier)");
        assert_eq!(solving_label(3), "Solving... (3 tiers)");
        assert_eq!(
            solving_banner(3, Duration::ZERO),
            format!("{} -- 0.0s elapsed", solving_label(3))
        );
        assert_eq!(
            SOLVE_CANCELLED_TEXT,
            "Solve cancelled. Press Solve when you are ready."
        );
    }

    #[test]
    fn the_auto_solve_off_note_names_both_times_and_the_remedy() {
        assert_eq!(
            auto_solve_off_note(Duration::from_millis(340), Duration::from_millis(300)),
            "Auto-Solve is off for this design: its last solve took 340 ms, longer than the \
             300 ms you chose. Press Solve, or choose a longer Auto-Solve time."
        );
        assert_eq!(
            auto_solve_off_note(Duration::from_millis(2500), Duration::from_millis(1000)),
            "Auto-Solve is off for this design: its last solve took 2.5 s, longer than the \
             1.0 s you chose. Press Solve, or choose a longer Auto-Solve time."
        );
        // One second is the switch from whole milliseconds to tenths of a second.
        assert_eq!(
            auto_solve_off_note(Duration::from_millis(999), Duration::from_millis(1000)),
            "Auto-Solve is off for this design: its last solve took 999 ms, longer than the \
             1.0 s you chose. Press Solve, or choose a longer Auto-Solve time."
        );
    }

    #[test]
    fn a_clear_cancel_flag_allows_an_ordinary_solve() {
        let design = crate::EditorSession::fresh().design;
        let cancel = AtomicBool::new(false);
        assert!(solve_cancellably(&design, &cancel).is_ok());
        assert_eq!(too_many_planes_message(&design), None);
    }

    #[test]
    fn cancellation_beats_an_ordinary_solve_and_the_plane_limit() {
        let cancel = AtomicBool::new(true);
        for design in [crate::EditorSession::fresh().design, over_the_plane_cap()] {
            assert!(matches!(
                solve_cancellably(&design, &cancel),
                Err(DesignSolveError::Solve(SolveError::Cancelled))
            ));
        }
    }

    #[test]
    fn cancellation_on_entry_to_the_fallback_still_wins() {
        assert!(matches!(
            plane_limit_fallback(&over_the_plane_cap(), &AtomicBool::new(true)),
            Err(DesignSolveError::Solve(SolveError::Cancelled))
        ));
    }

    /// A target, a named meet and a real girdle anchor, with 403 planes in all.
    pub fn over_the_plane_cap() -> Design {
        let tier = |name: &str, angle_deg: f64, indices: Vec<f64>, constraint: MeetConstraint| {
            ConstraintTier {
                angle_deg,
                name: name.to_string(),
                indices,
                constraint,
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            }
        };
        let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 401, 4, 1.62);
        design.tiers.extend([
            tier("A", 30.0, vec![0.0], MeetConstraint::ScaleReference(0.0)),
            tier(
                "B",
                45.0,
                vec![0.0],
                MeetConstraint::MeetNamed(vec!["A".to_string()]),
            ),
            tier(
                "G",
                90.0,
                (0..401).map(f64::from).collect(),
                MeetConstraint::ScaleReference(1.0),
            ),
        ]);
        design.ensure_tier_ids();
        design.girdle_diameter_mm = Some(8.0);
        design.tier_targets.insert(
            design.tier_ids[0],
            pleochroma_cut_core::TierTarget::DepthMm(2.0),
        );
        design
    }

    #[test]
    fn the_plane_limit_fails_targets_and_meets_but_keeps_real_anchors_in_order() {
        let design = over_the_plane_cap();
        let solved = solve_cancellably(&design, &AtomicBool::new(false)).unwrap();
        assert_eq!(solved.len(), 3);
        assert!(matches!(solved[0].strategy, SolveStrategy::Failed));
        assert_eq!(
            solved[0].detail,
            "The solver cannot resolve this target above the plane limit. Reduce symmetry or split the design."
        );
        assert!(matches!(solved[1].strategy, SolveStrategy::Failed));
        assert_ne!(solved[1].detail, solved[0].detail);
        assert_eq!(solved[2].mast.to_bits(), 1.0_f64.to_bits());
        assert!(matches!(solved[2].strategy, SolveStrategy::ScaleReference));
        assert!(!usable_geometry(&design, &solved));

        // Use the solver's count on the same facets without any target. The
        // solver owns the count, including any planes reserved for the blank.
        let mut plain = design.clone();
        plain.tier_targets.clear();
        let Err(DesignSolveError::Solve(SolveError::TooManyPlanes { planes, max })) =
            plain.solve_with(&SolveControl::default())
        else {
            panic!("the same facets exceed the cap without a target");
        };
        assert_eq!(
            too_many_planes_message(&design),
            Some(format!(
                "This design has {planes} facet planes; the solver supports up to {max} -- reduce \
                 symmetry or split the design."
            ))
        );
    }

    /// FX06 seen pt 1: the plane-cap message follows the design's plane count, not the prose of
    /// any tier's `detail`. An over-cap design keeps its message and its status sentence when
    /// every `detail` is blank or translated; an under-cap design never gets them, whatever
    /// its `detail` says.
    #[test]
    fn the_plane_cap_message_follows_the_plane_count_not_the_detail_text() {
        use crate::view_model::solid_status::status_text_and_is_problem_from_solved;

        let over = over_the_plane_cap();
        let message = too_many_planes_message(&over).expect("the design is over the cap");
        assert!(message.contains("facet planes"), "{message}");
        assert!(message.contains("400"), "{message}");
        let solved = solve_cancellably(&over, &AtomicBool::new(false)).expect("the fallback");
        for text in ["", "translated text"] {
            let blanked: Vec<SolvedTier> = solved
                .iter()
                .map(|tier| SolvedTier {
                    detail: text.to_string(),
                    ..tier.clone()
                })
                .collect();
            assert_eq!(too_many_planes_message(&over), Some(message.clone()));
            let (status, is_problem) = status_text_and_is_problem_from_solved(&over, &blanked);
            assert_eq!(status, message, "detail {text:?}");
            assert!(is_problem);
        }
        let (status, is_problem) =
            crate::view_model::solid_status::status_text_and_is_problem_from_result(
                &over,
                &Ok(solved),
            );
        assert_eq!(status, message);
        assert!(is_problem);

        let under = crate::EditorSession::fresh().design;
        let mut solved = solve_cancellably(&under, &AtomicBool::new(false)).expect("solves");
        for tier in &mut solved {
            tier.detail = "design has 999 planes, above the 400-plane cap".to_string();
        }
        assert_eq!(too_many_planes_message(&under), None);
        let (status, _) = status_text_and_is_problem_from_solved(&under, &solved);
        assert!(!status.contains("facet planes"), "{status}");
    }

    /// Every plane of the solved arrangement becomes the half-space the tracer and GPU use,
    /// with the offset flipped to `GpuFacetPlane`'s sign and narrowed to `f32` bit for bit.
    #[test]
    fn the_gpu_planes_are_the_half_spaces_flipped() {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let solved = design.solve().expect("every tier is pinned");
        let planes = design.planes_from_solved(&solved);
        let gpu = gpu_planes(&planes).expect("the solved planes convert");
        assert_eq!(gpu.len(), planes.len());
        for (&(normal, offset), plane) in planes.iter().zip(&gpu) {
            let expected = normal.as_vec3().normalize();
            assert_eq!(
                plane.normal.map(f32::to_bits),
                expected.to_array().map(f32::to_bits)
            );
            assert_eq!(
                plane.d.to_bits(),
                pleochroma::cast::f64_to_f32(-offset).to_bits()
            );
        }
    }
}
