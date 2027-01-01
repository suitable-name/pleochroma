//! Tests for [`super`].

use super::*;
use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};

mod basis_tests;
mod outcome_tests;

/// The plan of the finished stone: [`plan_preview_limited`] at [`CutLimit::Finished`].
fn plan_preview(
    design: &Design,
    last_solved: Option<&[SolvedTier]>,
    dirty: &BTreeSet<usize>,
    solver: &dyn DirtySolver,
) -> PreviewPlan {
    plan_limited(design, last_solved, dirty, solver, CutLimit::Finished)
}

/// The basis a caller of the old `(last_solved, dirty)` pair meant: no masts is a full
/// solve, masts with nothing dirty are the masts of this design, masts with a dirty set are a
/// chain.
fn basis_of<'a>(
    last_solved: Option<&'a [SolvedTier]>,
    dirty: &'a BTreeSet<usize>,
) -> PlanBasis<'a> {
    match last_solved {
        None => PlanBasis::FullSolve,
        Some(masts) if dirty.is_empty() => PlanBasis::Current(masts),
        Some(previous) => PlanBasis::Chain { previous, dirty },
    }
}

/// [`plan_preview_limited`] with the masts and the dirty set the way the tests spell them
/// ([`basis_of`]).
fn plan_limited(
    design: &Design,
    last_solved: Option<&[SolvedTier]>,
    dirty: &BTreeSet<usize>,
    solver: &dyn DirtySolver,
    limit: CutLimit,
) -> PreviewPlan {
    plan_preview_limited(design, basis_of(last_solved, dirty), solver, limit)
}

/// Proves a branch of [`plan_preview_limited`] never falls through to `resolve_dirty`.
struct PanicSolver;

impl DirtySolver for PanicSolver {
    fn resolve_dirty(
        &self,
        _design: &Design,
        _previous: &[SolvedTier],
        _dirty: &BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        panic!("DirtySolver::resolve_dirty must not be called on this branch");
    }
}

/// Returns `result` immediately -- the "resolve finished" case.
struct InstantSolver {
    result: Vec<SolvedTier>,
}

impl DirtySolver for InstantSolver {
    fn resolve_dirty(
        &self,
        _design: &Design,
        _previous: &[SolvedTier],
        _dirty: &BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        Ok(self.result.clone())
    }
}

fn tier(name: &str, angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0],
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

fn pinned_design() -> Design {
    Design::new(
        PreformSpec::block(1.0, 1.0, 1.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![tier("Table", 0.0, MeetConstraint::ScaleReference(0.5))],
    )
}

/// One anchored (`ScaleReference`) tier plus one free (`MeetExisting`) tier in the
/// same block, just enough real structure for `Design::solve()` to succeed.
fn free_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![
            tier("C1", 30.0, MeetConstraint::ScaleReference(0.6)),
            tier("C2", 40.0, MeetConstraint::MeetExisting),
        ],
    )
}

#[test]
fn pinned_only_design_never_calls_the_solver() {
    let design = pinned_design();
    let plan = plan_preview(&design, None, &BTreeSet::new(), &PanicSolver);
    assert_eq!(plan.freshness, Freshness::Pinned);
    assert_ne!(plan.planes, [] as [(Vec3, f32); 0]);
    assert_eq!(plan.solved.map(|s| s.len()), Some(1));
}

#[test]
fn a_free_design_with_a_dirty_tier_resolves_fresh() {
    let design = free_design();
    let previous = design.solve().expect("fixture must solve");
    let solver = InstantSolver {
        result: previous.clone(),
    };
    let dirty = BTreeSet::from([1]);

    let plan = plan_preview(&design, Some(&previous), &dirty, &solver);
    assert_eq!(plan.freshness, Freshness::Fresh);
    assert!(plan.solved.is_some());
    assert_ne!(plan.planes, [] as [(Vec3, f32); 0]);
}

#[test]
fn misaligned_previous_falls_back_to_a_full_solve() {
    let design = free_design();
    // Wrong length: stands in for a `last_solved` left over from before an
    // `AddTier`/`RemoveTier` edit.
    let stale_previous: Vec<SolvedTier> = Vec::new();
    let dirty = BTreeSet::from([1]);

    let plan = plan_preview(&design, Some(&stale_previous), &dirty, &PanicSolver);
    assert_eq!(plan.freshness, Freshness::Fresh);
    assert_eq!(plan.solved.map(|s| s.len()), Some(design.tiers.len()));
}

