//! Tests for the keep-look gates and the look report ([`crate::optimize::look`]), and for a
//! run that keeps the look ([`crate::optimize::OptimizeOptions::with_look_mode`]).
//!
//! The runs score yield only (all three optical weights zero), like `search_results`: yield is
//! pure geometry, so a run is certain to want to drift, which is what the gates hold back.

use super::{
    anchored::anchored_options,
    fixtures::{brilliant, imported_rbc, yield_only_weights},
    stand_ins::{imported, on_each},
};
use crate::{
    design::Design,
    edit::History,
    meet_preservation::ShapeMeasures,
    native::design_from_str,
    optimize::{
        LookBaseline, LookGuard, OptimizeCandidate, OptimizeConfig, OptimizeOptions,
        OptimizeResult, RowSearch, SearchHooks, ShapeLimitKind, ShareView, Zone,
        apply_optimize_candidate,
        look::{
            LookReport, OrderSwap, ShapeLimitHit, ShareChange, order_swaps, shape_limit_between,
            share_ratio,
        },
        optimize_design_with,
        provenance::scoring_identity,
    },
};
use pleochroma::optics::materials::GemMaterial;
use std::sync::Arc;

/// The Portuguese cut of the `designs` folder (`pc01028c.psdd`), with the cylinder rough the
/// file carries.
fn portuguese() -> Design {
    let text = include_str!("../../../../../designs/pc01028c.psdd");
    design_from_str(text)
        .expect("the Portuguese design opens")
        .design
}

fn yield_only_config(max_evaluations: usize) -> OptimizeConfig {
    OptimizeConfig {
        weights: yield_only_weights(),
        seed: 7,
        starts: 1,
        max_evaluations,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    }
}

fn run(design: &Design, options: &OptimizeOptions, budget: usize) -> OptimizeResult {
    optimize_design_with(
        design,
        &GemMaterial::diamond(),
        &yield_only_config(budget),
        options,
        &SearchHooks::default(),
    )
    .expect("the design must solve")
}

// --- G2: the shares ---

#[test]
fn a_share_may_move_by_a_fifth_of_itself() {
    let guard = LookGuard::DEFAULT;
    assert!(share_ratio(0.10, 0.119, &guard) <= 1.0, "+19 % passes");
    assert!(share_ratio(0.10, 0.121, &guard) > 1.0, "+21 % fails");
    assert!(share_ratio(0.10, 0.081, &guard) <= 1.0, "-19 % passes");
    assert!(share_ratio(0.10, 0.079, &guard) > 1.0, "-21 % fails");
}

#[test]
fn a_very_small_share_may_move_by_the_floor() {
    let guard = LookGuard::DEFAULT;
    // 0.001 to 0.0025 is +150 % of itself but only 0.0015 of the zone, under the 0.002 floor.
    assert!(share_ratio(0.001, 0.0025, &guard) <= 1.0);
    assert!(share_ratio(0.001, 0.0035, &guard) > 1.0);
}

#[test]
fn the_shares_of_each_zone_add_up_to_one_in_both_views() {
    let baseline = LookBaseline::measure_design(&brilliant()).expect("the brilliant closes");
    for view in [ShareView::TopView, ShareView::TrueArea] {
        for zone in [Zone::Crown, Zone::Pavilion, Zone::Girdle] {
            let shares: Vec<f64> = baseline
                .zones()
                .iter()
                .zip(baseline.shares_in(view))
                .filter(|(tier_zone, _)| **tier_zone == zone)
                .filter_map(|(_, share)| *share)
                .collect();
            if shares.is_empty() {
                assert_ne!(zone, Zone::Crown, "the crown has facets");
                assert_ne!(zone, Zone::Pavilion, "the pavilion has facets");
                continue;
            }
            let sum: f64 = shares.iter().sum();
            assert!(
                (sum - 1.0).abs() < 1e-9,
                "{zone:?} shares in {view:?} add up to {sum}"
            );
        }
    }
}

// --- G3: the order of the rows ---

const ZONES: [Zone; 4] = [Zone::Crown, Zone::Crown, Zone::Pavilion, Zone::Pavilion];

