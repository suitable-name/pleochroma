//! The desktop's Baseline hub driven through its own entry points with a controlled clock: the
//! order of the jobs, the newest edit, the origin words and the one-off sentence
//! (the web hub works the same way).

use super::*;
use crate::gui::{background::JobControl, editor::callbacks::test_window::TestWindow};
use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
use pleochroma_editor::{
    baseline_view::{book::DEBOUNCE_MS, present::DESIGN_NOT_SCORED},
    material_lookup::{EditorMaterialLookup, resolve_stone_material},
    sweep::{ScoreOutcome, SweepOptions, score_design},
};
use std::sync::atomic::AtomicBool;

/// A brilliant with its pavilion main at `pavilion_deg`, at the schedule's index 1.54.
fn brilliant(pavilion_deg: f64) -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.meta.refractive_index = 1.54;
    design.tiers[5].angle_deg = pavilion_deg;
    design.ensure_tier_ids();
    design
}

/// The figures of `design`, scored here and not through the strip.
fn measured(design: &Design) -> RowMetrics {
    let material = resolve_stone_material(
        &design.material,
        design.meta.refractive_index,
        &EditorMaterialLookup::new(&[]),
    )
    .expect("the index names a material");
    let options = SweepOptions {
        tilt_average: false,
        workers: 1,
    };
    let outcome = score_design(design, None, &material, &options, &AtomicBool::new(false))
        .expect("not cancelled");
    match outcome {
        ScoreOutcome::Scored(scored) => scored.metrics,
        ScoreOutcome::NoStone(reason) => panic!("the design scores: {reason}"),
    }
}

fn hub() -> Hub {
    Hub {
        render_ctx: Some(Arc::new(Mutex::new(RenderContext::default()))),
        ..Hub::default()
    }
}

/// Starts the job due at `at` and waits for its figures; the side it scored.
fn run_due(hub: &mut Hub, at: Instant, generation: u64) -> Option<Side> {
    hub.advance(at, generation, false);
    hub.start_next(at);
    let run = hub.run.as_mut()?;
    let side = run.job.side;
    run.handle.wait();
    hub.poll_run(at);
    Some(side)
}

/// The Baseline's epoch belongs to the thread that holds the Baseline: a Baseline installed on
/// another thread changes neither the marker nor the copy here. It fails when the epoch is one
/// counter of the whole process, which left this thread's job without its Baseline.
#[test]
fn a_baseline_installed_on_another_thread_leaves_this_one_current() {
    let snapshot = || DesignSnapshot {
        design: brilliant(-41.0),
        solved: None,
        label: "Start".to_owned(),
        origin: SnapshotOrigin::Taken,
    };
    let epoch = install_baseline(snapshot());
    std::thread::scope(|scope| {
        scope.spawn(|| {
            install_baseline(snapshot());
        });
    });
    assert_eq!(baseline_marker(), (epoch, true));
    assert_eq!(baseline_clone().map(|(held, _)| held), Some(epoch));
}

