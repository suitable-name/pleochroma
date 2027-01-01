//! What the planner draws and when it solves: the finished solve is the stone drawn,
//! a redraw without a design change does not solve, failed tiers
//! are not drawn as solved, pinned masts are the solver's and the tools of
//! a plan come from the masts of its planes.

use super::*;
use crate::preview::{
    CameraPose, ViewMode,
    view::{self, ReplanBasis, ReplanInputs},
};
use pleochroma_cut_core::design::TierTarget;
use std::{cell::Cell, sync::Arc};

/// Counts every solve it is asked for, a full one or a dirty one, and answers each with
/// `answer`, so a test controls which masts the planner receives.
struct CountingSolver {
    calls: Cell<usize>,
    answer: Vec<SolvedTier>,
}

impl CountingSolver {
    fn answering(masts: &[SolvedTier]) -> Self {
        Self {
            calls: Cell::new(0),
            answer: masts.to_vec(),
        }
    }

    fn answer(&self) -> Vec<SolvedTier> {
        self.calls.set(self.calls.get() + 1);
        self.answer.clone()
    }
}

impl DirtySolver for CountingSolver {
    fn solve(&self, _design: &Design) -> Result<Vec<SolvedTier>, DesignSolveError> {
        Ok(self.answer())
    }

    fn resolve_dirty(
        &self,
        _design: &Design,
        _previous: &[SolvedTier],
        _dirty: &BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        Ok(self.answer())
    }
}

fn inputs_for(design: &Design, basis: ReplanBasis) -> ReplanInputs<'static> {
    ReplanInputs {
        design: Arc::new(design.clone()),
        generation: 1,
        basis,
        camera: CameraPose {
            roll: 0.0,
            pan: [0.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            distance: 5.0,
        },
        size: (16, 16),
        selected_tier: None,
        custom_materials: &[],
        view_mode: ViewMode::Solid,
        tint_preform: true,
        enlarged_panel: None,
        cut_steps: None,
    }
}

/// The call the pipeline makes for a replan job: the planner on the job's own fields.
fn plan_as_the_pipeline_does(inputs: ReplanInputs<'_>, solver: &dyn DirtySolver) -> PreviewPlan {
    let job = view::plan_job(inputs);
    plan_preview_limited(
        &job.design,
        job.basis.as_plan_basis(),
        solver,
        job.cut_limit(),
    )
}

/// The same masts with every mast scaled: a solve that differs from the previous one.
fn scaled(masts: &[SolvedTier], factor: f64) -> Vec<SolvedTier> {
    masts
        .iter()
        .map(|tier| SolvedTier {
            mast: tier.mast * factor,
            strategy: tier.strategy,
            detail: tier.detail.clone(),
        })
        .collect()
}

/// The stone drawn is the solve that finished, not the previous stone with the new
/// design's angles. The fake solver returns masts that differ from the previous ones; the
/// old planner drew the previous masts whenever its clock said the solve took long.
#[test]
fn the_planned_stone_carries_the_masts_the_solver_returned() {
    let mut design = Design::concave_fixture();
    let previous = design.solve().expect("the fixture solves");
    // A free tier keeps the design off the pinned path.
    design.tiers[4].constraint = MeetConstraint::MeetExisting;
    let returned = scaled(&previous, 1.2);
    let solver = CountingSolver::answering(&returned);

    let plan = plan_limited(
        &design,
        Some(&previous),
        &BTreeSet::from([4]),
        &solver,
        CutLimit::Finished,
    );

    assert_eq!(plan.freshness, Freshness::Fresh);
    assert_eq!(solver.calls.get(), 1);
    assert_eq!(
        plan.planes,
        narrow_planes(design.planes_from_solved(&returned))
    );
    assert_ne!(
        plan.planes,
        narrow_planes(design.planes_from_solved(&previous)),
        "the previous masts are never drawn"
    );
    let chained: Vec<u64> = plan
        .solved
        .as_ref()
        .expect("a solve chains its masts")
        .iter()
        .map(|tier| tier.mast.to_bits())
        .collect();
    let expected: Vec<u64> = returned.iter().map(|tier| tier.mast.to_bits()).collect();
    assert_eq!(chained, expected);
}