#[test]
fn no_previous_at_all_also_falls_back_to_a_full_solve() {
    let design = free_design();
    let plan = plan_preview(&design, None, &BTreeSet::new(), &PanicSolver);
    assert_eq!(plan.freshness, Freshness::Fresh);
    assert!(plan.solved.is_some());
}

/// A cut step limit must actually shrink the drawn arrangement relative to the same
/// design's finished plan, not just pass through as a no-op.
#[test]
fn a_step_limit_truncates_the_drawn_plane_arrangement() {
    let design = free_design();
    let full = plan_preview(&design, None, &BTreeSet::new(), &PanicSolver);
    let truncated = plan_limited(
        &design,
        None,
        &BTreeSet::new(),
        &PanicSolver,
        CutLimit::Steps(1),
    );
    assert_eq!(full.freshness, Freshness::Fresh);
    assert_eq!(truncated.freshness, Freshness::Fresh);
    assert!(
        truncated.planes.len() < full.planes.len(),
        "stopping after step 1 must drop tier 1's own facet(s) from the drawn \
             arrangement: full={}, truncated={}",
        full.planes.len(),
        truncated.planes.len()
    );
}

/// `limit_visible_tiers` names the flat tiers whose slices the drawn planes keep, and
/// says nothing (`None`) for the finished stone.
#[test]
fn limit_visible_tiers_names_the_tiers_a_cut_keeps() {
    let design = free_design();
    assert_eq!(limit_visible_tiers(&design, CutLimit::Finished), None);
    assert_eq!(
        limit_visible_tiers(&design, CutLimit::Steps(0)),
        Some(vec![false, false]),
        "the rough has no tier"
    );
    assert_eq!(
        limit_visible_tiers(&design, CutLimit::Steps(1)),
        Some(vec![true, false])
    );
    assert_eq!(
        limit_visible_tiers(&design, CutLimit::Steps(design.preview_step_count())),
        None,
        "the last step is the finished stone"
    );
    assert_eq!(limit_visible_tiers(&design, CutLimit::Steps(99)), None);
}

/// A cut is described for both kinds of tier, and its flat list is the one of
/// `limit_visible_tiers`.
#[test]
fn a_cut_names_the_concave_tiers_it_keeps() {
    let design = Design::concave_fixture();
    let order = design.preview_steps();
    let groove = order
        .iter()
        .position(|step| *step == TierRef::Concave(0))
        .expect("the groove is a cutting step");
    assert_eq!(groove, 3, "the groove is the fourth step");
    for steps in 0..order.len() {
        let limit = CutLimit::Steps(steps);
        let cut = limit_cut_tiers(&design, limit).expect("a partial cut");
        assert_eq!(Some(&cut.flat), limit_visible_tiers(&design, limit).as_ref());
        assert_eq!(cut.concave[0], steps > groove, "after {steps} steps");
        assert_eq!(cut.flat.len(), design.tiers.len());
        assert_eq!(cut.concave.len(), design.concave_tiers.len());
    }
    for limit in [
        CutLimit::Finished,
        CutLimit::Steps(order.len()),
        CutLimit::Steps(99),
    ] {
        assert_eq!(limit_cut_tiers(&design, limit), None, "{limit:?}");
    }
    let flat_only = limit_cut_tiers(&free_design(), CutLimit::Steps(1)).expect("a partial cut");
    assert_eq!(flat_only.concave, [] as [bool; 0]);
}

#[test]
fn a_cut_hides_what_it_does_not_keep() {
    let cut = CutTiers {
        flat: vec![true, false],
        concave: vec![false, true],
    };
    let tiers = [
        TierRef::Flat(0),
        TierRef::Flat(1),
        TierRef::Flat(9),
        TierRef::Concave(0),
        TierRef::Concave(1),
        TierRef::Concave(9),
    ];
    assert_eq!(
        tiers.map(|tier| cut.hides(tier)),
        [false, true, false, true, false, false]
    );
}

/// The restriction agrees with the planes actually drawn: the count of facet planes
/// a cut keeps is the preform's plus the visible tiers' own.
#[test]
fn the_visible_tiers_account_for_the_drawn_plane_count() {
    let design = free_design();
    let solved = design.solve().expect("fixture must solve");
    let preform = design.preform.planes().len();
    let full = planes_for_display(&design, &solved, CutLimit::Finished).len();
    let one_step = planes_for_display(&design, &solved, CutLimit::Steps(1)).len();
    let rough = planes_for_display(&design, &solved, CutLimit::Steps(0)).len();
    assert_eq!(rough, preform);
    let flags = limit_visible_tiers(&design, CutLimit::Steps(1)).expect("a partial cut");
    let masts = pleochroma_cut_core::AlignedMasts::new(&design, &solved).expect("aligned");
    let map = crate::facet_map::FacetMap::from_design_cut(&design, &masts, &[], Some(&flags));
    assert_eq!(map.facet_count(), one_step);
    assert!(one_step > rough && one_step < full);
}