#[test]
fn a_strict_pair_that_swaps_fails_and_names_both_tiers() {
    let swaps = order_swaps(&ZONES, &[50.0, 40.0, 42.0, 41.0], &[40.0, 50.0, 42.0, 41.0]);
    assert_eq!(swaps.len(), 1);
    assert_eq!((swaps[0].steeper, swaps[0].shallower), (0, 1));
    assert!((swaps[0].inversion_deg - 10.0).abs() < 1e-12);
    // Touching is not keeping the order either.
    let touching = order_swaps(&ZONES, &[50.0, 40.0, 42.0, 41.0], &[45.0, 45.0, 42.0, 41.0]);
    assert_eq!(touching.len(), 1);
}

#[test]
fn a_strict_pair_that_keeps_its_order_passes() {
    let swaps = order_swaps(&ZONES, &[50.0, 40.0, 42.0, 41.0], &[49.0, 41.0, 42.5, 40.0]);
    assert!(swaps.is_empty(), "no pair is inverted");
}

#[test]
fn an_equal_pair_may_separate_in_its_own_order() {
    // Tier 1 is the steeper of the two by 0.02 degrees: it stays steeper by 0.3.
    let swaps = order_swaps(
        &ZONES,
        &[40.0, 40.02, 42.0, 41.0],
        &[40.0, 40.3, 42.0, 41.0],
    );
    assert!(
        swaps.is_empty(),
        "the equal pair separates in its own order"
    );
}

#[test]
fn an_equal_pair_may_cross_by_less_than_the_equal_angle_only() {
    let before = [40.0, 40.02, 42.0, 41.0];
    let crossed_by_006 = order_swaps(&ZONES, &before, &[40.06, 40.0, 42.0, 41.0]);
    assert_eq!(crossed_by_006.len(), 1);
    assert_eq!(
        (crossed_by_006[0].steeper, crossed_by_006[0].shallower),
        (1, 0)
    );
    let crossed_by_004 = order_swaps(&ZONES, &before, &[40.04, 40.0, 42.0, 41.0]);
    assert!(
        crossed_by_004.is_empty(),
        "a crossing under the equal angle is no swap"
    );
}

#[test]
fn an_exact_tie_counts_the_lower_index_as_the_steeper() {
    let tied = [40.0, 40.0, 42.0, 41.0];
    assert!(
        order_swaps(&ZONES, &tied, &tied).is_empty(),
        "an unchanged tie is no swap"
    );
    let crossed = order_swaps(&ZONES, &tied, &[40.0, 40.1, 42.0, 41.0]);
    assert_eq!(crossed.len(), 1);
    assert_eq!((crossed[0].steeper, crossed[0].shallower), (0, 1));
}

#[test]
fn the_girdle_and_other_zones_are_never_ordered() {
    let zones = [Zone::Girdle, Zone::Girdle, Zone::Crown, Zone::Pavilion];
    let swaps = order_swaps(&zones, &[89.0, 90.0, 30.0, 40.0], &[90.0, 89.0, 50.0, 20.0]);
    assert!(swaps.is_empty(), "no zone here is ordered");
}

// --- G1: the proportions ---

fn measures(table: f64, crown: f64) -> ShapeMeasures {
    ShapeMeasures {
        aspect: 1.0,
        table_percent: Some(table),
        crown: Some(crown),
        pavilion: Some(0.43),
        girdle: Some(0.02),
    }
}

#[test]
fn the_report_names_the_proportion_that_is_furthest_past_its_bound() {
    let before = measures(55.0, 0.16);
    let hit = shape_limit_between(&before, &measures(64.0, 0.18), None)
        .expect("a table 9 points wider is past the bound");
    assert_eq!(hit.kind, ShapeLimitKind::Table);
    assert!((hit.change - 9.0).abs() < 1e-9);
    assert!((hit.limit - 5.0).abs() < 1e-12);
}

#[test]
fn proportions_inside_their_bounds_report_nothing() {
    let before = measures(55.0, 0.16);
    assert!(shape_limit_between(&before, &measures(57.0, 0.18), Some(0.01)).is_none());
}

