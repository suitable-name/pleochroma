//! Each surface has its own session, solve worker and kept camera.

mod door;

use super::{
    super::{
        LiveSession, SurfaceHandle, close_embedded_session, close_window, drop_embedded,
        on_session_built, refuse_solves, seed_pose, set_main_window, solve::Solver,
        solving_status, submit_solve, take_retained_pose, with_live_on, with_session,
    },
    *,
};
use crate::{
    CompareModel,
    gui::{optics::draft_session::DraftSession, preferences::apply_high_contrast},
};

const WAIT: Duration = Duration::from_secs(60);

fn pane_live() -> NewLive {
    NewLive {
        surface: Surface::Embedded,
        ..new_live()
    }
}

/// The session ids of the window and of the pane.
fn live_ids() -> [Option<u64>; 2] {
    COMPARE.with(|host| {
        Surface::ALL.map(|surface| host.place(surface).live.as_ref().map(|live| live.id))
    })
}

#[test]
fn a_comparison_in_the_main_window_leaves_the_popped_out_one_alone() {
    on_ui_thread(|| {
        let bench = bench(proposal(0));
        let (first, none) = replace_live(new_live());
        assert!(none.is_none());
        let (pane, none) = replace_live(pane_live());
        assert!(none.is_none(), "the pane replaces nothing of the window");
        let (second, replaced) = replace_live(new_live());
        assert_eq!(replaced.map(|live| live.id), Some(first));

        assert!(matches!(
            with_session(pane, |live| live.id),
            Some((SurfaceHandle::Embedded(_), id)) if id == pane
        ));
        assert!(matches!(
            with_session(second, |live| live.id),
            Some((SurfaceHandle::Window(_), id)) if id == second
        ));
        assert!(with_session(first, |_| ()).is_none());

        let popped = bench.window.global::<CompareModel>();
        popped.set_is_open(true);
        close_embedded_session();
        assert_eq!(live_ids(), [Some(second), None]);
        assert!(popped.get_is_open());
        close_window(true);
        assert_eq!(live_ids(), [None, None]);
        release_all();
    });
}

#[test]
fn a_session_of_a_surface_without_a_window_is_not_found() {
    let (id, _) = replace_live(new_live());
    assert!(with_session(id, |_| ()).is_none());
    release_all();
}

/// A solve worker whose odd jobs wait for the gate; it tells what it picked up and built.
struct Gated {
    worker: LatestWorker<SolveJob>,
    picked: mpsc::Receiver<u64>,
    built: mpsc::Receiver<(u64, Option<String>)>,
    gate: mpsc::Sender<()>,
}

fn gated_worker() -> Gated {
    let (picked_tx, picked) = mpsc::channel();
    let (built_tx, built) = mpsc::channel();
    let (gate, gate_rx) = mpsc::channel::<()>();
    let worker = LatestWorker::new(
        "compare-solve",
        |job: &SolveJob| job.id,
        move |job: SolveJob, turn| {
            let id = job.id;
            let _ = picked_tx.send(id);
            if id % 2 == 1 {
                let _ = gate_rx.recv();
            }
            let label = build_job(job, &|| turn.superseded())
                .map(|(session, _)| session.after.expect("an after side").label.clone());
            let _ = built_tx.send((id, label));
        },
        |_, _| {},
    );
    Gated {
        worker,
        picked,
        built,
        gate,
    }
}

#[test]
fn a_newer_solve_cancels_only_its_own_surface() {
    let label = |number: u64| (number, Some(format!("proposal {number}")));
    let window = gated_worker();
    let pane = gated_worker();

    assert!(window.worker.submit(job(1)).is_ok());
    assert_eq!(window.picked.recv_timeout(WAIT), Ok(1));
    assert!(pane.worker.submit(job(2)).is_ok());
    assert_eq!(pane.picked.recv_timeout(WAIT), Ok(2));
    assert_eq!(pane.built.recv_timeout(WAIT), Ok(label(2)));
    window.gate.send(()).expect("the first job waits");
    assert_eq!(window.built.recv_timeout(WAIT), Ok(label(1)));

    assert!(window.worker.submit(job(3)).is_ok());
    assert_eq!(window.picked.recv_timeout(WAIT), Ok(3));
    assert!(window.worker.submit(job(4)).is_ok());
    window.gate.send(()).expect("the third job waits");
    assert_eq!(window.built.recv_timeout(WAIT), Ok((3, None)));
    assert_eq!(window.built.recv_timeout(WAIT), Ok(label(4)));

    let Gated {
        worker,
        picked,
        built,
        gate,
    } = pane;
    COMPARE.with_mut(|host| host.place_mut(Surface::Embedded).solver = Solver(worker));
    replace_live(pane_live());
    assert!(submit_solve(Surface::Embedded, job(5)).is_ok());
    assert_eq!(picked.recv_timeout(WAIT), Ok(5));
    drop_embedded("");
    gate.send(()).expect("the fifth job waits");
    assert_eq!(built.recv_timeout(WAIT), Ok((5, None)));
    release_all();
}