/// A step limit at or past the last step gives the full arrangement.
#[test]
fn a_step_limit_past_the_last_step_matches_the_full_arrangement() {
    let design = free_design();
    let full = plan_preview(&design, None, &BTreeSet::new(), &PanicSolver);
    let uncut = plan_limited(
        &design,
        None,
        &BTreeSet::new(),
        &PanicSolver,
        CutLimit::Steps(design.preview_step_count() + 3),
    );
    assert_eq!(full.planes.len(), uncut.planes.len());
}

/// A design stored crown-first with a pavilion groove: the planes must follow cutting
/// order like the tools do, or the groove is carved into a stone with no pavilion. The
/// first steps of the reversed design are the ones of the design stored in cutting order.
#[test]
fn a_step_limit_follows_cutting_order_for_the_planes_of_a_concave_design() {
    let stored_in_order = Design::concave_fixture();
    let mut reversed = stored_in_order.clone();
    // Stored: C40, C32, P-38, P-42, G90; cut: P-38, P-42, G90, (Groove), C40, C32, ...
    reversed.tiers.reverse();
    for steps in 1..=3 {
        let in_order = plan_with(&stored_in_order, None, CutLimit::Steps(steps), &PanicSolver);
        let after = plan_with(&reversed, None, CutLimit::Steps(steps), &PanicSolver);
        assert!(after.solved.is_some());
        assert_eq!(
            after.planes.len(),
            in_order.planes.len(),
            "step {steps} draws the same tiers whatever the storage order"
        );
    }
}

/// A design whose only tiers are free, so there is no anchor to solve from.
fn unsolvable_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![
            tier("C1", 30.0, MeetConstraint::MeetExisting),
            tier("C2", 40.0, MeetConstraint::MeetExisting),
        ],
    )
}

/// Fails every solve with one error, so a test reaches the `Err` arm of the planner on
/// the branch it chooses (a full solve or a dirty resolve).
struct ErrSolver {
    err: DesignSolveError,
}

impl ErrSolver {
    /// The error the real solve of `design` returns.
    fn of_the_solve_of(design: &Design) -> Self {
        Self {
            err: design.solve().expect_err("the design must not solve"),
        }
    }
}

impl DirtySolver for ErrSolver {
    fn solve(&self, _design: &Design) -> Result<Vec<SolvedTier>, DesignSolveError> {
        Err(self.err.clone())
    }

    fn resolve_dirty(
        &self,
        _design: &Design,
        _previous: &[SolvedTier],
        _dirty: &BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        Err(self.err.clone())
    }
}

/// The `Err` arm on an aligned `last_solved` with a dirty tier: the failed resolve is
/// `Unsolvable`, chains no masts, and the stone drawn is the one the previous masts
/// describe, dimmed. Fails if that arm drew nothing, dropped the held stone, or reported
/// the plan as fresh or not held over.
#[test]
fn an_aligned_previous_whose_resolve_fails_is_held_over_with_its_own_stone() {
    let design = unsolvable_design();
    let solver = ErrSolver::of_the_solve_of(&design);
    let previous = vec![SolvedTier::given(0.5), SolvedTier::given(0.6)];

    let plan = plan_limited(
        &design,
        Some(&previous),
        &BTreeSet::from([1]),
        &solver,
        CutLimit::Finished,
    );

    assert_eq!(plan.freshness, Freshness::Unsolvable(solver.err));
    assert!(plan.solved.is_none(), "a failed resolve chains no masts");
    assert!(plan.held_over, "the held stone is drawn dimmed");
    assert_ne!(plan.planes, [] as [(Vec3, f32); 0]);
    assert_eq!(
        plan.planes,
        narrow_planes(design.planes_from_solved(&previous)),
        "the stone held over is the previous masts' own"
    );
}