#[test]
fn a_meet_that_moved_far_enough_outranks_a_wider_table() {
    let before = measures(55.0, 0.16);
    let hit = shape_limit_between(&before, &measures(64.0, 0.16), Some(0.2))
        .expect("both a table and the meets are past their bounds");
    assert_eq!(hit.kind, ShapeLimitKind::MeetMovement);
}

#[test]
fn shares_and_order_are_read_apart_from_the_proportions() {
    let report = |ratio: f64, swaps: usize, deeper: bool| LookReport {
        kept: false,
        largest_share_change: Some(ShareChange {
            tier: 0,
            before: 0.2,
            after: 0.25,
            ratio,
        }),
        order_swaps: vec![
            OrderSwap {
                steeper: 0,
                shallower: 1,
                inversion_deg: 0.5,
            };
            swaps
        ],
        shape_limit: deeper.then_some(ShapeLimitHit {
            kind: ShapeLimitKind::Pavilion,
            change: 0.09,
            limit: 0.05,
        }),
    };
    assert!(
        report(1.0, 0, true).shares_and_order_kept(),
        "a deeper pavilion alone leaves the shares and the order as they are"
    );
    assert!(!report(1.01, 0, false).shares_and_order_kept());
    assert!(!report(0.5, 1, false).shares_and_order_kept());
    let nothing_measured = LookReport {
        kept: true,
        largest_share_change: None,
        order_swaps: Vec::new(),
        shape_limit: None,
    };
    assert!(nothing_measured.shares_and_order_kept());
}

// --- a run ---

/// Runs `start` in keep-look mode, with `row_search` when one is given, and checks what the
/// mode promises: the run says so, no candidate carries a badge, and every candidate applied
/// keeps the starting look.
fn assert_run_keeps_look(start: &Design, budget: usize, row_search: Option<RowSearch>) {
    let options = OptimizeOptions {
        keep_candidates: 3,
        row_search,
        ..anchored_options(start).with_look_mode(true)
    };
    let result = run(start, &options, budget);
    assert!(result.keep_look, "the run searched under a look guard");
    assert!(result.outcome.evaluations > 0, "the run searched");
    assert!(
        !result.candidates.is_empty(),
        "the run finds a design that keeps the look"
    );
    let baseline = LookBaseline::measure_design(start).expect("the start closes");
    for candidate in &result.candidates {
        assert!(
            candidate.look.is_none(),
            "a keep-look run carries no badges"
        );
        let mut applied = start.clone();
        let mut history = History::new();
        apply_optimize_candidate(&mut history, &mut applied, candidate)
            .expect("a certified candidate applies");
        let report = baseline
            .report_for(&LookGuard::DEFAULT, &applied)
            .expect("the applied candidate closes");
        assert!(report.kept, "a candidate broke the look: {report:?}");
    }
}

#[test]
fn a_keep_look_run_keeps_the_look_of_every_candidate() {
    on_each(imported(), imported_rbc(), |design| {
        assert_run_keeps_look(design, 60, None);
    });
}

#[test]
fn a_keep_look_run_with_the_row_search_keeps_the_look_of_every_candidate() {
    // 15 % of 100 evaluations is a budget the row stage runs on (`tests::rows`).
    on_each(imported(), imported_rbc(), |design| {
        assert_run_keeps_look(design, 100, Some(RowSearch::DEFAULT));
    });
}

#[test]
fn keep_look_mode_sets_the_guard_and_leaves_the_row_search_to_the_caller() {
    let kept = OptimizeOptions::default().with_look_mode(true);
    assert_eq!(kept.look_guard, Some(LookGuard::DEFAULT));
    assert_eq!(kept.row_search, None, "the row search is asked for");
    assert!(!kept.look_badges);

    let asked = OptimizeOptions {
        row_search: Some(RowSearch::DEFAULT),
        ..OptimizeOptions::default()
    }
    .with_look_mode(true);
    assert_eq!(asked.row_search, Some(RowSearch::DEFAULT));

    let free = asked.with_look_mode(false);
    assert_eq!(free.look_guard, None);
    assert_eq!(free.row_search, None, "no row search without a look guard");
    assert!(free.look_badges);
}

