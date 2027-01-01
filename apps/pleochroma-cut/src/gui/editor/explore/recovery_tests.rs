//! Tests of what a run leaves behind: a late tick after the run ended and a detail page whose
//! wide trace was lost.

use super::{
    run::Tick,
    state::{
        About, Asks, DetailCache, MapPair, Next, Origin, PanelState, PendingRun,
        RUN_REPLACED_TEXT, Status, next_run, with_panel,
    },
};
use crate::gui::{background::CancelOnDrop, window_local};
use pleochroma::{color::metrics::TiltWindow, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    Design, PreformSpec,
    explore::{ExploreProgress, ExploreStage},
};
use pleochroma_editor::{
    EditorSession, HistoryDesignId,
    explore_view::{FormValues, RunProgress, Switches, form_from_values},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// A run of epoch `4` in flight.
fn panel_in_flight() -> PanelState {
    let form = form_from_values(&FormValues {
        size: 0,
        tilt_rating: 0,
        switches: Switches::ALL_ON,
        block: 0,
        max_paths: 8,
        seeds_text: String::new(),
        refine_text: String::new(),
        steps_text: String::new(),
        seed_text: String::new(),
    })
    .expect("an empty run card reads");
    let pending = PendingRun {
        design: Arc::new(Design::fresh(
            PreformSpec::block(2.0, 1.0, 2.0),
            96,
            4,
            1.62,
        )),
        gem: Arc::new(GemMaterial::diamond()),
        specific_gravity: None,
        config: form.config(),
        options: form.options(),
        size_label: form.size.label(),
        origin: Origin::of(&pleochroma_editor::EditorSession::fresh()),
        from_title: String::new(),
        first_level: true,
        further_from: None,
    };
    PanelState {
        epoch: 4,
        pending: Some(pending),
        ..PanelState::default()
    }
}

/// A tick that counted `done` of 10.
fn tick(done: usize, gave_up: bool) -> Tick {
    Tick {
        progress: RunProgress {
            done,
            total: 10,
            ..RunProgress::default()
        },
        base: None,
        gave_up,
    }
}

/// Fails when a tick queued before the run ended (or of another
/// run) still changes the panel: the progress would move and the server would read as failed.
#[test]
fn a_late_tick_after_the_run_ended_changes_nothing() {
    let mut panel = panel_in_flight();
    let mut counted = |epoch, done, gave_up| {
        panel
            .apply_tick(epoch, tick(done, gave_up))
            .map(|(fraction, _)| fraction)
    };
    assert_eq!(counted(4, 5, false), Some(0.5));
    assert_eq!(counted(3, 7, true), None, "another run's tick");
    // The run ended: `on_done` took the pending run.
    panel.pending = None;
    let after = panel
        .apply_tick(4, tick(9, true))
        .map(|(fraction, _)| fraction);
    assert_eq!(after, None, "after completion");
    assert_eq!(panel.progress.done, 5);
    assert!(!panel.server.fell_back);
}

/// The bar follows the stage-local count of the shared progress: it moves forward within a
/// stage (a late smaller count does not pull it back) and starts again in a new stage.
#[test]
fn the_bar_shows_the_shared_progress_of_the_current_stage() {
    let mut panel = panel_in_flight();
    let mut progress = RunProgress::default();
    let mut shown = Vec::new();
    for (stage, done, total) in [
        (ExploreStage::Trying, 1, 4),
        (ExploreStage::Trying, 3, 4),
        (ExploreStage::Trying, 2, 4),
        (ExploreStage::Refining, 1, 5),
    ] {
        progress.apply(ExploreProgress {
            stage,
            family: None,
            done,
            total,
            step: 1,
            steps: 1,
        });
        let tick = Tick {
            progress,
            base: None,
            gave_up: false,
        };
        shown.push(panel.apply_tick(4, tick).map(|(fraction, _)| fraction));
    }
    assert_eq!(shown, [Some(0.25), Some(0.75), Some(0.75), Some(0.2)]);
    assert_eq!(panel.progress.stage, Some(ExploreStage::Refining));
}

/// Gives the panel a run in flight and hands back its flag.
fn run_in_flight() -> Arc<AtomicBool> {
    let cancel = CancelOnDrop::new();
    let run = cancel.shared();
    with_panel(|panel| panel.cancel = Some(cancel));
    run
}

fn raised(flag: &Arc<AtomicBool>) -> bool {
    flag.load(Ordering::Relaxed)
}

/// The run stops when its holder goes. The pictures' own test is beside them; the page's
/// worker stops with the panel that holds it.
#[test]
fn a_dropped_panel_stops_its_work() {
    let run = run_in_flight();
    assert!(!raised(&run));
    window_local::release_all();
    assert!(raised(&run));

    let run = run_in_flight();
    with_panel(PanelState::drop_result);
    assert!(!raised(&run));
    with_panel(|panel| panel.cancel = None);
    assert!(raised(&run));
    window_local::release_all();
}

/// A page the cutter steps away from gives back the marks of what its job had not delivered,
/// and a part that arrives late is kept.
#[test]
fn stepping_on_gives_back_what_was_not_delivered() {
    let all = Asks::none()
        .with(Asks::PATH)
        .with(Asks::PATH_WIDE)
        .with(Asks::BASE_MAPS)
        .with(Asks::BASE_WIDE);
    let path_wide = Asks::none().with(Asks::PATH).with(Asks::PATH_WIDE);
    let wides = Asks::none().with(Asks::PATH_WIDE).with(Asks::BASE_WIDE);
    let mut cache = DetailCache::for_run(5);
    let quiet = |cache: &DetailCache| {
        assert!(!cache.wide_lost(1));
        assert_eq!(cache.lost_note(1), "");
    };

    assert_eq!(cache.next(1, true), Next::Ask(all));
    cache.arrived(1, Asks::BASE_MAPS);
    cache.base_maps = Some(MapPair::flat(1));
    assert_eq!(cache.next(2, true), Next::Ask(path_wide.with(Asks::BASE_WIDE)));
    assert_eq!(cache.next(1, true), Next::Ask(path_wide.with(Asks::BASE_WIDE)));
    assert_eq!(cache.next(1, true), Next::Keep);
    quiet(&cache);
    assert_eq!(
        cache.next(1, false),
        Next::Ask(Asks::none().with(Asks::PATH))
    );
    cache.arrived(1, Asks::PATH);
    assert_eq!(cache.next(1, false), Next::Idle);
    assert_eq!(cache.next(1, true), Next::Ask(wides));
    cache.arrived(1, Asks::PATH_WIDE);
    cache.arrived(1, Asks::BASE_WIDE);
    cache.base_wide = Some(Arc::new(TiltWindow {
        max_tilt_deg: 90,
        axes: Vec::new(),
    }));
    assert_eq!(cache.next(1, true), Next::Idle);
    assert_eq!(cache.next(2, true), Next::Ask(path_wide));
    cache.arrived(1, Asks::PATH);
    assert_eq!(cache.next(1, true), Next::Idle);
    assert_eq!(cache.waiting_for(2), Asks::none());
    quiet(&cache);
}

/// The numbers of runs do not start again with a new window.
#[test]
fn a_late_answer_of_an_old_window_matches_nothing() {
    let first = next_run();
    let old = next_run();
    window_local::release_all();
    let new = next_run();
    // Other tests may draw numbers between.
    assert!(first < old && old < new);

    let mut panel = panel_in_flight();
    panel.epoch = new;
    let mut counted = |epoch| {
        panel
            .apply_tick(epoch, tick(5, false))
            .map(|(fraction, job)| (fraction, job.is_none()))
    };
    assert_eq!(counted(old), None);
    assert_eq!(counted(new), Some((0.5, true)));
}

/// A status about the design `id`.
fn about(id: &HistoryDesignId) -> Status {
    Status {
        text: "t".to_owned(),
        about: About::Design(id.clone()),
    }
}

/// A status about the pictures.
fn about_pictures() -> Status {
    Status {
        text: "t".to_owned(),
        about: About::Pictures,
    }
}

/// Changes the angle of tier `tier`. Two changes of different tiers are two undo steps.
fn change(session: &mut EditorSession, tier: usize) {
    let answer = session.nudge_angles(&[tier], 0.5, std::time::Duration::ZERO);
    assert!(matches!(answer, Ok(Some(_))), "the nudge was refused");
}

/// A document whose design has the tiers of the standard round brilliant.
fn brilliant_session() -> EditorSession {
    let mut design = EditorSession::fresh().design;
    design.tiers = pleochroma_cut_core::ConstraintTier::standard_round_brilliant();
    EditorSession::with_history(design, pleochroma_cut_core::History::new())
}

#[test]
fn a_problem_goes_with_the_design_it_is_about() {
    let mut session = brilliant_session();
    change(&mut session, 2);
    let a = session.current_design_id();
    change(&mut session, 3);
    let b = session.current_design_id();
    assert!(matches!(session.undo(), Ok(Some(_))), "nothing was undone");
    let c = session.current_design_id();
    let x = EditorSession::fresh().current_design_id();

    let mut panel = panel_in_flight();
    panel.status = Some(about(&a));
    panel.design_moved_to(&a);
    assert!(panel.status.is_some());
    panel.design_moved_to(&b);
    assert!(panel.status.is_none());
    panel.status = Some(about(&a));
    panel.design_moved_to(&c);
    assert!(panel.status.is_some(), "undo gave the design back");
    panel.design_moved_to(&x);
    assert!(panel.status.is_none());

    panel.status = Some(about_pictures());
    panel.design_moved_to(&b);
    assert!(panel.status.is_some());
    panel.pictures_replaced();
    assert!(panel.status.is_none());
    panel.status = Some(about_pictures());
    panel.drop_result();
    assert!(panel.status.is_none());

    panel.status = Some(about(&a));
    panel.pictures_replaced();
    assert!(panel.status.is_some());

    panel.status = None;
    panel.design_moved_to(&a);
    panel.pictures_replaced();
    assert!(panel.status.is_none());
}

#[test]
fn a_replaced_run_is_told_under_the_new_design_until_its_first_change() {
    let mut panel = panel_in_flight();
    let mut other = brilliant_session();
    panel.discard_replaced_run(&Origin::of(&other));
    assert_eq!(panel.status_text(), RUN_REPLACED_TEXT);
    panel.design_moved_to(&other.current_design_id());
    assert_eq!(panel.status_text(), RUN_REPLACED_TEXT);
    change(&mut other, 2);
    panel.design_moved_to(&other.current_design_id());
    assert!(panel.status.is_none());
    assert_eq!(panel.progress, RunProgress::default());
}

/// Fails when a wide trace that never ran (a refused start or a
/// panic) is not remembered, so the page would keep reading "Measuring..."; the next fill asks
/// again and clears the mark.
#[test]
fn a_lost_wide_trace_is_known_until_it_is_asked_again() {
    let mut cache = DetailCache::for_run(5);
    let asks = cache.plan(3, true);
    assert!(!cache.wide_lost(3), "still being traced");
    assert!(cache.lose(5, 3, asks, "why"));
    assert!(cache.wide_lost(3));
    let again = cache.plan(3, true);
    assert!(!again.is_empty());
    assert!(!cache.wide_lost(3), "asked again, so it is being traced");
}

/// A lost part of a page keeps its sentence until that part is asked for again.
#[test]
fn a_lost_page_names_the_reason_until_it_is_asked_again() {
    let only = |part| Asks::none().with(part);

    let mut cache = DetailCache::for_run(5);
    assert!(cache.lose(5, 3, only(Asks::PATH), "why"));
    assert_eq!(cache.lost_note(3), "why");
    let _ = cache.plan(3, false);
    assert_eq!(cache.lost_note(3), "");

    let mut cache = DetailCache::for_run(5);
    assert!(cache.lose(5, 3, only(Asks::BASE_MAPS), "why"));
    assert_eq!(cache.lost_note(3), "why");
    assert_eq!(cache.lost_note(4), "why");
    assert!(cache.plan(4, false).has(Asks::BASE_MAPS));
    assert_eq!(cache.lost_note(3), "");
    assert_eq!(cache.lost_note(4), "");

    for (run, path, part, kept) in [
        (5, 3, Asks::PATH_WIDE, true),
        (6, 3, Asks::PATH, false),
        (5, 4, Asks::PATH, true),
    ] {
        let mut cache = DetailCache::for_run(5);
        assert_eq!(cache.lose(run, path, only(part), "why"), kept);
        assert_eq!(cache.lost_note(3), "", "run {run}, path {path}");
    }
}