/// A design without tiers has nothing to solve: it takes the pinned path (no solver call)
/// and draws the preform alone, whatever the limit. Fails if the planner solved, panicked
/// on the empty mast list, or drew anything but the rough.
#[test]
fn a_design_without_tiers_plans_the_preform_alone() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        Vec::new(),
    );
    for limit in [CutLimit::Finished, CutLimit::Steps(0), CutLimit::Steps(1)] {
        let plan = plan_with(&design, None, limit, &PanicSolver);
        assert_eq!(plan.freshness, Freshness::Pinned, "{limit:?}");
        assert_eq!(plan.solved.as_ref().map(Vec::len), Some(0), "{limit:?}");
        assert_eq!(
            plan.planes.len(),
            design.preform.planes().len(),
            "{limit:?}"
        );
        assert!(!plan.held_over, "{limit:?}");
    }
}

/// One mast, standing in for a `last_solved` that predates an add or remove.
fn one_stale_mast() -> Vec<SolvedTier> {
    vec![SolvedTier {
        mast: 0.5,
        strategy: SolveStrategy::ScaleReference,
        detail: "stale".to_string(),
    }]
}

fn plan_with(
    design: &Design,
    last_solved: Option<&[SolvedTier]>,
    limit: CutLimit,
    solver: &dyn DirtySolver,
) -> PreviewPlan {
    plan_limited(design, last_solved, &BTreeSet::new(), solver, limit)
}

/// A design that does not solve, planned against a misaligned `last_solved` (after an add
/// or remove), must not panic: `planes_through_tier` would, and a dead plan worker stops
/// every later replan. Every limit draws nothing and reports why.
#[test]
fn an_unsolvable_design_with_misaligned_masts_does_not_panic() {
    let design = unsolvable_design();
    let stale = one_stale_mast();
    for limit in [
        CutLimit::Finished,
        CutLimit::Steps(1),
        CutLimit::Steps(2),
        CutLimit::Steps(99),
    ] {
        let plan = plan_with(&design, Some(&stale), limit, &PanicSolver);
        assert!(
            matches!(plan.freshness, Freshness::Unsolvable(_)),
            "{limit:?} must report the solve failure"
        );
        assert!(plan.planes.is_empty(), "{limit:?} has no masts to draw");
        assert!(plan.solved.is_none());
    }
    let none = plan_with(&design, None, CutLimit::Steps(1), &PanicSolver);
    assert!(none.planes.is_empty(), "no last solve: nothing to draw");
}

/// The rough needs no masts, so it is drawn even when the design does not solve.
#[test]
fn the_rough_is_drawn_even_when_the_design_does_not_solve() {
    let design = unsolvable_design();
    let plan = plan_with(&design, None, CutLimit::Steps(0), &PanicSolver);
    assert!(matches!(plan.freshness, Freshness::Unsolvable(_)));
    assert_eq!(plan.planes.len(), design.preform.planes().len());
}

/// Only a picture that rests on masts that are not current is held over. The
/// rough rests on none, so an unsolvable design's rough is a valid stone; the same design at
/// step one or finished is held over, and a solved plan never is.
#[test]
fn only_a_plan_that_shows_a_tier_of_an_unsolvable_design_is_held_over() {
    let design = unsolvable_design();
    let solver = ErrSolver::of_the_solve_of(&design);
    // A dirty tier makes the aligned list resolve (and fail); an empty set would return the
    // list itself as current.
    let dirty = BTreeSet::from([0]);
    let held =
        |limit, last: Option<&[SolvedTier]>| plan_limited(&design, last, &dirty, &solver, limit);
    let previous = vec![SolvedTier::given(0.5), SolvedTier::given(0.6)];
    for last in [None, Some(previous.as_slice())] {
        assert!(!held(CutLimit::Steps(0), last).held_over, "the rough");
        assert!(held(CutLimit::Steps(1), last).held_over, "step one");
        assert!(held(CutLimit::Finished, last).held_over, "finished");
    }
    let current = plan_with(&free_design(), None, CutLimit::Finished, &PanicSolver);
    assert!(!current.held_over, "a solved plan is current");
}

#[test]
fn the_rough_draws_the_preform_alone_and_still_chains_every_mast() {
    let design = free_design();
    let plan = plan_with(&design, None, CutLimit::Steps(0), &PanicSolver);
    assert_eq!(plan.freshness, Freshness::Fresh);
    assert_eq!(plan.planes.len(), design.preform.planes().len());
    assert_eq!(
        plan.solved.map(|masts| masts.len()),
        Some(design.tiers.len()),
        "the next edit diffs against all the masts, not the shown ones"
    );
}