#[test]
fn a_refused_solve_is_handed_back_on_both_surfaces() {
    refuse_solves();
    for surface in Surface::ALL {
        assert!(submit_solve(surface, job(1)).is_err(), "{surface:?}");
    }
    release_all();
}

/// The view generation, pose, renderer and held drag of the ready session on `surface`.
fn view_state(surface: Surface) -> (u64, CameraPose, Renderer, bool) {
    let read = with_live_on(surface, |live| {
        let ready = live.ready.as_ref().expect("the session is solved");
        (
            ready.frames.generation(),
            ready.session.pose,
            live.renderer,
            live.drag_held,
        )
    });
    read.expect("a live session").1
}

#[test]
fn a_view_change_draws_only_its_own_surface() {
    on_ui_thread(|| {
        let bench = bench(proposal(0));
        let snapshot = CompareOrigin::Snapshot;
        show(Surface::Window, snapshot, KeepGuard::ViewOnly, job(1));
        let optimize = CompareOrigin::Optimize;
        show(Surface::Embedded, optimize, KeepGuard::ViewOnly, job(2));
        let popped_before = view_state(Surface::Window);
        let pane_before = view_state(Surface::Embedded);
        let pane = bench.ui.global::<CompareModel>();
        let popped = bench.window.global::<CompareModel>();
        let pane_status = pane.get_status();

        popped.invoke_orbit(40.0, 10.0);
        popped.invoke_zoom(20.0);
        popped.set_renderer_index(1);
        popped.invoke_renderer_changed(1);
        popped.set_mode_index(2);
        popped.invoke_mode_changed();
        popped.invoke_drag_begin();

        let popped_after = view_state(Surface::Window);
        assert_eq!(popped_after.0, popped_before.0 + 4);
        assert_ne!(popped_after.1, popped_before.1);
        assert_eq!(popped_after.2, Renderer::Traced);
        assert!(popped_after.3);
        assert_eq!(view_state(Surface::Embedded), pane_before);
        assert_eq!(pane.get_status(), pane_status);

        for (switches, high_contrast) in [(1, true), (2, false)] {
            apply_high_contrast(high_contrast);
            assert_eq!(view_state(Surface::Window).0, popped_after.0 + switches);
            assert_eq!(view_state(Surface::Embedded).0, pane_before.0 + switches);
        }
        release_all();
    });
}

#[test]
fn each_surface_keeps_its_own_camera() {
    let pose = |yaw| CameraPose {
        roll: 0.0,
        yaw,
        pitch: 0.0,
        distance: 2.0,
        pan: [0.0, 0.0],
    };
    let (window, _) = replace_live(new_live());
    let (pane, _) = replace_live(pane_live());
    seed_pose(pane, pose(1.0));
    seed_pose(window, pose(2.0));
    drop_embedded("x");
    assert_eq!(take_retained_pose(Surface::Window), None);
    assert_eq!(take_retained_pose(Surface::Embedded), Some(pose(1.0)));
    assert_eq!(take_retained_pose(Surface::Embedded), None);
    let (_, old) = replace_live(new_live());
    assert_eq!(old.as_ref().and_then(LiveSession::pose), Some(pose(2.0)));
    release_all();
}

