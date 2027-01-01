//! Acceptance-gate tests for [`super::super::optimize_design`] itself, and for
//! [`super::super::apply_optimize_outcome`] turning an [`super::super::OptimizeOutcome`] into
//! real, undoable `History` edits.

use super::{
    super::{
        AngleChange, OptimizeConfig, SearchHooks, SearchStage, apply_optimize_outcome,
        free_tier_indices, optimize_design, search,
    },
    fixtures::{imported_rbc, rbc_445, uncertified_outcome},
    stand_ins::{imported, meet_derived, on_each},
};
use crate::{
    design::Design,
    edit::{Edit, History},
    optimize::objective::full_sweep_runs,
};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};

/// The index of the last tier whose angle differs from that of tier `index`.
fn last_tier_of_another_angle(design: &Design, index: usize) -> usize {
    let angle = design.tiers[index].angle_deg.to_bits();
    (0..design.tiers.len())
        .rev()
        .find(|&other| design.tiers[other].angle_deg.to_bits() != angle)
        .expect("the design has tiers of two angles")
}

// --- optimize_design: acceptance-gate-shaped tests ---

/// A freshly-imported design (every tier `ScaleReference`) has nothing free to
/// move -- `optimize_design` must report that honestly (zero evaluations, unchanged
/// score) rather than erroring or silently pretending to have searched.
#[test]
fn optimize_design_on_a_freshly_imported_design_spends_no_evaluations() {
    on_each(imported(), imported_rbc(), check_nothing_free);
}

fn check_nothing_free(design: &Design) {
    let material = GemMaterial::diamond();
    let outcome = optimize_design(
        design,
        &material,
        &OptimizeConfig::default(),
        &SearchHooks::default(),
    )
    .expect("a freshly imported, fully-anchored design must solve");
    assert_eq!(outcome.evaluations, 0);
    assert_eq!(outcome.changes.len(), 0);
    assert_eq!(outcome.before, outcome.after);
}

/// `baseline_report`'s [`SearchStage::BaselineFull`]
/// report must fire even when there turns out to be nothing free to search over --
/// otherwise a caller's progress ticker would show nothing at all for the one
/// [`ObjectiveFidelity::Full`] scoring this path still performs. No
/// [`SearchStage::FinalFull`] report follows, since the "nothing free" path never
/// reaches `build_result`.
#[test]
fn optimize_design_reports_baseline_full_even_with_nothing_free_to_search() {
    on_each(imported(), imported_rbc(), check_baseline_report);
}