#[test]
fn steps_count_whole_tiers_and_the_last_step_is_the_finished_stone() {
    let design = free_design();
    let finished = plan_with(&design, None, CutLimit::Finished, &PanicSolver);
    let one = plan_with(&design, None, CutLimit::Steps(1), &PanicSolver);
    let all = plan_with(
        &design,
        None,
        CutLimit::Steps(design.preview_step_count()),
        &PanicSolver,
    );
    let rough = design.preform.planes().len();
    assert_eq!(one.planes.len(), rough + 1, "one tier, one facet plane");
    assert!(one.planes.len() < finished.planes.len());
    assert_eq!(all.planes, finished.planes);
    let first_tier = design.try_planes_after_steps(&design.solve().expect("solves"), 1);
    assert_eq!(
        Some(one.planes.len()),
        first_tier.ok().map(|planes| planes.len()),
        "the plan's step one is the design's own first cutting step"
    );
}

/// The chain branch ([`PlanBasis::Chain`]: earlier masts, a dirty tier, a `resolve_dirty`) must
/// honour the step limit too, not only the full-solve branch.
#[test]
fn a_step_limit_applies_on_the_chain_branch_too() {
    let design = free_design();
    let previous = design.solve().expect("fixture must solve");
    let solver = InstantSolver {
        result: previous.clone(),
    };
    let plan = plan_limited(
        &design,
        Some(&previous),
        &BTreeSet::from([1]),
        &solver,
        CutLimit::Steps(1),
    );
    assert_eq!(plan.freshness, Freshness::Fresh);
    assert_eq!(plan.planes.len(), design.preform.planes().len() + 1);
    assert_eq!(plan.solved.map(|masts| masts.len()), Some(2));
}

/// Guard row: this file names no partial-graph branch, because the planner has the chain branch
/// only (the word is assembled below so the guard does not match itself).
#[test]
fn the_tests_speak_of_the_chain_branch_only() {
    let source = include_str!("tests.rs");
    let stale = ["sub", "graph"].concat();
    let hits: Vec<&str> = source
        .lines()
        .filter(|line| line.to_lowercase().contains(&stale))
        .collect();
    assert_eq!(hits.len(), 0, "stale words: {hits:?}");
}

#[test]
fn display_geometry_of_a_planar_design_has_no_tools_and_follows_the_limit() {
    let design = free_design();
    let solved = design.solve().expect("fixture must solve");
    let finished = display_geometry(&design, &solved, CutLimit::Finished);
    assert_eq!(finished.planes, design.planes_from_solved(&solved));
    assert!(finished.tools.is_empty() && finished.placements.is_empty());
    let rough = display_geometry(&design, &solved, CutLimit::Steps(0));
    assert_eq!(rough.planes.len(), design.preform.planes().len());
    let one = display_geometry(&design, &solved, CutLimit::Steps(1));
    assert_eq!(one.planes.len(), rough.planes.len() + 1);
}

#[test]
fn display_geometry_never_panics_on_misaligned_masts() {
    let design = free_design();
    let stale = one_stale_mast();
    for limit in [CutLimit::Finished, CutLimit::Steps(1)] {
        let geometry = display_geometry(&design, &stale, limit);
        assert!(geometry.planes.is_empty(), "{limit:?}");
        assert!(geometry.tools.is_empty(), "{limit:?}");
    }
    let rough = display_geometry(&design, &stale, CutLimit::Steps(0));
    assert_eq!(rough.planes.len(), design.preform.planes().len());
}

/// Planes and tools of one step come from the same cut: the groove (cut after the
/// pavilion and girdle tiers) appears at the step that cuts it, adds no plane, and the
/// finished stone carries both tool kinds.
#[test]
fn display_geometry_pairs_each_step_s_tools_with_its_planes() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture solves");
    let tools_after = |steps: usize| display_geometry(&design, &solved, CutLimit::Steps(steps));
    assert!(tools_after(0).tools.is_empty(), "the rough has no tools");
    assert!(tools_after(3).tools.is_empty(), "the groove is step 4");
    let grooved = tools_after(4);
    assert_eq!(grooved.tools.len(), 8);
    assert_eq!(grooved.planes, tools_after(3).planes);
    assert_eq!(grooved.placements.len(), grooved.tools.len());
    assert_eq!(tools_after(7).tools.len(), 12);
    let finished = display_geometry(&design, &solved, CutLimit::Finished);
    assert_eq!(finished.tools.len(), 12);
    assert_eq!(finished.planes, tools_after(7).planes);
}

