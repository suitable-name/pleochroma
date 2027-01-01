//! What the status line says about the pictures, the size they are drawn at, and how the two
//! measuring runs end.

use super::{
    super::{
        TRACED_DEBOUNCE, on_session_built, pattern_run::land_pattern, request_frames, set_size,
        slot_size, tilt_run::land_tilt, with_live_on,
    },
    *,
};
use crate::{
    CompareModel,
    gui::{background::Lost, editor::compare::metrics::run_pattern},
};
use pleochroma::color::metrics::AxisProfile;
use pleochroma_editor::compare_view::{
    session::{picture_stopped_text, picture_unavailable_text},
    strip::{PATTERN_RATED, PatternOutcome, TiltOutcome},
};
use slint::platform::WindowEvent;

const NOT_DRAWN: &str = "The pictures could not be drawn: ";
const TRY_AGAIN: &str = " Change the view to try again.";

fn pane_live() -> NewLive {
    NewLive {
        surface: Surface::Embedded,
        ..new_live()
    }
}

/// A worker that takes every request and does nothing with it.
fn quiet_worker() -> LatestWorker<ViewRequest> {
    LatestWorker::new(
        "test-compare-quiet",
        |request: &ViewRequest| request.generation,
        |_, _| {},
        |_, _| {},
    )
}

/// Runs `f` on the pane's live session.
fn pane<T>(f: impl FnOnce(&mut super::super::LiveSession) -> T) -> T {
    with_live_on(Surface::Embedded, f).expect("a live pane").1
}

fn solved(live: &mut super::super::LiveSession) -> &mut ReadySession {
    live.ready.as_mut().expect("the session is solved")
}

fn traced_pair() -> FrameEvent {
    FrameEvent::Traced {
        before: Some(Pixels::new(1, 1)),
        after: Some(Pixels::new(1, 1)),
        spp: [TRACED_SPP; 2],
        refusal: None,
    }
}

fn solid_pair() -> FrameEvent {
    FrameEvent::Solid {
        before: Some(Pixels::new(1, 1)),
        after: Some(Pixels::new(1, 1)),
        overlay: None,
    }
}

/// Shows a traced, solved pane whose workers have no thread.
fn traced_pane() -> u64 {
    let id = show(
        Surface::Embedded,
        CompareOrigin::Optimize,
        KeepGuard::ViewOnly,
        job(1),
    );
    pane(|live| live.renderer = Renderer::Traced);
    id
}

#[test]
fn a_refused_drawing_thread_is_told_and_the_next_view_tries_again() {
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        let model = b.ui.global::<CompareModel>();
        let id = traced_pane();

        // (a) The traced worker is refused.
        let (due, progress, status) = pane(|live| {
            let due = trace_if_due(live, Backdrop::Grey);
            let progress = solved(live).traced_progress;
            (due, progress, current_status(live))
        });
        assert_eq!(due, TraceDue::Refused);
        assert_eq!(progress, TracedProgress::Waiting);
        assert!(status.starts_with(NOT_DRAWN), "{status}");
        assert!(status.ends_with(TRY_AGAIN), "{status}");

        // (b) A new view is refused alike, and the sentence stands alone.
        request_frames(Surface::Embedded, TRACED_DEBOUNCE);
        assert_eq!(model.get_status(), status.as_str());

        // (c) The next view is drawn.
        pane(|live| {
            solved(live).solid = quiet_worker();
            solved(live).traced = quiet_worker();
        });
        request_frames(Surface::Embedded, TRACED_DEBOUNCE);
        let (due, problem, text) = pane(|live| {
            let due = trace_if_due(live, Backdrop::Grey);
            let problem = solved(live).draw_problem.clone();
            (due, problem, current_status(live))
        });
        assert_eq!((due, problem), (TraceDue::Submitted, None));
        assert_eq!(text, "Tracing... 1 of 2");

        // (d) The solid view says it too.
        pane(|live| {
            live.renderer = Renderer::Solid;
            solved(live).solid = LatestWorker::without_thread();
        });
        request_frames(Surface::Embedded, TRACED_DEBOUNCE);
        assert_eq!(model.get_status(), status.as_str());

        // (e) A traced pair that arrives is the picture the cutter chose.
        pane(|live| live.renderer = Renderer::Traced);
        request_frames(Surface::Embedded, TRACED_DEBOUNCE);
        let (due, held, after) = pane(|live| {
            let due = trace_if_due(live, Backdrop::Grey);
            let held = current_status(live);
            let msg = FrameMsg {
                session_id: id,
                generation: solved(live).frames.generation(),
                event: traced_pair(),
            };
            let update = accept_frame(live, msg);
            assert!(update.is_some());
            (due, held, current_status(live))
        });
        assert_eq!(due, TraceDue::Submitted);
        assert_eq!(held, status);
        assert_eq!(after, "Traced (48 spp)");
        release_all();
    });
}

