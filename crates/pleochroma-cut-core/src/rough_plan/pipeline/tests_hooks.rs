//! What the pipeline tells its hooks and what it does when they say stop: the event order, the
//! hints, a time stop that keeps the layouts found so far, a cancel that gives none, and a panic
//! in a lane that reaches the caller.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::{AtomicUsize, Ordering},
};

use super::{
    super::{FitStage, PlanProgress, parallel::refuse_lanes_from, plan::plan, shaped::ShapedCtx},
    CallbackHooks, PlanHint, PlanHooks, plan_with, run_plan,
    tests_support::{Silent, cut_block, list_bits, plain_block, plain_block_of_two_designs},
};

/// The kinds of `events` in the order they first appear.
fn first_kinds(events: &[PlanProgress]) -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> = Vec::new();
    for event in events {
        let kind = match event {
            PlanProgress::Pareto => "Pareto",
            PlanProgress::Grid { .. } => "Grid",
            PlanProgress::Dp { .. } => "Dp",
            PlanProgress::Alternatives { .. } => "Alternatives",
            PlanProgress::Uniform { .. } => "Uniform",
            PlanProgress::Refine => "Refine",
            PlanProgress::Fit { .. } => "Fit",
            PlanProgress::LaneSpawnFailed => "LaneSpawnFailed",
        };
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds
}

/// A `Fit` event over one design, as the one-design chunks of the fit report it.
fn fit_of_one(stage: FitStage, done: usize) -> PlanProgress {
    PlanProgress::Fit {
        stage,
        done,
        total: 1,
    }
}

/// The `Fit` events of `events` with consecutive repeats collapsed (the exact search polls with
/// a repeat of its opening event, as often as it likes).
fn fit_events(events: &[PlanProgress]) -> Vec<PlanProgress> {
    let mut fits: Vec<PlanProgress> = events
        .iter()
        .copied()
        .filter(|event| matches!(event, PlanProgress::Fit { .. }))
        .collect();
    fits.dedup();
    fits
}

/// The cut orders the `Dp` events name, consecutive repeats collapsed, and a check that every
/// `Dp` event is one of six.
fn dp_orders(events: &[PlanProgress]) -> Vec<usize> {
    let mut orders: Vec<usize> = Vec::new();
    for event in events {
        if let PlanProgress::Dp { order, of } = *event {
            assert_eq!(of, 6, "six cut orders in all");
            orders.push(order);
        }
    }
    orders.dedup();
    orders
}

/// The exact shape of the event list of one lane on the plain fixture: one `Pareto` first, the
/// first cut-order pass naming the orders 0 to 5 in turn, the refinement as one unbroken run, and
/// the fit as the suffix, listed in full (the fixture has three designs, which the fit cuts into
/// three chunks of one design: every chunk screens, then every chunk searches and polishes).
fn assert_plain_event_list(events: &[PlanProgress]) {
    assert_eq!(events.first(), Some(&PlanProgress::Pareto));
    let paretos = events
        .iter()
        .filter(|event| **event == PlanProgress::Pareto)
        .count();
    assert_eq!(paretos, 1, "one Pareto event");
    assert_eq!(dp_orders(events)[..6], [0, 1, 2, 3, 4, 5], "the first pass");

    let refines: Vec<usize> = events
        .iter()
        .enumerate()
        .filter(|(_, event)| **event == PlanProgress::Refine)
        .map(|(index, _)| index)
        .collect();
    let (first, last) = (refines[0], refines[refines.len() - 1]);
    assert_eq!(refines.len(), last - first + 1, "the refinement is one run");

    let first_fit = events
        .iter()
        .position(|event| matches!(event, PlanProgress::Fit { .. }))
        .expect("the fit reports");
    assert!(first_fit > last, "the fit comes after the refinement");
    assert!(
        events[first_fit..]
            .iter()
            .all(|event| matches!(event, PlanProgress::Fit { .. })),
        "the fit events are the suffix"
    );
    let mut expected = Vec::new();
    for _ in 0..3 {
        expected.push(fit_of_one(FitStage::Screen, 0));
        expected.push(fit_of_one(FitStage::Screen, 1));
    }
    for _ in 0..3 {
        expected.push(fit_of_one(FitStage::Exact, 0));
        expected.push(fit_of_one(FitStage::Exact, 1));
        expected.push(fit_of_one(FitStage::Polish, 0));
        expected.push(fit_of_one(FitStage::Polish, 1));
    }
    assert_eq!(fit_events(events), expected, "the fit events");
}