/// The Baseline is scored first, then only the newest edit, once the debounce has passed since
/// its masts; an older solve that arrives late replaces nothing, and figures already scored are
/// not scored again. It fails when the desktop schedules by its own clock rules, accepts the
/// older feed or scores a superseded design.
#[test]
fn the_baseline_goes_first_and_only_the_newest_edit_follows() {
    let mut hub = hub();
    let opened = brilliant(-41.0);
    let edited = brilliant(-43.0);
    let start = hub.started;
    let after = |millis: u64| start + Duration::from_millis(millis);

    let epoch = install_baseline(DesignSnapshot {
        design: opened.clone(),
        solved: None,
        label: "Start".to_owned(),
        origin: SnapshotOrigin::Taken,
    });
    hub.baseline_installed(epoch, Origin::Opened, Some(1), &opened, after(0));
    let masts = opened.solve().expect("every tier is pinned");
    hub.feed(&Arc::new(opened.clone()), &masts, 1, after(0));
    let newer = edited.solve().expect("every tier is pinned");
    hub.feed(&Arc::new(edited.clone()), &newer, 2, after(100));
    hub.feed(&Arc::new(opened.clone()), &masts, 1, after(150));
    assert!(
        hub.book.solved_masts(1).is_none(),
        "the older solve is dropped"
    );
    assert!(hub.book.solved_masts(2).is_some());

    assert_eq!(run_due(&mut hub, after(99 + DEBOUNCE_MS), 2), None);
    assert_eq!(
        run_due(&mut hub, after(100 + DEBOUNCE_MS), 2),
        Some(Side::Baseline)
    );
    assert_eq!(
        hub.book.design_figures(2),
        None,
        "the design is not scored yet"
    );
    assert_eq!(
        run_due(&mut hub, after(100 + DEBOUNCE_MS), 2),
        Some(Side::Design)
    );
    let (_, design_metrics) = hub.book.design_figures(2).expect("scored");
    let (_, baseline_metrics) = hub.book.baseline_figures().expect("scored");
    assert_eq!(design_metrics, Some(measured(&edited)));
    assert_eq!(baseline_metrics, Some(measured(&opened)));
    assert_eq!(hub.book.design_figures(1), None);
    assert_eq!(
        run_due(&mut hub, after(5_000), 2),
        None,
        "nothing is scored twice"
    );
}

/// The generation handed to the store lets the next solve of that design fill the masts of a
/// Baseline set before its solve. A solve of another design, and a Baseline that was not taken
/// from the open design (a trial), leave it without.
#[test]
fn a_baseline_set_before_its_solve_gets_its_masts() {
    let solved_after = |generation: Option<u64>, fed: &Design, fed_at: u64| {
        let mut hub = hub();
        let design = brilliant(-41.0);
        let start = hub.started;
        let epoch = install_baseline(DesignSnapshot {
            design: design.clone(),
            solved: None,
            label: "Start".to_owned(),
            origin: SnapshotOrigin::Taken,
        });
        hub.baseline_installed(epoch, Origin::Set, generation, &design, start);
        let masts = fed.solve().expect("every tier is pinned");
        hub.feed(&Arc::new(fed.clone()), &masts, fed_at, start);
        baseline_clone().and_then(|(_, held)| held.solved)
    };

    let tiers = brilliant(-41.0).tiers.len();
    let filled = solved_after(Some(3), &brilliant(-41.0), 3);
    assert_eq!(filled.map(|masts| masts.len()), Some(tiers));
    assert!(solved_after(Some(3), &brilliant(-43.0), 4).is_none());
    assert!(solved_after(None, &brilliant(-41.0), 3).is_none());
}

/// Set as Baseline while the one before is still measured stops that measurement, and the next
/// look scores the new one. Fails when the new figures wait for the end of the old measurement.
#[test]
fn another_baseline_stops_the_measurement_of_the_one_before() {
    let mut hub = hub();
    let (opened, set) = (brilliant(-41.0), brilliant(-43.0));
    let at = hub.started + Duration::from_secs(1);
    let install = |hub: &mut Hub, origin: Origin, design: &Design| {
        let epoch = install_baseline(DesignSnapshot {
            design: design.clone(),
            solved: None,
            label: "Held".to_owned(),
            origin: SnapshotOrigin::Taken,
        });
        hub.baseline_installed(epoch, origin, None, design, hub.started);
    };
    install(&mut hub, Origin::Opened, &opened);
    let masts = opened.solve().expect("every tier is pinned");
    let fed_at = hub.started;
    hub.feed(&Arc::new(opened), &masts, 1, fed_at);
    hub.advance(at, 1, false);
    hub.start_next(at);
    assert_eq!(
        hub.run.as_ref().map(|run| run.job.side),
        Some(Side::Baseline),
        "the opened Baseline is measured"
    );

    install(&mut hub, Origin::Set, &set);
    assert!(hub.run.is_none(), "its measurement is stopped");
    assert_eq!(run_due(&mut hub, at, 1), Some(Side::Baseline));
    let (_, figures) = hub.book.baseline_figures().expect("scored");
    assert_eq!(figures, Some(measured(&set)), "the figures of the new one");
}