#[test]
fn a_release_after_a_refused_trace_takes_the_sentence_away() {
    on_ui_thread(|| {
        release_all();
        let _b = bench(proposal(0));
        traced_pane();
        let (retraces, due, text) = pane(|live| {
            assert_eq!(trace_if_due(live, Backdrop::Grey), TraceDue::Refused);
            solved(live).traced = quiet_worker();
            let retraces = hold_drag(live, false);
            let due = trace_if_due(live, Backdrop::Grey);
            (retraces, due, current_status(live))
        });
        assert_eq!((retraces, due), (true, TraceDue::Submitted));
        assert_eq!(text, "Tracing... 1 of 2");
        release_all();
    });
}

#[test]
fn a_panic_of_the_current_view_stays_in_the_status() {
    on_ui_thread(|| {
        release_all();
        let _b = bench(proposal(0));
        let id = traced_pane();
        pane(|live| solved(live).frames.bump());
        let report = |session_id, generation, event| {
            pane(|live| {
                let msg = FrameMsg {
                    session_id,
                    generation,
                    event,
                };
                let update = accept_frame(live, msg)?;
                Some((update.images.is_some(), current_status(live)))
            })
        };
        let failed = || FrameEvent::WorkerFailed {
            renderer: Renderer::Traced,
        };
        let text = picture_stopped_text(Renderer::Traced);

        assert_eq!(report(id, 1, failed()), Some((false, "Tracing...".to_owned())));
        assert_eq!(report(id, 2, failed()), Some((false, text.clone())));
        assert_eq!(report(id, 2, solid_pair()), Some((true, text.clone())));

        pane(|live| {
            solved(live).solid = quiet_worker();
            solved(live).traced = quiet_worker();
        });
        request_frames(Surface::Embedded, TRACED_DEBOUNCE);
        assert_ne!(pane(|live| current_status(live)), text);
        assert_eq!(report(id + 1000, 3, failed()), None);
        release_all();
    });
}

#[test]
fn the_status_line_shows_one_trouble_at_a_time() {
    on_ui_thread(|| {
        release_all();
        let _b = bench(proposal(0));
        traced_pane();
        pane(|live| {
            live.failure = Some("F".to_owned());
            let ready = solved(live);
            ready.traced_progress = TracedProgress::Done;
            ready.draw_problem = Some("D".to_owned());
            ready.trace_refusal = Some("R".to_owned());
            assert_eq!(current_status(live), "F");
            live.failure = None;
            assert_eq!(current_status(live), "D");
            solved(live).draw_problem = None;
            assert_eq!(current_status(live), "Traced (48 spp)  \u{b7}  R");
            solved(live).trace_refusal = None;
            assert_eq!(current_status(live), "Traced (48 spp)");
        });
        release_all();
    });
}

/// Four axes with constant curves.
fn profiles() -> Vec<AxisProfile> {
    (0..4)
        .map(|_| AxisProfile {
            brilliance: [50.0; 181],
            windowing: [10.0; 181],
            extinction: [20.0; 181],
            measured: true,
            extras: None,
        })
        .collect()
}

fn finished_tilt() -> TiltOutcome {
    TiltOutcome::Profiles {
        before: profiles(),
        after: profiles(),
    }
}

/// A fresh pane with both measuring runs going: its session id and the two run numbers.
fn measuring_pane() -> (u64, u64, u64) {
    let id = show(
        Surface::Embedded,
        CompareOrigin::Optimize,
        KeepGuard::ViewOnly,
        job(1),
    );
    let (tilt, pattern) = pane(|live| {
        let ready = solved(live);
        let pattern = ready.metrics.begin_pattern(&ready.session);
        let tilt = ready.metrics.begin_tilt(&ready.session);
        (
            tilt.expect("a tilt run").run,
            pattern.expect("a rating").run,
        )
    });
    (id, tilt, pattern)
}

/// Whether the tilt run and the rating of the pane are still going.
fn still_running() -> (bool, bool) {
    pane(|live| {
        let strip = solved(live).metrics.strip(90);
        (strip.tilt_running, strip.pattern_state != PATTERN_RATED)
    })
}