fn check_baseline_report(design: &Design) {
    let material = GemMaterial::diamond();
    let reports = std::cell::RefCell::new(Vec::new());
    let on_progress = |evaluations: usize, stage: SearchStage| {
        reports.borrow_mut().push((evaluations, stage));
    };
    let hooks = SearchHooks {
        cancel: None,
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let outcome = optimize_design(design, &material, &OptimizeConfig::default(), &hooks)
        .expect("a freshly imported, fully-anchored design must solve");
    assert_eq!(outcome.evaluations, 0);
    assert_eq!(*reports.borrow(), vec![(0, SearchStage::BaselineFull)]);
}

/// `SearchStage::BaselineFull` is reported before the baseline's `Full`
/// scoring, not after it. At the report no `Full` sweep has run on this thread yet; the one
/// sweep follows it. A timer started at the report therefore includes the scoring.
#[test]
fn baseline_full_is_reported_before_the_baseline_scoring_runs() {
    on_each(imported(), imported_rbc(), check_report_order);
}

fn check_report_order(design: &Design) {
    let start = full_sweep_runs::count();
    let sweeps_at_report = std::cell::RefCell::new(Vec::new());
    let on_progress = |_: usize, stage: SearchStage| {
        if stage == SearchStage::BaselineFull {
            sweeps_at_report
                .borrow_mut()
                .push(full_sweep_runs::count() - start);
        }
    };
    let hooks = SearchHooks {
        cancel: None,
        on_progress: Some(&on_progress),
        on_start: None,
    };
    optimize_design(
        design,
        &GemMaterial::diamond(),
        &OptimizeConfig::default(),
        &hooks,
    )
    .expect("a freshly imported, fully-anchored design must solve");
    assert_eq!(
        *sweeps_at_report.borrow(),
        vec![0],
        "BaselineFull is reported once, before any Full sweep"
    );
    assert_eq!(
        full_sweep_runs::count() - start,
        1,
        "the baseline's one Full sweep follows the report"
    );
}

/// A run that tries nothing ends on the start itself, which is never a candidate: its one
/// `Full` sweep is the baseline's, and nothing is scored at the end. The run has free tiers
/// (RBC-445 is meet-derived), so this is the whole search path with a budget of zero.
#[test]
fn a_run_that_tries_nothing_pays_for_one_full_sweep_and_scores_no_end_point() {
    on_each(meet_derived(), rbc_445(), check_zero_budget);
}

fn check_zero_budget(design: &Design) {
    assert!(
        !free_tier_indices(design).is_empty(),
        "the run must take the search path, not the nothing-free shortcut"
    );
    let config = OptimizeConfig {
        max_evaluations: 0,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };
    let final_reports = std::cell::Cell::new(0_usize);
    let on_progress = |_: usize, stage: SearchStage| {
        if stage == SearchStage::FinalFull {
            final_reports.set(final_reports.get() + 1);
        }
    };
    let hooks = SearchHooks {
        cancel: None,
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let sweeps = full_sweep_runs::count();
    let outcome = optimize_design(design, &GemMaterial::diamond(), &config, &hooks)
        .expect("the design must solve");
    assert_eq!(
        full_sweep_runs::count() - sweeps,
        1,
        "the baseline's sweep alone: an unchanged end point is not scored again"
    );
    assert_eq!(final_reports.get(), 0, "no end point was scored");
    assert_eq!(outcome.evaluations, 0);
    assert!(outcome.changes.is_empty(), "nothing changed");
}

/// The core acceptance gate: starting from a deliberately PERTURBED (seeded, so
/// deterministic) copy of a real meet-derived design, the optimizer must not make
/// the objective worse, must stay within a small evaluation budget, must never
/// touch a pinned (`ScaleReference`) tier's angle, and must leave the design closed.
///
/// `#[ignore]`d: each call pays two [`ObjectiveFidelity::Full`] scorings (raytraced sweeps)
/// plus up to `max_evaluations` [`Design::solve`] calls, too slow for the default debug test
/// run. Run with `cargo test -p pleochroma-cut-core --release -- --ignored --nocapture
/// optimize_design_never_worsens_the_score_and_never_touches_a_pinned_tier`.
#[test]
#[ignore = "real-fixture timing cost, see doc comment -- run with --release --ignored"]
fn optimize_design_never_worsens_the_score_and_never_touches_a_pinned_tier() {
    on_each(meet_derived(), rbc_445(), check_never_worse);
}

fn check_never_worse(start_design: &Design) {
    let mut design = start_design.clone();
    let free = free_tier_indices(&design);
    // Deliberately perturb every free tier by a seeded pseudo-random amount, within
    // a range small enough to stay on the same side of zero for every free tier of the
    // fixtures (all of which start well clear of 0 degrees) -- see
    // `candidate_angle_is_safe`.
    let mut state = 777u64;
    for &i in &free {
        let r = (search::splitmix64_next(&mut state) % 1000) as f64 / 1000.0; // [0, 1)
        design.tiers[i].angle_deg = (r - 0.5).mul_add(6.0, design.tiers[i].angle_deg); // +/- 3 degrees
    }
    let pinned: Vec<(usize, f64)> = design
        .tiers
        .iter()
        .enumerate()
        .filter(|(_, t)| matches!(t.constraint, MeetConstraint::ScaleReference(_)))
        .map(|(i, t)| (i, t.angle_deg))
        .collect();

    let material = GemMaterial::diamond();
    let config = OptimizeConfig {
        seed: 42,
        max_evaluations: 120,
        ..OptimizeConfig::default()
    };
    let outcome = optimize_design(&design, &material, &config, &SearchHooks::default())
        .expect("perturbed design must still solve");

    // Acceptance-gate reporting (before/after per component, never just a blended
    // score) -- run with --nocapture to see it.
    println!(
        "perturbed (seed 777): {} evaluations, {} tier(s) changed\n  \
         before: windowing={:.2}% extinction={:.2}% tilt_brilliance={:.2}% | score={:.3}\n  \
         after:  windowing={:.2}% extinction={:.2}% tilt_brilliance={:.2}% | score={:.3}",
        outcome.evaluations,
        outcome.changes.len(),
        outcome.before.windowing_pct,
        outcome.before.extinction_pct,
        outcome.before.tilt_brilliance_pct,
        outcome.before_score,
        outcome.after.windowing_pct,
        outcome.after.extinction_pct,
        outcome.after.tilt_brilliance_pct,
        outcome.after_score,
    );

    assert!(outcome.evaluations > 0, "the run searched");
    assert!(
        outcome.after_score <= outcome.before_score + 1e-4,
        "optimizer must not worsen the score: before={} after={}",
        outcome.before_score,
        outcome.after_score
    );
    // A soft cap, not a hard one: each tier decision evaluates its `+step`/`-step`
    // pair together (see `evaluate_candidate_pair`), so the loop's own
    // `evaluations >= max_evaluations` guard (checked once BEFORE a pair starts,
    // never mid-pair) can let the true count exceed `max_evaluations` by at most
    // one full pair (2) -- see `OptimizeConfig::max_evaluations`'s own doc comment.
    // `outcome.evaluations` also includes the polish stage's own, separately
    // budgeted evaluations (`config.polish_max_evaluations`, defaulting to `3 *
    // free.len() + 20` -- see `OptimizeConfig::polish_max_evaluations`'s own doc
    // comment), which this bound must account for on top of the coordinate stage's.
    let polish_cap = config
        .polish_start_step_deg
        .filter(|&step| step > 0.0)
        .map_or(0, |_| {
            config.polish_max_evaluations.unwrap_or(3 * free.len() + 20)
        });
    assert!(
        outcome.evaluations <= config.max_evaluations + 2 + polish_cap,
        "evaluations {} should not exceed the coordinate budget {} (+2) plus the polish budget {}",
        outcome.evaluations,
        config.max_evaluations,
        polish_cap
    );

    for change in &outcome.changes {
        assert!(
            pinned.iter().all(|&(pi, _)| pi != change.index),
            "optimizer must never change a pinned tier's angle (tier {})",
            change.index
        );
    }

    // Applying the outcome must still close and must not have moved any pinned
    // tier's angle at all.
    let mut history = History::new();
    let mut applied_design = design.clone();
    apply_optimize_outcome(&mut history, &mut applied_design, &outcome)
        .expect("applying the outcome must succeed against the same design it was computed from");
    assert!(applied_design.is_closed());
    for &(pi, angle) in &pinned {
        assert_eq!(applied_design.tiers[pi].angle_deg, angle);
    }
}

/// The invariant of [`optimize_design_never_worsens_the_score_and_never_touches_a_pinned_tier`]
/// with a cheaper run: `max_evaluations: 8` and the polish stage disabled. The two `Full`
/// scorings every call pays for remain, so the wall time is printed, not asserted.
#[test]
fn optimize_design_never_worsens_the_score_and_never_touches_a_pinned_tier_on_a_small_budget() {
    on_each(meet_derived(), rbc_445(), check_small_budget);
}

fn check_small_budget(start_design: &Design) {
    let mut design = start_design.clone();
    let free = free_tier_indices(&design);
    assert!(!free.is_empty(), "fixture must have something free to move");
    let mut state = 777u64;
    for &i in &free {
        let r = (search::splitmix64_next(&mut state) % 1000) as f64 / 1000.0; // [0, 1)
        design.tiers[i].angle_deg = (r - 0.5).mul_add(6.0, design.tiers[i].angle_deg); // +/- 3 degrees
    }
    let pinned: Vec<(usize, f64)> = design
        .tiers
        .iter()
        .enumerate()
        .filter(|(_, t)| matches!(t.constraint, MeetConstraint::ScaleReference(_)))
        .map(|(i, t)| (i, t.angle_deg))
        .collect();

    let material = GemMaterial::diamond();
    let config = OptimizeConfig {
        seed: 42,
        max_evaluations: 8,
        polish_start_step_deg: None,
        polish_max_evaluations: None,
        ..OptimizeConfig::default()
    };
    let start = std::time::Instant::now();
    let outcome = optimize_design(&design, &material, &config, &SearchHooks::default())
        .expect("perturbed design must still solve");
    let elapsed = start.elapsed();
    println!(
        "small-budget optimize invariant: {} evaluation(s) in {:.3}s wall time \
         (max_evaluations={}, polish disabled)",
        outcome.evaluations,
        elapsed.as_secs_f64(),
        config.max_evaluations,
    );

    assert!(
        outcome.after_score <= outcome.before_score + 1e-4,
        "optimizer must not worsen the score: before={} after={}",
        outcome.before_score,
        outcome.after_score
    );
    assert!(outcome.evaluations > 0, "the run searched");
    assert!(
        outcome.evaluations <= config.max_evaluations + 2,
        "evaluations {} should not exceed the coordinate budget {} (+2)",
        outcome.evaluations,
        config.max_evaluations
    );
    for change in &outcome.changes {
        assert!(
            pinned.iter().all(|&(pi, _)| pi != change.index),
            "optimizer must never change a pinned tier's angle (tier {})",
            change.index
        );
    }

    let mut history = History::new();
    let mut applied_design = design.clone();
    apply_optimize_outcome(&mut history, &mut applied_design, &outcome)
        .expect("applying the outcome must succeed against the same design it was computed from");
    assert!(applied_design.is_closed());
    let changed_locked_tier = |applied: &Design| {
        pinned
            .iter()
            .find(|&&(tier, angle)| applied.tiers[tier].angle_deg.to_bits() != angle.to_bits())
            .map(|&(tier, _)| tier)
    };
    assert_eq!(changed_locked_tier(&applied_design), None);
    let &(locked, _) = pinned.first().expect("the fixture has a pinned tier");
    applied_design.tiers[locked].angle_deg += 1.0;
    assert_eq!(
        changed_locked_tier(&applied_design),
        Some(locked),
        "an otherwise valid applied result fails when it moves one locked tier"
    );
}

/// An outcome without provenance is not certified against any original network, so
/// `apply_optimize_outcome` refuses it before `History` sees it: the design is
/// untouched and there is nothing to undo. (A certified outcome goes through `History` as one
/// undoable [`crate::edit::Edit::Batch`]: see `applying_the_result_is_one_exact_undo_step`
/// and `stale_identity_and_hand_constructed_damage_fail_before_history_changes` in
/// `meet_preservation`'s tests.)
#[test]
fn an_uncertified_single_tier_outcome_cannot_enter_history() {
    on_each(meet_derived(), rbc_445(), check_uncertified_single);
}

fn check_uncertified_single(design: &Design) {
    let free = free_tier_indices(design)[0];
    let outcome = uncertified_outcome(
        4,
        vec![AngleChange {
            index: free,
            from_deg: design.tiers[free].angle_deg,
            to_deg: design.tiers[free].angle_deg + 1.0,
        }],
    );
    let mut history = History::new();
    let mut design = design.clone();
    let before = design.clone();
    assert!(apply_optimize_outcome(&mut history, &mut design, &outcome).is_err());
    assert_eq!(design, before);
    assert!(!history.can_undo());
}

/// An uncertified outcome touching several tiers is refused as a whole: neither
/// tier changes and no history step is recorded. (The positive counterpart, that a
/// certified multi-tier result undoes as ONE `Ctrl+Z` restoring every angle at once,
/// is `applying_the_result_is_one_exact_undo_step` in `search_results`.)
#[test]
fn an_uncertified_multi_tier_outcome_is_rejected_atomically() {
    on_each(meet_derived(), rbc_445(), check_uncertified_multi);
}

fn check_uncertified_multi(design: &Design) {
    let free = free_tier_indices(design);
    let (first, second) = (free[0], free[1]);
    let original_a = design.tiers[first].angle_deg;
    let original_b = design.tiers[second].angle_deg;
    let outcome = uncertified_outcome(
        8,
        vec![
            AngleChange {
                index: first,
                from_deg: original_a,
                to_deg: original_a + 1.0,
            },
            AngleChange {
                index: second,
                from_deg: original_b,
                to_deg: original_b - 0.5,
            },
        ],
    );
    let mut history = History::new();
    let mut design = design.clone();
    let before = design.clone();
    assert!(apply_optimize_outcome(&mut history, &mut design, &outcome).is_err());
    assert_eq!(design, before);
    assert!(!history.can_undo());
}

/// An [`AngleChange`] naming a tier index that does not exist leaves `design` completely
/// untouched, with no partial application of the changes before it in the batch.
#[test]
fn apply_optimize_outcome_rejects_out_of_range_index_without_mutating_design() {
    on_each(meet_derived(), rbc_445(), check_out_of_range);
}

fn check_out_of_range(design: &Design) {
    let first = free_tier_indices(design)[0];
    let original_a = design.tiers[first].angle_deg;
    let tier_count = design.tiers.len();
    let outcome = uncertified_outcome(
        8,
        vec![
            AngleChange {
                index: first,
                from_deg: original_a,
                to_deg: original_a + 1.0,
            },
            AngleChange {
                index: tier_count + 5,
                from_deg: 0.0,
                to_deg: 1.0,
            },
        ],
    );
    let mut history = History::new();
    let mut design = design.clone();
    let err = apply_optimize_outcome(&mut history, &mut design, &outcome)
        .expect_err("an out-of-range index must be rejected");
    assert_eq!(err.index, tier_count + 5);
    assert_eq!(err.tier_count, tier_count);
    assert!((design.tiers[first].angle_deg - original_a).abs() < 1e-9);
    assert!(!history.undo(&mut design).unwrap());
}

/// An [`AngleChange`] must never be written to a tier that an earlier edit moved into its
/// `index`. The tier's current angle is compared with `change.from_deg` bit for bit before
/// anything is applied, not just the index range. Here a `MoveTier` shifts a tier of another
/// angle into a free tier's index, and a change computed for the old tier must be rejected.
#[test]
fn apply_optimize_outcome_rejects_a_stale_change_after_move_tier_without_mutating_design() {
    on_each(meet_derived(), rbc_445(), check_stale_after_move);
}

fn check_stale_after_move(start: &Design) {
    let mut design = start.clone();
    let target = free_tier_indices(&design)[0];
    let source = last_tier_of_another_angle(&design, target);
    let stale_from_deg = design.tiers[target].angle_deg;

    let mut history = History::new();
    history
        .apply(
            &mut design,
            Edit::MoveTier {
                from: source,
                to: target,
            },
        )
        .expect("move must apply");
    assert_ne!(
        design.tiers[target].angle_deg.to_bits(),
        stale_from_deg.to_bits(),
        "the move must actually change which tier sits there, or this test proves nothing"
    );

    let outcome = uncertified_outcome(
        4,
        vec![AngleChange {
            index: target,
            from_deg: stale_from_deg,
            to_deg: stale_from_deg + 2.0,
        }],
    );

    let before_apply = design.clone();
    let err = apply_optimize_outcome(&mut history, &mut design, &outcome)
        .expect_err("a stale from_deg must be rejected, not silently written to the wrong tier");
    assert_eq!(err.index, target);
    assert_eq!(
        design, before_apply,
        "a rejected outcome must leave the design completely untouched"
    );
}

// --- requests that would break a run ---

/// A request for any number of alternatives is read as a bounded one: no size arithmetic
/// overflows and the pool never asks for more than the cap. A NaN separation is raised, so
/// the driver (which reads the same figure as the pool) can find distinct starts.
#[test]
fn a_huge_candidate_request_is_capped() {
    let options = super::super::OptimizeOptions {
        keep_candidates: usize::MAX,
        ..super::super::OptimizeOptions::default()
    };
    assert_eq!(
        options.candidate_capacity(),
        super::super::options::MAX_KEPT_CANDIDATES
    );
    assert_eq!(
        options.pool_capacity(),
        super::super::options::MAX_KEPT_CANDIDATES + super::super::options::FULL_GATE_RESERVE
    );
    assert!(
        options.separation_deg(f64::NAN) > 0.0,
        "a NaN step is raised"
    );
    let options = super::super::OptimizeOptions {
        candidate_separation_deg: Some(f64::NAN),
        ..options
    };
    assert!(
        options.separation_deg(0.125) > 0.0,
        "a NaN separation is raised"
    );
}

/// The budget figure adds and multiplies with saturation, so an absurd request neither
/// overflows nor wraps to a small budget.
#[test]
fn the_budget_figure_saturates_instead_of_overflowing() {
    let config = OptimizeConfig {
        max_evaluations: usize::MAX,
        starts: usize::MAX,
        polish_start_step_deg: Some(0.5),
        polish_max_evaluations: Some(usize::MAX),
        ..OptimizeConfig::default()
    };
    assert_eq!(
        super::super::inclusive_max_evaluations_for(&config, usize::MAX, 3),
        usize::MAX
    );
    assert_eq!(
        super::super::inclusive_max_evaluations(&config, 3),
        usize::MAX
    );
}

/// The scoring identity names every request field that changes what a run accepts or
/// returns (the girdle floors, the number of candidates kept, their separation), and leaves out
/// the execution knobs (`starts`, `max_lanes`), which change only how the run is spread.
#[test]
fn the_scoring_identity_names_what_changes_a_run_and_not_how_it_is_spread() {
    let material = GemMaterial::diamond();
    let config = OptimizeConfig::default();
    let options = super::super::OptimizeOptions::default();
    let identity = |config: &OptimizeConfig, options: &super::super::OptimizeOptions| {
        super::super::provenance::scoring_identity(&material, config, options)
    };
    let base = identity(&config, &options);
    let changed = [
        super::super::OptimizeOptions {
            min_girdle_fraction: Some(0.5),
            ..options.clone()
        },
        super::super::OptimizeOptions {
            min_girdle_thinnest_fraction: Some(0.4),
            ..options.clone()
        },
        super::super::OptimizeOptions {
            keep_candidates: options.keep_candidates + 1,
            ..options.clone()
        },
        super::super::OptimizeOptions {
            candidate_separation_deg: Some(0.7),
            ..options.clone()
        },
    ];
    for (which, other) in changed.iter().enumerate() {
        assert_ne!(identity(&config, other), base, "option change {which}");
    }
    let spread = OptimizeConfig {
        starts: 5,
        max_lanes: 3,
        ..config
    };
    assert_eq!(identity(&spread, &options), base, "execution knobs");
}

/// A step that is zero or not a number would end the descent on the budget alone or skip
/// it; it takes its default, and a valid configuration is untouched.
#[test]
fn unusable_steps_take_their_defaults_and_a_valid_config_is_untouched() {
    let valid = OptimizeConfig::default();
    assert_eq!(valid.sanitised(), valid);
    let broken = OptimizeConfig {
        initial_step_deg: f64::NAN,
        min_step_deg: 0.0,
        polish_start_step_deg: Some(f64::NAN),
        ..valid
    };
    let fixed = broken.sanitised();
    assert_eq!(fixed.initial_step_deg, valid.initial_step_deg);
    assert_eq!(fixed.min_step_deg, valid.min_step_deg);
    assert_eq!(fixed.polish_start_step_deg, None);
}

/// A tier whose angle lies outside its own range gets the range widened to hold it, and a
/// look guard with a NaN tolerance reads the default's.
#[test]
fn a_request_is_made_usable_for_its_design() {
    on_each(meet_derived(), rbc_445(), check_usable_request);
}

fn check_usable_request(design: &Design) {
    let free = free_tier_indices(design);
    let (first, second) = (free[0], free[1]);
    let start = design.tiers[first].angle_deg;
    let mut options = super::super::OptimizeOptions::default();
    options
        .angle_bounds
        .insert(first, (start + 1.0, start + 2.0));
    options.angle_bounds.insert(second, (f64::NAN, 3.0));
    options.look_guard = Some(super::super::LookGuard {
        share_tolerance: f64::NAN,
        share_floor: -1.0,
        ..super::super::LookGuard::DEFAULT
    });
    options.row_search = Some(super::super::RowSearch { budget_share: 7.0 });

    let fixed = options.sanitised_for(design);
    assert_eq!(fixed.angle_bounds[&first], (start, start + 2.0));
    assert!(
        fixed.angle_bounds[&second].0.is_nan(),
        "a non-finite pair is left to be ignored"
    );
    assert_eq!(fixed.look_guard, Some(super::super::LookGuard::DEFAULT));
    assert_eq!(
        fixed.row_search,
        Some(super::super::RowSearch { budget_share: 1.0 })
    );

    let valid = super::super::OptimizeOptions::default();
    assert_eq!(valid.sanitised_for(design), valid);
}