#[test]
fn closing_the_baseline_hub_transfers_the_real_scoring_handle() {
    use crate::harness_support::view_workers::ViewWorkers;

    let workers = ViewWorkers::begin();
    let mut hub = hub();
    let design = brilliant(-41.0);
    let at = hub.started + Duration::from_secs(1);
    let epoch = install_baseline(DesignSnapshot {
        design: design.clone(),
        solved: None,
        label: "Start".to_owned(),
        origin: SnapshotOrigin::Taken,
    });
    let started = hub.started;
    hub.baseline_installed(epoch, Origin::Opened, Some(1), &design, started);
    let masts = design.solve().expect("the fixture solves");
    hub.feed(&Arc::new(design), &masts, 1, started);
    hub.advance(at, 1, false);
    hub.start_next(at);
    assert!(hub.run.is_some());
    drop(hub);
    workers.end();
    assert_eq!(workers.remaining(), ["baseline-deltas"]);
    assert!(workers.drained_within(Duration::from_secs(10)));
    assert_eq!(workers.take_panicked(), [] as [&str; 0]);
}

#[test]
fn closing_retires_active_baseline_scoring_without_leaving_a_timer() {
    use crate::{gui::window_local::release_all, harness_support::view_workers::ViewWorkers};
    use std::sync::mpsc::channel;

    pleochroma_cut_ui_units::on_ui_thread(|| {
        for accepted in [true, false] {
            let workers = ViewWorkers::begin();
            let design = brilliant(-41.0);
            let mut hub = opened_hub(&design);
            let at = hub.started + Duration::from_secs(1);
            hub.advance(at, 1, false);
            let now_ms = hub.ms(at);
            let job = hub.book.next_job(now_ms).expect("the baseline is due");
            let material = resolve_stone_material(
                &design.material,
                design.meta.refractive_index,
                &EditorMaterialLookup::new(&[]),
            )
            .expect("the fixture resolves");
            let payload = worker::Job {
                design: Arc::new(design),
                solved: None,
                material,
                tilt: false,
            };
            let (entered, working) = channel();
            let (release, gate) = channel();
            let (result, outcome) = channel();
            let handle = PolledJob::start_for_view("baseline-deltas", 1, move |control| {
                entered.send(()).expect("the owner observes worker entry");
                gate.recv_timeout(Duration::from_secs(10)).expect("the owner releases scoring");
                let scored = worker::run(&payload, control.flag());
                result.send(scored.part.clone()).expect("the owner observes the score");
                scored
            })
            .expect("the worker starts");
            hub.run = Some(Run { job, handle, key: "key".to_owned(), ticket: None });
            hub.timer.start(TimerMode::Repeated, Duration::from_secs(60), tick_now);
            assert!(hub.timer.running());
            HUB.set(hub);
            working.recv_timeout(Duration::from_secs(10)).expect("the worker is active");
            if accepted {
                stop_for_close();
            } else {
                release_all();
            }
            assert!(HUB.peek(|hub| hub.run.is_none() && hub.ui.is_none() && !hub.timer.running()));
            release.send(()).expect("scoring is waiting");
            assert_eq!(outcome.recv_timeout(Duration::from_secs(10)), Ok(Part::Cancelled));
            workers.end();
            assert!(workers.drained_within(Duration::from_secs(10)));
            assert_eq!(workers.take_panicked(), [] as [&str; 0]);
        }
        release_all();
    });
}