/// The "CrackOtto-Step" design (103 tiers), read from the design library
/// (`pleochroma_vault::test_designs`; `None` when it is missing, and the test skips), as a
/// full [`Design`], not raw planes: every tier is implicit
/// `MeetExisting`, so one `ScaleReference` anchor is bootstrapped per
/// crown/pavilion/girdle block from that tier's real recorded mast, leaving the
/// rest genuinely free.
///
/// `#[cfg(not(target_arch = "wasm32"))]`: its only caller
/// (`timing_resolve_dirty_on_crackotto_step_103_tier`) is gated the same way.
#[cfg(not(target_arch = "wasm32"))]
fn crackotto_step_design() -> Option<Design> {
    let text = pleochroma_vault::test_designs::asc(
        pleochroma_vault::test_designs::TestDesign::CrackOttoStep,
    )?;
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture must parse");
    Some(Design::from_asc_schedule_with_meets(
        PreformSpec::block(2.0, 1.0, 2.0),
        &schedule,
    ))
}

/// Timing measurement, not a correctness check. It calls `Design::resolve_dirty` directly
/// with `std::time::Instant`. It is gated off wasm32 as well as `#[ignore]`d, since
/// `Instant::now` panics on `wasm32-unknown-unknown` (see the crate README).
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "timing measurement, not a correctness check -- run with \
                --release --ignored --nocapture"]
fn timing_resolve_dirty_on_crackotto_step_103_tier() {
    let Some(design) = crackotto_step_design() else {
        return;
    };
    assert_eq!(
        design.tiers.len(),
        103,
        "fixture must have its real tier count"
    );
    let baseline = design.solve().expect("must solve to get a starting point");

    let mut edited = design;
    edited.tiers[20].angle_deg += 0.5;
    let dirty = BTreeSet::from([20]);

    let start = std::time::Instant::now();
    let result = edited
        .resolve_dirty(&baseline, &dirty)
        .expect("chain resolve");
    let elapsed = start.elapsed();
    assert_eq!(result.len(), 103);

    println!("CrackOtto-Step (103 tiers): resolve_dirty for a single-tier edit: {elapsed:?}");
}

/// The Rich Teaching Design (four `ScaleReference` tiers) with a 6.5 mm girdle width.
fn rich_teaching_design() -> Design {
    let spec = pleochroma_cut_core::templates::TEMPLATES
        .iter()
        .find(|spec| spec.name == "Rich Teaching Design")
        .expect("the Rich Teaching Design template exists");
    let mut design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    design.girdle_diameter_mm = Some(6.5);
    design
}

/// Authors a target the way the editor does: the tier holds the `ScaleReference(0.0)`
/// placeholder and `tier_targets` gets the entry.
fn author_target_as_the_editor_does(
    design: &mut Design,
    tier: usize,
    target: pleochroma_cut_core::design::TierTarget,
) {
    let id = design.tier_id_at(tier).expect("tier must exist");
    design.tiers[tier].constraint = MeetConstraint::ScaleReference(0.0);
    design.tier_targets.insert(id, target);
}

#[test]
fn a_pinned_design_with_a_tier_target_is_solved_not_read_off() {
    let mut design = rich_teaching_design();
    assert_eq!(design.tiers[0].name, "Pavilion Main");
    // Without a target the fast path stays.
    let untargeted = plan_preview(&design, None, &BTreeSet::new(), &PanicSolver);
    assert_eq!(untargeted.freshness, Freshness::Pinned);
    assert!(is_pinned(&design));

    author_target_as_the_editor_does(
        &mut design,
        0,
        pleochroma_cut_core::design::TierTarget::DepthMm(2.2),
    );
    assert!(
        !is_pinned(&design),
        "a target keeps the design off the fast path"
    );
    let plan = plan_preview(&design, None, &BTreeSet::new(), &RealSolver);
    assert_ne!(plan.freshness, Freshness::Pinned);
    let expected: Vec<f64> = design
        .solve()
        .expect("the targeted design solves")
        .iter()
        .map(|tier| tier.mast)
        .collect();
    let masts: Vec<f64> = plan
        .solved
        .expect("a solved plan")
        .iter()
        .map(|tier| tier.mast)
        .collect();
    assert_eq!(masts, expected);
    assert!(
        masts[0] > 0.1,
        "the target tier is resolved, not the 0.0 placeholder: {}",
        masts[0]
    );
}
