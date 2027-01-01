//! What [`build_planned_frame`] makes of a job: the masts, the plane arrangement, the facet
//! style and the Cut slider's truncation.
//!
//! These are the planner tests of the frame; the desktop's worker, gate and controller have
//! their own.

use super::*;
use glam::Vec3;
use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
use pleochroma_cut_core::AlignedMasts;
use std::collections::BTreeSet;

/// A design of only pinned tiers plans with no solver call and keeps one mast per tier.
///
/// Fails when the planner drops the masts of a pinned design, draws a held-over stone for a
/// plan that finished, or builds no planes.
#[test]
fn build_planned_frame_returns_the_solved_masts_for_a_pinned_design() {
    let frame = build_planned_frame(quick_job(pinned_design()));
    assert_ne!(frame.planes, Vec::<(Vec3, f32)>::new());
    assert_eq!(frame.solved.map(|s| s.len()), Some(2));
    assert!(!frame.held_over, "a plan always draws the finished solve");
}

/// `PlanJob` and `PlannedFrame` carry `Arc<Design>` end to end, reusing one allocation
/// instead of cloning it.
///
/// Fails when the planner deep-copies the design (`Arc::ptr_eq` turns false).
#[test]
fn build_planned_frame_carries_the_same_design_allocation_through_to_planned_frame() {
    let design = Arc::new(pin_design());
    let job = PlanJob {
        design: Arc::clone(&design),
        ..quick_job(pin_design())
    };
    let frame = build_planned_frame(job);
    assert!(
        Arc::ptr_eq(&design, &frame.design),
        "build_planned_frame must not clone the design -- PlannedFrame::design \
         should be the exact same Arc allocation the job was handed"
    );
}

/// The round-brilliant fixture plans to a real closed solid: all 8 tiers solved, never
/// held over, no unsolvable status.
///
/// Fails when a tier of the fixture stops solving, or the plan marks itself stale.
#[test]
fn build_planned_frame_output_for_the_round_brilliant_fixture_is_unchanged() {
    let frame = build_planned_frame(quick_job(pin_design()));
    assert!(
        !frame.held_over,
        "a plan always draws the finished solve, never a held-over one"
    );
    assert!(frame.unsolvable_status.is_none());
    assert_eq!(
        frame.solved.map(|s| s.len()),
        Some(8),
        "every one of the fixture's 8 tiers must solve"
    );
    assert_ne!(
        frame.planes,
        Vec::<(Vec3, f32)>::new(),
        "a closed round-brilliant design must produce a real plane arrangement"
    );
}

/// A replan with a dirty tier draws the finished solve at once: never `held_over`, the fresh
/// masts chained forward.
///
/// Fails when a dirty-tier plan is held over or drops the chained masts.
#[test]
fn a_dirty_tier_replan_draws_the_fresh_solve() {
    let design = free_design();
    let previous = design.solve().expect("fixture must solve");
    let frame = build_planned_frame(PlanJob {
        basis: ReplanBasis::Chain {
            last_solved: previous,
            dirty: BTreeSet::from([1]),
        },
        ..quick_job(design)
    });
    assert!(!frame.held_over, "the planner has no budget to overrun");
    assert!(
        frame.solved.is_some(),
        "the fresh result must be chained forward"
    );
}

/// An unsolvable plan carries no masts. Carrying the previous list forward would file old
/// masts under the plan's new generation, so a lookup of that generation would get the wrong
/// masts.
///
/// Fails when an unsolvable plan keeps the previous masts, loses its generation, or has no
/// status naming why it did not solve.
#[test]
fn an_unsolvable_plan_carries_no_masts_not_the_previous_ones() {
    let previous = vec![SolvedTier {
        mast: 0.5,
        strategy: SolveStrategy::ScaleReference,
        detail: "the design before the edit".to_string(),
    }];
    let frame = build_planned_frame(PlanJob {
        basis: ReplanBasis::Chain {
            last_solved: previous,
            dirty: BTreeSet::new(),
        },
        generation: 9,
        ..quick_job(unsolvable_design())
    });
    assert!(
        frame.unsolvable_status.is_some(),
        "the premise: the design does not solve"
    );
    assert!(
        frame.solved.is_none(),
        "the previous masts do not describe this design, whatever its generation"
    );
    assert_eq!(frame.generation, 9);
}