#[test]
fn the_portuguese_design_keeps_its_look() {
    let design = portuguese();
    assert!(
        LookBaseline::measure_design(&design).is_some(),
        "the Portuguese design closes into a measurable solid"
    );
    assert_run_keeps_look(&design, 60, None);
}

/// Asserts that two candidates stand for the same numbers, leaving out the provenance (which
/// carries run timings) and the look.
fn assert_same_numbers(a: &OptimizeCandidate, b: &OptimizeCandidate) {
    assert_eq!(a.changes, b.changes);
    assert_eq!(a.mast_changes, b.mast_changes);
    assert_eq!(a.after, b.after);
    assert_eq!(a.score.to_bits(), b.score.to_bits());
    assert_eq!(a.yield_loss_pct.to_bits(), b.yield_loss_pct.to_bits());
    assert_eq!(a.tone, b.tone);
}

#[test]
fn a_free_run_is_the_same_with_look_badges_on() {
    on_each(imported(), imported_rbc(), check_badges);
}

fn check_badges(design: &Design) {
    let free = anchored_options(design);
    let plain = run(design, &free, 60);
    let badged = run(design, &free.with_look_mode(false), 60);
    assert!(plain.outcome.evaluations > 0, "the run searched");

    assert!(!plain.keep_look && !badged.keep_look);
    assert_eq!(plain.outcome.changes, badged.outcome.changes);
    assert_eq!(plain.outcome.evaluations, badged.outcome.evaluations);
    assert_eq!(
        plain.outcome.after_score.to_bits(),
        badged.outcome.after_score.to_bits()
    );
    assert_eq!(plain.mast_changes, badged.mast_changes);
    assert_eq!(plain.candidates.len(), badged.candidates.len());
    assert!(
        !badged.candidates.is_empty(),
        "the run finds a better design"
    );
    for (a, b) in plain.candidates.iter().zip(&badged.candidates) {
        assert_same_numbers(a, b);
        assert!(a.look.is_none(), "a plain free run measures no badge");
        assert!(
            b.look.is_some(),
            "a badged free run measures one per candidate"
        );
    }
}

#[test]
fn only_a_look_guard_changes_the_scoring_identity() {
    on_each(imported(), imported_rbc(), check_identity);
}

fn check_identity(design: &Design) {
    let free = anchored_options(design);
    let material = GemMaterial::diamond();
    let config = yield_only_config(20);
    let identity = |options: &OptimizeOptions| scoring_identity(&material, &config, options);

    let plain = identity(&free);
    assert_eq!(
        plain,
        identity(&free.clone().with_look_mode(false)),
        "badges are not part of the identity"
    );
    let kept = identity(&free.clone().with_look_mode(true));
    assert_ne!(plain, kept);
    assert!(kept.contains("|look:") && kept.contains("|rows:None"));
    assert!(!plain.contains("|look:"));
    let with_rows = identity(&OptimizeOptions {
        row_search: Some(RowSearch::DEFAULT),
        ..free.with_look_mode(true)
    });
    assert_ne!(
        kept, with_rows,
        "the row search is part of a keep-look run's identity"
    );
}
// --- a look the request brings ---

#[test]
fn a_solved_design_measures_the_look_its_design_does() {
    on_each(imported(), imported_rbc(), check_solved_look);
}

/// The brilliant without its culet: a stone of another number of tiers than the designs
/// under test.
fn brilliant_without_culet() -> Design {
    let mut design = brilliant();
    design.tiers.truncate(7);
    design
}

fn check_solved_look(design: &Design) {
    let solved = design.solve().expect("the design solves");
    let look = LookBaseline::measure_design(design).expect("the design closes");
    assert_eq!(look.tier_count(), design.tiers.len());
    assert_eq!(
        LookBaseline::measure_solved(design, &solved).as_ref(),
        Some(&look)
    );
    let report = look
        .report_for_solved(&LookGuard::DEFAULT, design, &solved)
        .expect("the design closes");
    assert!(report.shares_and_order_kept(), "{report:?}");
    assert_eq!(Some(report), look.report_for(&LookGuard::DEFAULT, design));
    // Masts that are not this design's measure nothing.
    assert_eq!(LookBaseline::measure_solved(design, &solved[1..]), None);
    assert_eq!(
        look.report_for_solved(&LookGuard::DEFAULT, design, &solved[1..]),
        None
    );
    // Neither does a design of another number of tiers.
    let other = brilliant_without_culet();
    let other_solved = other.solve().expect("the brilliant solves");
    assert_ne!(other.tiers.len(), design.tiers.len());
    assert_eq!(
        look.report_for_solved(&LookGuard::DEFAULT, &other, &other_solved),
        None
    );
}