#[test]
fn a_lost_measurement_ends_its_run() {
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        let model = b.ui.global::<CompareModel>();
        let tilt_stopped = "The tilt average stopped after an internal error. Press Tilt Average to try again.";
        let pattern_stopped = "The pattern rating stopped after an internal error. Press Rate the Pattern to try again.";
        let not_started = || Lost::NotStarted("no threads".into());

        let (id, run, _) = measuring_pane();
        land_tilt(id, run, Ok(finished_tilt()));
        assert!(model.get_tilt_done());

        let (id, run, _) = measuring_pane();
        land_tilt(id, run, Err(not_started()));
        assert!(model.get_metric_note().starts_with("The tilt average could not start"));
        assert!(!model.get_tilt_running());

        for lost in [Lost::Panicked, Lost::Closed] {
            let (id, run, _) = measuring_pane();
            land_tilt(id, run, Err(lost));
            assert_eq!(model.get_metric_note(), tilt_stopped);
        }

        let (id, run, _) = measuring_pane();
        land_tilt(id, run - 1, Ok(finished_tilt()));
        assert!(still_running().0);
        land_tilt(id + 1000, run, Ok(finished_tilt()));
        assert!(still_running().0);

        let sides = {
            show(
                Surface::Embedded,
                CompareOrigin::Optimize,
                KeepGuard::ViewOnly,
                job(1),
            );
            let request = pane(|live| {
                let ready = solved(live);
                ready.metrics.begin_pattern(&ready.session)
            });
            match run_pattern(&request.expect("a rating")) {
                PatternOutcome::Rated(sides) => sides,
                PatternOutcome::Stopped => panic!("the rating stopped"),
            }
        };
        let rated = || PatternOutcome::Rated(sides.clone());

        let (id, _, run) = measuring_pane();
        land_pattern(id, run, Ok(rated()));
        assert_eq!(model.get_pattern_state(), PATTERN_RATED);

        let (id, _, run) = measuring_pane();
        land_pattern(id, run, Err(not_started()));
        assert!(
            model
                .get_metric_note()
                .starts_with("The pattern rating could not start")
        );

        for lost in [Lost::Panicked, Lost::Closed] {
            let (id, _, run) = measuring_pane();
            land_pattern(id, run, Err(lost));
            assert_eq!(model.get_metric_note(), pattern_stopped);
        }

        let (id, _, run) = measuring_pane();
        land_pattern(id, run + 1000, Ok(rated()));
        assert!(still_running().1);
        land_pattern(id + 1000, run, Ok(rated()));
        assert!(still_running().1);
        release_all();
    });
}

#[test]
fn an_equal_size_asks_for_no_new_picture() {
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        traced_pane();
        let waiting = || {
            pane(|live| {
                live.size_settling = true;
                live.settle_polls = 2;
            });
        };
        let after = || pane(|live| (live.size_settling, live.settle_polls, live.size_px));

        waiting();
        assert!(!set_size(Surface::Embedded, (32, 32)));
        assert_eq!(after(), (false, 0, (32, 32)));
        waiting();
        assert!(set_size(Surface::Embedded, (40, 32)));
        assert_eq!(after(), (false, 0, (40, 32)));
        assert!(!set_size(Surface::Window, (32, 32)), "no session there");

        let model = b.ui.global::<CompareModel>();
        let scale = b.ui.window().scale_factor();
        let generation = || pane(|live| solved(live).frames.generation());
        let before = generation();
        model.invoke_size_changed(40.0 / scale, 32.0 / scale);
        assert_eq!(generation(), before);
        model.invoke_size_changed(50.0 / scale, 32.0 / scale);
        assert_eq!(generation(), before + 1);
        release_all();
    });
}

#[test]
fn the_solved_pair_takes_the_size_of_its_view() {
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        let model = b.ui.global::<CompareModel>();
        let build = |width, height| {
            let (id, _) = replace_live(pane_live());
            model.set_image_width(width);
            model.set_image_height(height);
            let (session, metrics) = build_job(job(1), &|| false).expect("the job builds");
            on_session_built(id, session, metrics);
            pane(|live| {
                let size = live.size_px;
                (size, solved(live).frames.generation())
            })
        };
        assert_eq!(build(320.0, 200.0), ((320, 200), 1));
        assert_eq!(build(0.0, 0.0), ((0, 0), 0));

        model.set_image_width(320.0);
        model.set_image_height(200.0);
        b.ui.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
        let surface = handle(Surface::Embedded).expect("the pane");
        assert_eq!(slot_size(&surface), (480, 300));
        release_all();
    });
}

#[test]
fn the_failure_names_the_renderer_of_its_request() {
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        let id = traced_pane();
        for renderer in [Renderer::Solid, Renderer::Traced, Renderer::Ray] {
            let status = pane(|live| {
                let msg = FrameMsg {
                    session_id: id,
                    generation: solved(live).frames.generation(),
                    event: FrameEvent::WorkerFailed { renderer },
                };
                assert!(accept_frame(live, msg).is_some());
                current_status(live)
            });
            assert_eq!(status, picture_stopped_text(renderer));
        }
        assert_eq!(
            picture_unavailable_text(Renderer::Traced, "no light."),
            "The Path-Traced picture is unavailable: no light."
        );

        for what in [SolveFailure::Stopped, SolveFailure::NotStarted] {
            let (retarget, _) = replace_live(NewLive {
                origin: CompareOrigin::Retarget,
                ..pane_live()
            });
            let (window, _) = replace_live(new_live());
            assert!(on_session_failed(retarget, what));
            assert!(on_session_failed(window, what));
            let pane_text = b.ui.global::<CompareModel>().get_status();
            let window_text = b.window.global::<CompareModel>().get_status();
            assert!(pane_text.ends_with("Change a setting to try again."), "{pane_text}");
            assert!(
                window_text.ends_with("Open the comparison again to retry."),
                "{window_text}"
            );
        }
        release_all();
    });
}