/// `plan()` reports the stages in a fixed order: on a plain block Pareto, the
/// piece table (Grid), the cut orders (Dp), the alternatives, the equal-cell pass (Uniform), the
/// refinement and last the single-stone fit; on a shaped rough the fit comes before the
/// equal-cell pass. The event list of `plan()` is that of the pipeline on one lane.
#[test]
fn plan_reports_the_events_it_reported_before() {
    let plain = plain_block();
    let mut plain_events = Vec::new();
    let planned = plan(&plain.input(), &mut |event| {
        plain_events.push(event);
        true
    })
    .expect("not cancelled");
    assert_eq!(
        first_kinds(&plain_events),
        [
            "Pareto",
            "Grid",
            "Dp",
            "Alternatives",
            "Uniform",
            "Refine",
            "Fit"
        ],
        "plain block"
    );
    assert_eq!(plain_events.first(), Some(&PlanProgress::Pareto));
    assert!(matches!(
        plain_events.last(),
        Some(PlanProgress::Fit { .. })
    ));
    assert_plain_event_list(&plain_events);
    let hooks = Silent::recording();
    let again = plan_with(&plain.input(), 1, &hooks).expect("not cancelled");
    assert_eq!(hooks.log(), plain_events);
    assert_eq!(list_bits(&again), list_bits(&planned));

    let shaped = cut_block();
    let mut shaped_events = Vec::new();
    plan(&shaped.input(), &mut |event| {
        shaped_events.push(event);
        true
    })
    .expect("not cancelled");
    assert_eq!(
        first_kinds(&shaped_events),
        [
            "Pareto",
            "Grid",
            "Dp",
            "Alternatives",
            "Fit",
            "Uniform",
            "Refine"
        ],
        "shaped rough"
    );
    assert!(matches!(shaped_events.last(), Some(PlanProgress::Refine)));
    assert_eq!(shaped_events.first(), Some(&PlanProgress::Pareto));
    assert_eq!(
        shaped_events
            .iter()
            .filter(|event| **event == PlanProgress::Pareto)
            .count(),
        1
    );
    assert_eq!(dp_orders(&shaped_events)[..6], [0, 1, 2, 3, 4, 5]);
}

/// The pipeline announces its totals as hints before the stages report: the grid and DP
/// ticks first, one `OrderFinished` per cut order, what the orders found, then the three fit
/// stages with the number of designs they will report.
#[test]
fn the_pipeline_announces_the_work_ahead_as_hints() {
    let fixture = plain_block();
    let hooks = Silent::recording();
    plan_with(&fixture.input(), 3, &hooks).expect("not cancelled");
    let hints = hooks.hints();
    assert_eq!(hints.len(), 12, "{hints:?}");
    assert!(matches!(hints[0], PlanHint::Grid(cells) if cells > 0));
    assert!(matches!(hints[1], PlanHint::Dp(ticks) if ticks > 0));
    assert!(
        hints[2..8]
            .iter()
            .all(|hint| *hint == PlanHint::OrderFinished)
    );
    assert!(matches!(
        hints[8],
        PlanHint::Found { layouts, best_ct } if layouts > 0 && best_ct > 0.0
    ));
    let designs = fixture.hulls.len();
    assert_eq!(hints[9], PlanHint::Fit(FitStage::Screen, designs));
    assert_eq!(hints[10], PlanHint::Fit(FitStage::Exact, designs));
    assert_eq!(hints[11], PlanHint::Fit(FitStage::Polish, designs));
}

/// A shaped plan whose grid ended below the asked-for cells tells its hooks once, with the
/// asked-for and the used cell counts; a plain block, which has no capped grid, tells nothing.
#[test]
fn a_capped_shaped_grid_is_reported_once() {
    const SMALL_CAP: usize = 25_000;
    let fixture = cut_block();
    let ctx = ShapedCtx::new(&fixture.model, &fixture.settings).expect("a shaped rough");
    let ctx = ShapedCtx {
        piece_cap: Some(SMALL_CAP),
        ..ctx
    };
    let grid = ctx.choose_grid(&fixture.settings);
    assert!(
        grid.resolution_capped(),
        "the small cap binds on this rough"
    );

    let hooks = Silent::recording();
    run_plan(&fixture.input(), 1, &hooks, Some(SMALL_CAP)).expect("not cancelled");
    let capped: Vec<PlanHint> = hooks
        .hints()
        .into_iter()
        .filter(|hint| matches!(hint, PlanHint::ResolutionCapped { .. }))
        .collect();
    assert_eq!(
        capped,
        [PlanHint::ResolutionCapped {
            asked: grid.asked_cells,
            cells: grid.cells,
        }]
    );
    assert_ne!(grid.asked_cells, grid.cells);

    let plain = Silent::recording();
    plan_with(&plain_block().input(), 1, &plain).expect("not cancelled");
    assert!(
        !plain
            .hints()
            .iter()
            .any(|hint| matches!(hint, PlanHint::ResolutionCapped { .. })),
        "a plain block never reports a capped grid"
    );
}