/// Pins: a refused scoring thread is not asked for again for five seconds, and the job is
/// scored once it is.
#[test]
fn a_refused_baseline_run_waits_five_seconds() {
    let t = Instant::now();
    let millis = Duration::from_millis;
    assert!(may_start(None, t));
    assert!(!may_start(Some(t), t));
    assert!(!may_start(Some(t), t + millis(4_999)));
    assert!(may_start(Some(t), t + millis(5_000)));

    let mut hub = hub();
    let design = brilliant(-41.0);
    let start = hub.started;
    let epoch = install_baseline(DesignSnapshot {
        design: design.clone(),
        solved: None,
        label: "Start".to_owned(),
        origin: SnapshotOrigin::Taken,
    });
    hub.baseline_installed(epoch, Origin::Opened, Some(1), &design, start);
    let masts = design.solve().expect("every tier is pinned");
    hub.feed(&Arc::new(design.clone()), &masts, 1, start);

    let at = start + Duration::from_secs(1);
    let fault = crate::harness_support::refuse_next_thread("baseline-deltas");
    hub.advance(at, 1, false);
    hub.start_next(at);
    assert!(fault.reached());
    assert!(hub.run.is_none());
    assert_eq!(hub.refused_at, Some(at));

    let early = crate::harness_support::refuse_next_thread("baseline-deltas");
    hub.start_next(at + millis(4_999));
    assert!(hub.run.is_none());
    assert_eq!(hub.refused_at, Some(at));
    assert!(!early.reached(), "no start was tried");
    drop(early);

    assert_eq!(
        run_due(&mut hub, at + millis(5_000), 1),
        Some(Side::Baseline)
    );
    assert!(hub.book.baseline_figures().is_some(), "the figures are filed");
    assert_eq!(hub.refused_at, None);
}

/// Pins: a stopped run files nothing, a scored one its figures.
#[test]
fn the_end_of_a_run_becomes_its_part() {
    let ended = |part: Part| Scored {
        part,
        profiles: None,
    };
    assert!(scored_part("k".to_owned(), ended(Part::Cancelled)).is_none());
    let filed = scored_part("k".to_owned(), ended(Part::Scored(None))).expect("filed");
    assert_eq!(filed.key, "k");
    assert!(filed.metrics.is_none());
    assert!(filed.tilt_profiles.is_none());
}

/// A hub that holds an opened Baseline and the design fed at its start.
fn opened_hub(design: &Design) -> Hub {
    let mut hub = hub();
    let epoch = install_baseline(DesignSnapshot {
        design: design.clone(),
        solved: None,
        label: "Held".to_owned(),
        origin: SnapshotOrigin::Taken,
    });
    let start = hub.started;
    hub.baseline_installed(epoch, Origin::Opened, None, design, start);
    let masts = design.solve().expect("every tier is pinned");
    hub.feed(&Arc::new(design.clone()), &masts, 1, start);
    hub
}

/// Starts the job that is due at `at` on a thread that runs `work`, and files its end.
fn end_due(
    hub: &mut Hub,
    at: Instant,
    work: impl FnOnce(&JobControl) -> Scored + Send + 'static,
) -> Side {
    hub.advance(at, 1, false);
    let now_ms = hub.ms(at);
    let job = hub.book.next_job(now_ms).expect("a job is due");
    let handle = PolledJob::start("baseline-deltas", 1, work).expect("the thread starts");
    hub.run = Some(Run {
        job,
        handle,
        key: "key".to_owned(),
        ticket: None,
    });
    hub.run.as_mut().expect("just stored").handle.wait();
    hub.poll_run(at);
    job.side
}

/// Runs the job that is due and lets it die.
fn die(hub: &mut Hub, at: Instant) -> Side {
    end_due(hub, at, |_: &JobControl| -> Scored { panic!("degenerate") })
}