/// The concave tools of a planned frame come from the masts of its planes.
#[test]
fn the_tools_of_a_plan_come_from_the_masts_of_its_planes() {
    let mut design = Design::concave_fixture();
    let previous = design.solve().expect("the fixture solves");
    design.tiers[4].constraint = MeetConstraint::MeetExisting;
    let returned = scaled(&previous, 1.2);
    let solver = CountingSolver::answering(&returned);

    let plan = plan_limited(
        &design,
        Some(&previous),
        &BTreeSet::from([4]),
        &solver,
        CutLimit::Finished,
    );

    let (own_tools, own_placements) = display_tools(&design, &returned, CutLimit::Finished);
    assert_eq!(own_tools.len(), 12, "eight groove placements, four dimples");
    assert_eq!(plan.tools, own_tools);
    assert_eq!(plan.placements, own_placements);
    let (previous_tools, _) = display_tools(&design, &previous, CutLimit::Finished);
    assert_ne!(
        plan.tools, previous_tools,
        "tools measured against the previous stone are not drawn"
    );
}

/// A selection, the preform toggle, the Cut slider and a panel change leave the
/// design as it was, so the planner does not solve.
#[test]
fn a_redraw_without_a_design_change_does_not_solve() {
    type Change = for<'a, 'b> fn(&'a mut ReplanInputs<'b>);
    let design = free_design();
    let masts = design.solve().expect("fixture must solve");
    let solver = CountingSolver::answering(&masts);
    let changes: [(&str, Change); 5] = [
        ("no change", |_| {}),
        ("a tier selection", |inputs| inputs.selected_tier = Some(1)),
        ("the preform toggle", |inputs| inputs.tint_preform = false),
        ("the Cut slider", |inputs| inputs.cut_steps = Some(1)),
        ("a panel change", |inputs| {
            inputs.enlarged_panel = Some(crate::diagram2d::PanelKind::Pavilion);
        }),
    ];
    for (what, change) in changes {
        // The design the view holds the solve of.
        let mut inputs = inputs_for(&design, view::replan_basis(&design, Some(&masts), None));
        change(&mut inputs);
        let plan = plan_as_the_pipeline_does(inputs, &solver);
        assert_eq!(plan.freshness, Freshness::Fresh, "{what}");
        assert!(plan.solved.is_some(), "{what}: the masts are chained on");
        assert!(!plan.planes.is_empty(), "{what}: the stone is drawn");

        // The design the view planned earlier, unchanged.
        let basis = view::replan_basis(&design.clone(), None, Some((&design, &masts)));
        let mut inputs = inputs_for(&design, basis);
        change(&mut inputs);
        plan_as_the_pipeline_does(inputs, &solver);
    }
    assert_eq!(
        solver.calls.get(),
        0,
        "no redraw of an unchanged design solves"
    );
}

/// Each edit that changes an input of the solve is solved once, through the basis the
/// view builds for it.
fn solve_input_edits() -> Vec<(&'static str, Design, Design)> {
    let base = free_design();
    let edit = |change: fn(&mut Design)| {
        let mut edited = base.clone();
        change(&mut edited);
        edited
    };
    let mut zero_angle = base.clone();
    zero_angle.tiers[0].angle_deg = 0.0;
    let mut negative_zero_angle = zero_angle.clone();
    negative_zero_angle.tiers[0].angle_deg = -0.0;
    vec![
        (
            "a tier angle",
            base.clone(),
            edit(|d| d.tiers[0].angle_deg += 0.5),
        ),
        ("the sign of a zero angle", zero_angle, negative_zero_angle),
        (
            "a tier target",
            base.clone(),
            edit(|d| {
                let id = d.tier_id_at(0).expect("tier 0 exists");
                d.tier_targets.insert(id, TierTarget::DepthMm(2.2));
            }),
        ),
        (
            "the girdle width",
            base.clone(),
            edit(|d| d.girdle_diameter_mm = Some(6.5)),
        ),
        (
            "the preform",
            base.clone(),
            edit(|d| d.preform = PreformSpec::block(2.0, 1.0, 2.5)),
        ),
        (
            "a cheater offset",
            base.clone(),
            edit(|d| {
                d.cheater_offsets_deg.insert(0, 1.5);
            }),
        ),
        (
            "a concave tier",
            base.clone(),
            edit(|d| {
                d.concave_tiers
                    .push(Design::concave_fixture().concave_tiers[0].clone());
                d.ensure_concave_tier_ids();
            }),
        ),
        (
            "the index offset, however small",
            base.clone(),
            edit(|d| d.meta.gear_index_offset = 1e-9),
        ),
        (
            "the symmetry order",
            base.clone(),
            edit(|d| d.meta.symmetry_order = 4),
        ),
        (
            "the mirror",
            base.clone(),
            edit(|d| d.meta.mirror = !d.meta.mirror),
        ),
        ("the gear", base.clone(), edit(|d| d.meta.gear_teeth = 80)),
    ]
}