/// The selected tier's facets, and only they, are marked selected in the style.
///
/// Fails when the selection reaches another tier's facets or misses its own.
#[test]
fn selected_tier_flags_reach_solid_style_selected() {
    let design = pinned_design();
    let frame = build_planned_frame(PlanJob {
        selected_tier: Some(0),
        ..quick_job(design.clone())
    });
    let style = frame.style;
    // The masts `build_planned_frame` solved internally: an all-pinned design's
    // `Design::solve()` reads each tier's own `ScaleReference` value.
    let solved = design.solve().expect("every tier is pinned");
    let masts = AlignedMasts::new(&design, &solved).expect("one mast per tier");
    let facet_map = FacetMap::from_design(&design, &masts);
    assert!(
        facet_map
            .facets_of_tier(0)
            .iter()
            .all(|&id| style.selected[id as usize]),
        "tier 0's own facets must be marked selected"
    );
    assert!(
        facet_map
            .facets_of_tier(1)
            .iter()
            .all(|&id| !style.selected[id as usize]),
        "tier 1 was never selected"
    );
}

/// Selecting a concave row (table position `tiers.len() + concave index`) tints exactly that
/// tier's tool facets in the solid style, and a flat selection tints none of them.
///
/// Fails when a concave row selects other facets, or a flat selection reaches tool facets.
#[test]
fn a_selected_concave_row_tints_its_tool_facets_in_the_solid_style() {
    let design = Design::concave_fixture();
    let flat_count = design.tiers.len();
    let concave_row = |selected_tier: Option<usize>| {
        let frame = build_planned_frame(PlanJob {
            selected_tier,
            ..quick_job(design.clone())
        });
        let solved = design.solve().expect("the fixture solves");
        let masts = AlignedMasts::new(&design, &solved).expect("aligned");
        let map = FacetMap::from_design_cut(&design, &masts, &frame.placements, None);
        (frame.style.selected, map)
    };
    let (selected, map) = concave_row(Some(flat_count));
    let first_tool_facets: Vec<usize> = (0..map.facet_count())
        .filter(|&id| matches!(map.kind_of(id), FacetKind::Concave { tier: 0, .. }))
        .collect();
    assert!(!first_tool_facets.is_empty(), "the fixture has tool facets");
    for id in 0..map.facet_count() {
        assert_eq!(
            selected.get(id).copied().unwrap_or(false),
            first_tool_facets.contains(&id),
            "facet {id}"
        );
    }
    let (flat_selected, _) = concave_row(Some(0));
    assert!(
        first_tool_facets
            .iter()
            .all(|&id| !flat_selected.get(id).copied().unwrap_or(false)),
        "a flat selection leaves the tool facets alone"
    );
}

/// The Cut slider's `cut_steps` through the planner: `k` steps draw the preform plus the
/// planes of the first `k` tiers of the cutting order, `0` is the preform alone, and the last
/// step is the finished stone.
///
/// Fails when a step count draws another set of planes than the first `k` of the cutting
/// order, or the last step differs from the finished stone.
#[test]
fn cut_steps_truncate_the_planned_frame_and_zero_is_the_preform_alone() {
    let design = pin_design();
    let preform = design.preform.planes().len();
    let plan = |cut_steps: Option<usize>| {
        build_planned_frame(PlanJob {
            cut_steps,
            ..quick_job(design.clone())
        })
    };
    let finished = plan(None);
    assert_eq!(plan(Some(0)).planes.len(), preform, "the rough");
    // The steps follow the cutting order (pavilion section first), so the first step of this
    // top-down fixture is the girdle tier: sixteen planes, not the table's one.
    assert_eq!(
        plan(Some(1)).planes.len(),
        preform + 16,
        "step one is the girdle, sixteen planes"
    );
    let mut previous = preform;
    for steps in 1..=design.tiers.len() {
        let now = plan(Some(steps)).planes.len();
        assert!(now >= previous, "step {steps} must not remove planes");
        previous = now;
    }
    assert_eq!(plan(Some(design.tiers.len())).planes, finished.planes);
}