/// A stop by the time limit returns the layouts found so far (ranked, not refined) and
/// never `None`; the same stop as a cancel returns `None`. A limit that passes inside the tables
/// has found nothing yet and gives an empty list.
#[test]
fn a_time_stop_returns_the_layouts_found_so_far() {
    let fixture = cut_block();
    let input = fixture.input();
    let counted = Silent::default();
    let full = plan_with(&input, 1, &counted).expect("the full plan finishes");
    assert_ne!(full.len(), 0, "the full plan has layouts");
    let total = counted.events();
    assert!(total > 50, "the stops below need a plan of some length");

    for stop in [1, 3, total / 2, total * 3 / 4, total - 1] {
        let cancelled = plan_with(&input, 1, &Silent::stopping_after(stop));
        assert!(cancelled.is_none(), "a cancel after {stop} of {total}");
        let timed = plan_with(&input, 1, &Silent::time_limited_after(stop));
        let layouts = timed.unwrap_or_else(|| panic!("a time stop after {stop} is not a cancel"));
        if stop == 1 {
            assert!(layouts.is_empty(), "nothing is found inside the tables");
        }
        if stop == total - 1 {
            assert!(
                !layouts.is_empty(),
                "a stop inside the refinement keeps the unrefined layouts"
            );
        }
    }
}

/// A cancel ends every path after a few events, on one lane and on three.
#[test]
fn a_cancel_ends_every_path_after_a_few_events() {
    for fixture in [plain_block(), plain_block_of_two_designs(), cut_block()] {
        let input = fixture.input();
        for lanes in [1, 3] {
            let hooks = Silent::stopping_after(2);
            assert!(plan_with(&input, lanes, &hooks).is_none());
            assert!(
                hooks.events() < 100,
                "{} events after a cancel on the second",
                hooks.events()
            );
        }
    }
}

/// A hook whose cut-order progress panics, as a bug inside one lane would.
struct PanicsInTheDp;

impl PlanHooks for PanicsInTheDp {
    fn event(&self, event: PlanProgress) -> bool {
        assert!(
            !matches!(event, PlanProgress::Dp { .. }),
            "a lane went wrong"
        );
        true
    }

    fn should_stop(&self) -> bool {
        false
    }

    fn time_stopped(&self) -> bool {
        false
    }

    fn lane_spawn_failed(&self) -> bool {
        false
    }
}

/// A panic while the lanes run reaches the caller (the worker thread catches exactly this
/// and reports an internal error) and does not hang the other lanes.
#[test]
fn a_panic_in_a_lane_reaches_the_caller() {
    let fixture = plain_block();
    let input = fixture.input();
    let outcome = catch_unwind(AssertUnwindSafe(|| plan_with(&input, 3, &PanicsInTheDp)));
    assert!(outcome.is_err(), "the panic is not swallowed");
}

/// A lane thread the operating system refuses ends the plan with `None` like a cancel, but
/// the hooks know it was no cancel: `lane_spawn_failed` is true, and the callback heard
/// `LaneSpawnFailed` once. A plain cancel leaves it false. `run_lanes` gives the
/// same `None` for both, so only the hooks can tell them apart.
#[test]
fn a_refused_lane_thread_ends_the_plan_and_the_hooks_know_it_was_no_cancel() {
    let fixture = plain_block();
    let input = fixture.input();

    let mut spawn_events = 0;
    let mut callback = |event: PlanProgress| {
        spawn_events += usize::from(event == PlanProgress::LaneSpawnFailed);
        true
    };
    let hooks = CallbackHooks::new(&mut callback);
    refuse_lanes_from(Some(0));
    let refused = plan_with(&input, 3, &hooks);
    refuse_lanes_from(None);
    assert!(refused.is_none(), "the plan cannot run without a thread");
    assert!(hooks.lane_spawn_failed());
    assert_eq!(spawn_events, 1, "the callback is told once");

    let mut cancel = |_: PlanProgress| false;
    let hooks = CallbackHooks::new(&mut cancel);
    assert!(plan_with(&input, 3, &hooks).is_none());
    assert!(
        !hooks.lane_spawn_failed(),
        "a cancel is not a spawn failure"
    );
}

/// The hooks of a callback ask it no more once it said stop, and the stop test of the
/// refinement is the event stream's `Refine` event.
#[test]
fn the_callback_hooks_latch_the_first_stop() {
    let calls = AtomicUsize::new(0);
    let mut callback = |_: PlanProgress| calls.fetch_add(1, Ordering::Relaxed) < 2;
    let hooks = CallbackHooks::new(&mut callback);
    assert!(hooks.event(PlanProgress::Pareto));
    assert!(!hooks.should_stop(), "the second answer is still go on");
    assert!(hooks.should_stop(), "the third says stop");
    assert!(!hooks.event(PlanProgress::Pareto));
    assert!(hooks.should_stop());
    assert_eq!(calls.load(Ordering::Relaxed), 3, "no call after the stop");
}