/// A change of any input of the solve is
/// solved, once; an unchanged design is not.
#[test]
fn a_change_of_each_solve_input_solves_once() {
    let masts = free_design().solve().expect("fixture must solve");
    for (what, base, edited) in solve_input_edits() {
        let solver = CountingSolver::answering(&masts);
        let basis = view::replan_basis(&edited, None, Some((&base, &masts)));
        let plan = plan_as_the_pipeline_does(inputs_for(&edited, basis), &solver);
        assert_eq!(solver.calls.get(), 1, "{what} solves once");
        assert_eq!(plan.freshness, Freshness::Fresh, "{what}");

        let unchanged = CountingSolver::answering(&masts);
        let basis = view::replan_basis(&base, None, Some((&base, &masts)));
        plan_as_the_pipeline_does(inputs_for(&base, basis), &unchanged);
        assert_eq!(unchanged.calls.get(), 0, "{what}: the unchanged base");
    }
}

/// Two designs that solve alike share their masts; one that differs in any input does not.
#[test]
fn the_designs_of_the_edits_solve_alike_only_when_nothing_changed() {
    for (what, base, edited) in solve_input_edits() {
        assert!(base.solves_like(&base.clone()), "{what}");
        assert!(!base.solves_like(&edited), "{what}");
    }
}

fn failed_tier(detail: &str) -> SolvedTier {
    SolvedTier {
        mast: 0.6,
        strategy: SolveStrategy::Failed,
        detail: detail.to_string(),
    }
}

/// A solve that returns a failed tier is planned like an unsolvable design.
#[test]
fn a_solve_with_failed_tiers_is_not_drawn_as_solved() {
    let design = free_design();
    let previous = design.solve().expect("fixture must solve");
    let reason = "design has 410 planes, above the 400-plane cap for candidate-vertex enumeration";
    let mut returned = previous.clone();
    returned[1] = failed_tier(reason);
    let solver = CountingSolver::answering(&returned);

    let plan = plan_preview(&design, Some(&previous), &BTreeSet::from([1]), &solver);

    assert!(plan.solved.is_none(), "placeholder masts are not chained");
    assert!(plan.held_over, "the stone is drawn dimmed");
    assert_eq!(
        plan.freshness,
        Freshness::FailedTiers(vec![FailedTier {
            index: 1,
            name: "C2".to_string(),
            detail: reason.to_string(),
        }])
    );
    assert_eq!(
        plan.freshness.unsolvable_status().as_deref(),
        Some(
            "Preview cannot be solved: tier C2 failed: design has 410 planes, above the \
             400-plane cap for candidate-vertex enumeration."
        ),
        "the status names the tier and the solver's reason"
    );
    assert_eq!(
        plan.planes,
        narrow_planes(design.planes_from_solved(&previous)),
        "the stone held over is the previous one"
    );

    let answering = CountingSolver::answering(&previous);
    let ok = plan_preview(&design, Some(&previous), &BTreeSet::from([1]), &answering);
    assert_eq!(ok.freshness, Freshness::Fresh);
    assert_eq!(ok.freshness.unsolvable_status(), None);
    assert!(!ok.held_over, "a solve without failed tiers is not dimmed");
}

/// Tiers with the same reason are named together, each other reason on its own.
#[test]
fn failed_tiers_with_one_reason_are_named_together() {
    let failed = |index: usize, name: &str, detail: &str| FailedTier {
        index,
        name: name.to_string(),
        detail: detail.to_string(),
    };
    let status = Freshness::FailedTiers(vec![
        failed(0, "C1", "too many planes"),
        failed(1, "C2", "too many planes"),
        failed(2, "P1", "cancelled"),
    ])
    .unsolvable_status();
    assert_eq!(
        status.as_deref(),
        Some(
            "Preview cannot be solved: tiers C1, C2 failed: too many planes; tier P1 failed: cancelled."
        )
    );
}