/// Fails when a scoring that dies is started again at the next look, or a stopped one is not.
#[test]
fn a_scoring_that_dies_starts_no_second_thread() {
    let design = brilliant(-41.0);
    let mut hub = opened_hub(&design);
    let at = hub.started + Duration::from_secs(1);
    assert_eq!(die(&mut hub, at), Side::Baseline);
    assert_eq!(die(&mut hub, at), Side::Design);
    for millis in [100, 1_000, 60_000] {
        let later = at + Duration::from_millis(millis);
        hub.advance(later, 1, false);
        hub.start_next(later);
        assert!(hub.run.is_none(), "after {millis} ms");
    }
    assert_eq!(hub.view(at, true).note, DESIGN_NOT_SCORED);

    let mut stopped = opened_hub(&design);
    let at = stopped.started + Duration::from_secs(1);
    let side = end_due(&mut stopped, at, |_: &JobControl| Scored {
        part: Part::Cancelled,
        profiles: None,
    });
    assert_eq!(side, Side::Baseline);
    stopped.start_next(at);
    assert_eq!(
        stopped.run.as_ref().map(|run| run.job.side),
        Some(Side::Baseline)
    );
}

/// A tick reaches a free hub and skips a borrowed one; `attach` registers a sink that ticks
/// once while it registers, with the hub free.
#[test]
fn a_free_hub_looks_and_a_borrowed_one_skips() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ticks = || HUB.with(|hub: &Hub| hub.ticks);
        let start = ticks();
        tick_now();
        assert_eq!(ticks(), start + 1);
        HUB.with_mut(|_| tick_now());
        assert_eq!(ticks(), start + 1);
        let w = TestWindow::on(brilliant(-41.0));
        attach(&w.ui, &w.state, &w.render_ctx);
        assert_eq!(ticks(), start + 2);
        crate::gui::window_local::release_all();
    });
}

/// Fails when a term of the decision to look is dropped.
#[test]
fn a_look_is_needed_only_when_something_differs() {
    let same = Outside {
        epoch: 1,
        present: true,
        generation: 1,
        solving: false,
        held_up: false,
        window_deg: 90,
        custom: Some(1),
        library: None,
    };
    let looked = || {
        let mut hub = hub();
        hub.outside = Some(same.clone());
        hub.due = Some(5000);
        hub
    };
    let mut hub = looked();
    assert!(!hub.needs_look(4999, &same));
    assert!(hub.needs_look(5000, &same));
    hub.due = None;
    assert!(!hub.needs_look(1_000_000, &same));

    let mut told = looked();
    told.changed = true;
    assert!(told.needs_look(0, &same));
    let mut pending = looked();
    pending.optics_pending = true;
    assert!(pending.needs_look(0, &same));
    let mut never = looked();
    never.outside = None;
    assert!(never.needs_look(0, &same));

    let db = pleochroma_vault::db::sqlite::Database::new(Some(":memory:")).expect("a library");
    let library = Catalogue::new(&Arc::new(Mutex::new(db))).held_revision();
    assert!(library.is_some());
    let others = [
        Outside { epoch: 2, ..same.clone() },
        Outside { present: false, ..same.clone() },
        Outside { generation: 2, ..same.clone() },
        Outside { solving: true, ..same.clone() },
        Outside { held_up: true, ..same.clone() },
        Outside { window_deg: 30, ..same.clone() },
        Outside { custom: None, ..same.clone() },
        Outside { library, ..same.clone() },
    ];
    for (row, other) in others.iter().enumerate() {
        assert!(looked().needs_look(0, other), "row {row}");
    }

    // A run in flight is only polled; its end is something to look at.
    let mut hub = looked();
    let at = hub.started;
    let (release, held) = std::sync::mpsc::channel::<()>();
    let handle = PolledJob::start("baseline-deltas", 1, move |_: &JobControl| {
        let _ = held.recv();
        Scored {
            part: Part::Scored(None),
            profiles: None,
        }
    })
    .expect("the thread starts");
    hub.run = Some(Run {
        job: ScoreJob {
            side: Side::Design,
            generation: 1,
            tilt: false,
            material_revision: 0,
        },
        handle,
        key: "key".to_owned(),
        ticket: None,
    });
    hub.poll_run(at);
    assert!(!hub.needs_look(0, &same));
    assert!(hub.run.is_some(), "still running");
    release.send(()).expect("the work waits");
    hub.run.as_mut().expect("in flight").handle.wait();
    hub.poll_run(at);
    assert!(hub.needs_look(0, &same));
}