#[test]
fn a_late_answer_finds_its_session_or_nothing() {
    on_ui_thread(|| {
        let bench = bench(proposal(0));
        let (window, _) = replace_live(NewLive {
            renderer: Renderer::Solid,
            ..new_live()
        });
        let (pane, _) = replace_live(pane_live());
        let popped = bench.window.global::<CompareModel>();
        let main = bench.ui.global::<CompareModel>();
        popped.set_status(solving_status(Renderer::Solid).into());
        let build = |id| {
            let (session, metrics) = build_job(job(1), &|| false).expect("the job builds");
            on_session_built(id, session, metrics);
        };

        let stopped = comparison_failed_text(SolveFailure::Stopped, CompareOrigin::Snapshot);
        assert!(on_session_failed(pane, SolveFailure::Stopped));
        assert_eq!(popped.get_status(), "Solving both sides...");
        build(window);
        assert_eq!(popped.get_status(), "Solid View");
        assert_eq!(main.get_status(), stopped.as_str());

        let unknown = pane + 1000;
        build(window);
        build(unknown);
        assert!(!on_session_failed(unknown, SolveFailure::NotStarted));
        assert_eq!(popped.get_status(), "Solid View");
        assert_eq!(main.get_status(), stopped.as_str());
        release_all();
    });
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

/// A ready session of `renderer` on `surface`, or one that still solves; its workers do nothing.
fn open_live(surface: Surface, renderer: Renderer, solved: bool) {
    let (_, _) = replace_live(NewLive {
        surface,
        renderer,
        size_px: (32, 32),
        ..new_live()
    });
    if !solved {
        return;
    }
    let session = ReadySession {
        solid: quiet_worker(),
        traced: quiet_worker(),
        traced_progress: TracedProgress::Done,
        ..ready(job(1))
    };
    let done = with_live_on(surface, |live| live.ready = Some(session));
    assert!(done.is_some(), "the session is on its surface");
}

/// The view generation and the traced progress of the ready session on `surface`.
fn view_of(surface: Surface) -> Option<(u64, TracedProgress)> {
    with_live_on(surface, |live| {
        live.ready
            .as_ref()
            .map(|ready| (ready.frames.generation(), ready.traced_progress))
    })
    .and_then(|(_, view)| view)
}

/// The tray is fixed when the trace is asked for.
#[test]
fn a_trace_request_carries_the_backdrop_it_was_asked_with() {
    let (_, _) = replace_live(new_live());
    let mut live = COMPARE
        .with_mut(|host| host.place_mut(Surface::Window).live.take())
        .expect("the session is live");
    let (asked_tx, asked_rx) = mpsc::channel();
    let mut solved = ready(job(1));
    let generation = solved.frames.generation();
    solved.traced = LatestWorker::new(
        "test-compare-backdrop",
        |request: &ViewRequest| request.generation,
        move |request: ViewRequest, _| {
            let _ = asked_tx.send((request.generation, request.backdrop));
        },
        |_, _| {},
    );
    live.size_px = (32, 32);
    live.ready = Some(solved);
    for backdrop in [Backdrop::Black, Backdrop::White] {
        assert_eq!(trace_if_due(&mut live, backdrop), TraceDue::Submitted);
        assert_eq!(asked_rx.recv_timeout(WAIT), Ok((generation, backdrop)));
    }
    drop(live);
    release_all();
}

/// A pick of the backdrop starts a new view for a comparison that shows traced pictures, and
/// does nothing else.
#[test]
fn a_new_backdrop_draws_only_a_traced_comparison_again() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        set_main_window(&ui);
        let window = CompareWindow::new().expect("the compare window builds");
        store_window(&window);
        let pick = || {
            crate::gui::batch::preview::redraw_on_new_backdrop(&DraftSession::default());
        };
        // No session at all.
        pick();
        for (renderer, solved, drawn_again) in [
            (Renderer::Traced, false, false),
            (Renderer::Solid, true, false),
            (Renderer::Traced, true, true),
            (Renderer::Ray, true, true),
        ] {
            release_all();
            set_main_window(&ui);
            store_window(&window);
            open_live(Surface::Embedded, renderer, solved);
            let before = view_of(Surface::Embedded);
            pick();
            let after = view_of(Surface::Embedded);
            if drawn_again {
                let (old, _) = before.expect("ready");
                assert_eq!(
                    after,
                    Some((old + 1, TracedProgress::Waiting)),
                    "{renderer:?}"
                );
            } else {
                assert_eq!(after, before, "{renderer:?} {solved}");
            }
        }
        // Both places live: each for itself.
        for embedded in [Renderer::Solid, Renderer::Traced] {
            release_all();
            set_main_window(&ui);
            store_window(&window);
            open_live(Surface::Window, Renderer::Traced, true);
            open_live(Surface::Embedded, embedded, true);
            let shown = view_of(Surface::Window).expect("ready");
            let pane = view_of(Surface::Embedded).expect("ready");
            pick();
            assert_eq!(
                view_of(Surface::Window),
                Some((shown.0 + 1, TracedProgress::Waiting))
            );
            let expected = if embedded.is_traced() {
                (pane.0 + 1, TracedProgress::Waiting)
            } else {
                pane
            };
            assert_eq!(view_of(Surface::Embedded), Some(expected), "{embedded:?}");
        }
        release_all();
    });
}