/// The masts of an all-pinned design equal `Design::solve`, field for field, a
/// negative mast included (the solver stores the absolute value).
#[test]
fn pinned_masts_equal_what_a_solve_returns() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![
            tier("C1", 30.0, MeetConstraint::ScaleReference(0.6)),
            tier("C2", 40.0, MeetConstraint::ScaleReference(-0.4)),
        ],
    );
    let plan = plan_preview(&design, None, &BTreeSet::new(), &PanicSolver);
    assert_eq!(plan.freshness, Freshness::Pinned);
    let pinned = plan.solved.expect("a pinned plan carries its masts");
    let solved = design.solve().expect("a design of anchors solves");
    assert_eq!(pinned.len(), solved.len());
    for (planner, solver) in pinned.iter().zip(&solved) {
        assert_eq!(planner.mast.to_bits(), solver.mast.to_bits());
        assert_eq!(planner.strategy, solver.strategy);
        assert_eq!(planner.detail, solver.detail);
    }
    assert!(
        pinned[1].mast > 0.0,
        "the stored mast is the absolute value"
    );
}

/// A pinned mast that is not a finite number makes the design unsolvable, with the
/// solver's reason, instead of drawing a stone from it.
#[test]
fn a_non_finite_pinned_mast_is_unsolvable() {
    for bad in [f64::NAN, f64::INFINITY] {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta {
                gear_teeth: 96,
                symmetry_order: 8,
                refractive_index: 1.54,
                ..ScheduleMeta::default()
            },
            vec![tier("C1", 30.0, MeetConstraint::ScaleReference(bad))],
        );
        assert!(is_pinned(&design));
        let plan = plan_preview(&design, None, &BTreeSet::new(), &PanicSolver);
        assert!(
            matches!(plan.freshness, Freshness::Unsolvable(_)),
            "{bad}: {:?}",
            plan.freshness
        );
        assert!(plan.solved.is_none());
        assert!(plan.freshness.unsolvable_status().is_some());
    }
}

/// The arrangement of the tiers a concave design shows is the one cut-core builds
/// for them, cheater offsets included.
#[test]
fn the_visible_tiers_of_a_concave_design_are_cut_cores_planes() {
    let mut design = Design::concave_fixture();
    // Stored crown-first: the shown tiers are not a stored prefix.
    design.tiers.reverse();
    design.cheater_offsets_deg.insert(3, 2.5);
    let solved = design.solve().expect("the fixture solves");
    let limit = CutLimit::Steps(2);
    let visible = limit_visible_tiers(&design, limit).expect("a partial cut has a tier mask");
    assert!(
        visible.iter().any(|&shown| !shown) && visible.iter().any(|&shown| shown),
        "the premise: some tiers are hidden"
    );
    let expected = design
        .try_planes_for_visible_tiers(&solved, &visible)
        .expect("the masts line up");
    assert_eq!(planes_for_display(&design, &solved, limit), expected);
    let limited = display_geometry(&design, &solved, limit);
    assert_eq!(limited.planes, expected);
}

/// On a library design: "CrackOtto-Step" (103 tiers, `pleochroma_vault::test_designs`)
/// cut half way through its preview steps has hidden tiers, and the planes the planner
/// draws for it are the ones cut-core builds for exactly the shown tiers. Skips, and says
/// so, when the design library is missing.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_library_design_with_hidden_tiers_draws_cut_cores_planes() {
    let Some(design) = crackotto_step_design() else {
        return;
    };
    let solved = design.solve().expect("the CrackOtto-Step design solves");
    let steps = design.preview_steps().len() / 2;
    let limit = CutLimit::Steps(steps);
    let visible = limit_visible_tiers(&design, limit).expect("a partial cut has a tier mask");
    assert!(
        visible.iter().any(|&shown| !shown) && visible.iter().any(|&shown| shown),
        "the premise: some tiers are hidden and some shown"
    );
    let expected = design
        .try_planes_for_visible_tiers(&solved, &visible)
        .expect("the masts line up");
    assert_eq!(planes_for_display(&design, &solved, limit), expected);
    assert_eq!(display_geometry(&design, &solved, limit).planes, expected);
}

/// The finished stone's planes and tools come from one arrangement, equal to the
/// two calls it replaces.
#[test]
fn the_finished_geometry_equals_the_planes_and_the_tools_asked_separately() {
    for design in [Design::concave_fixture(), free_design()] {
        let solved = design.solve().expect("the fixture solves");
        let geometry = display_geometry(&design, &solved, CutLimit::Finished);
        assert_eq!(geometry.planes, design.planes_from_solved(&solved));
        let (tools, placements) = display_tools(&design, &solved, CutLimit::Finished);
        assert_eq!(geometry.tools, tools);
        assert_eq!(geometry.placements, placements);
    }
}