/// The options of a run from `start` that holds its results to `look`.
fn held_to(start: &Design, look: &LookBaseline) -> OptimizeOptions {
    OptimizeOptions {
        keep_candidates: 3,
        look_guard: Some(LookGuard::DEFAULT),
        look_baseline: Some(Arc::new(look.clone())),
        ..anchored_options(start)
    }
}

#[test]
fn a_run_holds_its_results_to_the_look_it_is_given() {
    on_each(imported(), imported_rbc(), check_held_to_a_given_look);
}

fn check_held_to_a_given_look(start: &Design) {
    // A stone a free run drifted to stands for the design a Retarget started from: its look is
    // not the look of the stone this run starts at.
    let drifted = {
        let free = run(start, &anchored_options(start), 60);
        let candidate = free
            .candidates
            .first()
            .expect("the free run finds a better design");
        let mut design = start.clone();
        apply_optimize_candidate(&mut History::new(), &mut design, candidate)
            .expect("a certified candidate applies");
        design
    };
    let look = LookBaseline::measure_design(&drifted).expect("the drifted stone closes");
    let result = run(start, &held_to(start, &look), 60);
    assert!(result.keep_look, "the run searched under a look guard");
    assert!(result.outcome.evaluations > 0, "the run searched");
    for candidate in &result.candidates {
        let mut applied = start.clone();
        apply_optimize_candidate(&mut History::new(), &mut applied, candidate)
            .expect("a certified candidate applies");
        let report = look
            .report_for(&LookGuard::DEFAULT, &applied)
            .expect("the applied candidate closes");
        assert!(
            report.shares_and_order_kept(),
            "a candidate left the look the run was held to: {report:?}"
        );
    }
}

#[test]
fn a_given_look_of_another_number_of_tiers_is_not_used() {
    on_each(imported(), imported_rbc(), check_foreign_look);
}

fn check_foreign_look(start: &Design) {
    // Seven tiers, against the stand-in's eight and the library design's twelve.
    let foreign =
        LookBaseline::measure_design(&brilliant_without_culet()).expect("the stone closes");
    assert_ne!(foreign.tier_count(), start.tiers.len());
    let own = OptimizeOptions {
        look_baseline: None,
        ..held_to(start, &foreign)
    };
    let plain = run(start, &own, 60);
    let handed = run(start, &held_to(start, &foreign), 60);
    assert!(plain.outcome.evaluations > 0, "the run searched");
    assert_eq!(plain.outcome.evaluations, handed.outcome.evaluations);
    assert_eq!(plain.candidates.len(), handed.candidates.len());
    for (a, b) in plain.candidates.iter().zip(&handed.candidates) {
        assert_same_numbers(a, b);
    }
}

#[test]
fn a_given_look_is_part_of_the_identity_of_a_run_that_is_held_to_it() {
    on_each(imported(), imported_rbc(), check_look_identity);
}

fn check_look_identity(design: &Design) {
    let material = GemMaterial::diamond();
    let config = yield_only_config(20);
    let identity = |options: &OptimizeOptions| scoring_identity(&material, &config, options);
    let look = LookBaseline::measure_design(design).expect("the design closes");

    let given = held_to(design, &look);
    let own = OptimizeOptions {
        look_baseline: None,
        ..given.clone()
    };
    assert_ne!(identity(&own), identity(&given));
    assert!(identity(&given).contains("|lookbase:"));
    // Without a guard nothing is held to the look, so it is no part of the identity.
    let free = anchored_options(design);
    let free_given = OptimizeOptions {
        look_baseline: Some(Arc::new(look)),
        ..free.clone()
    };
    assert_eq!(identity(&free), identity(&free_given));
}