/// Fails when an idle window resolves a material, builds a view or looks at all.
#[test]
fn an_idle_hub_does_no_work() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let w = TestWindow::on(brilliant(-41.0));
        attach(&w.ui, &w.state, &w.render_ctx);
        install(Origin::Opened, &w.state.borrow());
        let installed = Instant::now();
        let (design, generation) = {
            let state = w.state.borrow();
            (Arc::new(state.design.clone()), state.current_generation())
        };
        let masts = design.solve().expect("every tier is pinned");
        let at = installed + Duration::from_secs(1);
        let tick = |at: Instant| HUB.with_mut(|hub| hub.tick(at));
        let wait = || {
            HUB.with_mut(|hub| hub.run.as_mut().expect("a job runs").handle.wait());
        };
        let counts = || HUB.with(|hub: &Hub| (hub.looks, hub.materials_resolved));

        HUB.with_mut(|hub| hub.feed(&design, &masts, generation, installed));
        tick(at);
        for _ in 0..2 {
            wait();
            tick(at);
        }
        tick(at);
        let idle = counts();
        for step in 0..50 {
            tick(at + Duration::from_millis(100 * step));
        }
        assert_eq!(counts(), idle, "nothing happened");

        RenderContext::lock(&w.render_ctx).custom_materials = Arc::new(Vec::new());
        let changed_at = at + Duration::from_secs(5);
        tick(changed_at);
        assert_eq!(counts(), (idle.0 + 1, idle.1 + 1), "a new material list");

        HUB.with_mut(|hub| hub.feed(&design, &masts, generation, changed_at));
        tick(changed_at);
        assert_eq!(counts(), (idle.0 + 2, idle.1 + 2), "a feed");

        // The fed design is scored, so that only the age of the Baseline is left to wait for.
        let scoring = changed_at + Duration::from_secs(1);
        tick(scoring);
        wait();
        tick(scoring);
        tick(scoring);
        let settled = counts();
        assert_eq!(settled.1, idle.1 + 2);
        tick(installed + Duration::from_secs(59));
        assert_eq!(counts(), settled, "the age reads the same");
        tick(installed + Duration::from_secs(60));
        let aged = (settled.0 + 1, settled.1);
        assert_eq!(counts(), aged, "the age of the Baseline");

        for _ in 0..10 {
            let _ = design_figures(generation);
        }
        assert_eq!(counts(), aged);

        // While the editor state is borrowed the tick stores nothing: the next one looks.
        HUB.with_mut(|hub| hub.feed(&design, &masts, generation, changed_at));
        let held = w.state.borrow_mut();
        tick(installed + Duration::from_secs(61));
        assert_eq!(counts().0, aged.0);
        drop(held);
        tick(installed + Duration::from_secs(61));
        assert_eq!(counts().0, aged.0 + 1);
        crate::gui::window_local::release_all();
    });
}

/// Fails when the material is resolved although nothing it comes from can have changed, or is
/// not resolved although something did.
#[test]
fn the_material_is_resolved_only_when_it_can_have_changed() {
    let mut hub = hub();
    let design = brilliant(-41.0);
    let masts = design.solve().expect("every tier is pinned");
    let start = hub.started;
    let ctx = Arc::clone(hub.render_ctx.as_ref().expect("the hub has a context"));
    let read = |hub: &mut Hub| {
        hub.refresh_optics();
        (hub.materials_resolved, hub.optics_pending)
    };
    assert_eq!(read(&mut hub), (0, false), "nothing fed");
    hub.feed(&Arc::new(design.clone()), &masts, 1, start);
    assert_eq!(read(&mut hub), (1, false));
    assert_eq!(read(&mut hub), (1, false), "unchanged");

    let held = ctx.lock().expect("the context is free");
    hub.feed(&Arc::new(design.clone()), &masts, 2, start);
    assert_eq!(read(&mut hub), (1, true), "busy");
    drop(held);
    assert_eq!(read(&mut hub), (2, false));

    hub.catalogue = Catalogue::default();
    hub.optics_seen = None;
    assert_eq!(hub.catalogue.held_revision(), None);
    assert_eq!(read(&mut hub), (3, false));

    let poison = Arc::clone(&ctx);
    let died = std::thread::spawn(move || {
        let _held = poison.lock().expect("the context is free");
        panic!("poisons the context");
    })
    .join();
    assert!(died.is_err());
    hub.feed(&Arc::new(design), &masts, 3, start);
    assert_eq!(read(&mut hub), (4, false), "a poisoned context is read through");
}

/// Pins: the strip is at rest without a view and with one that is not busy, and not while it
/// is busy or borrowed.
#[test]
fn the_baseline_is_at_rest_when_no_figures_are_worked_out() {
    HUB.set(Hub::default());
    assert!(at_rest());
    let mut view = View::default();
    view.status.busy = true;
    HUB.with_mut(|hub| hub.last_view = Some(view));
    assert!(!at_rest());
    HUB.with_mut(|hub| {
        if let Some(view) = hub.last_view.as_mut() {
            view.status.busy = false;
        }
    });
    assert!(at_rest());
    assert!(!HUB.with_mut(|_| at_rest()));
    HUB.set(Hub::default());
    assert!(at_rest());
}

/// The label names how the Baseline came to be and its age; Set as Baseline on the scored design
/// publishes its figures at once; the sentence of a tilt request on an unsolved design goes
/// after six seconds. It fails when two origin words are swapped, when a matching Set waits for
/// a new score, or when the sentence stays.
#[test]
fn the_label_the_taken_over_figures_and_the_sentence_follow_the_clock() {
    let mut hub = hub();
    let design = brilliant(-41.0);
    let start = hub.started;
    let after = |millis: u64| start + Duration::from_millis(millis);
    let masts = design.solve().expect("every tier is pinned");
    let install = |hub: &mut Hub, origin: Origin, at: Instant| {
        let epoch = install_baseline(DesignSnapshot {
            design: design.clone(),
            solved: Some(masts.clone()),
            label: "Held".to_owned(),
            origin: SnapshotOrigin::Taken,
        });
        hub.baseline_installed(epoch, origin, None, &design, at);
    };

    install(&mut hub, Origin::Opened, after(0));
    assert_eq!(hub.view(after(0), true).label, "Baseline: opened just now");
    assert_eq!(
        hub.view(after(240_000), true).label,
        "Baseline: opened 4 min ago"
    );
    install(&mut hub, Origin::Retarget, after(240_000));
    assert_eq!(
        hub.view(after(240_000), true).label,
        "Baseline: after Retarget just now"
    );
    install(&mut hub, Origin::Optimize, after(240_000));
    assert_eq!(
        hub.view(after(240_000), true).label,
        "Baseline: after Optimize just now"
    );

    hub.feed(&Arc::new(design.clone()), &masts, 1, after(240_000));
    assert_eq!(run_due(&mut hub, after(241_000), 1), Some(Side::Baseline));
    assert_eq!(run_due(&mut hub, after(241_000), 1), Some(Side::Design));
    install(&mut hub, Origin::Set, after(242_000));
    let view = hub.view(after(242_000), true);
    assert_eq!(view.label, "Baseline: set just now");
    assert_ne!(view.cells.len(), 0, "shown without another job");
    assert!(
        view.cells
            .iter()
            .all(|cell| cell.tone == 0 && !cell.delta.is_empty()),
        "compared, and nothing changed"
    );
    assert_eq!(run_due(&mut hub, after(243_000), 1), None);

    // The design moves on without a solve, and a tilt measurement is asked for.
    hub.toggle_tilt();
    hub.advance(after(300_000), 2, false);
    hub.advance(after(301_000), 2, false);
    let sentence = "Solve the design first, then measure the tilt.";
    assert_eq!(hub.view(after(301_000), true).note, sentence);
    assert_eq!(hub.view(after(306_999), true).note, sentence);
    assert_ne!(hub.view(after(307_000), true).note, sentence);
}
