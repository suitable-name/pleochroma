//! Tests of the compare host: session ids, the failure status, the solve queue and the worker
//! failure text. The child modules use the helpers below: two surfaces as the app sets them up
//! and sessions that are solved without a thread.

use super::{
    COMPARE, NewLive, ReadySession, SolveJob, Surface, awaits, current_status,
    frames::accept_frame,
    handle, keep_guard, on_session_failed, push_keep_problem, replace_live,
    requests::{TraceDue, hold_drag, trace_if_due},
    solve::build_job,
    store_window,
};
use crate::{
    CompareModel, CompareWindow, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            compare::{
                origins::KeepGuard,
                render::{FrameEvent, FrameMsg, Pixels, ViewRequest},
                session::SideInput,
                wiring::{self, CompareDeps},
            },
            optimize_panel::tests::{fixture, outcome_of},
            state::EditorState,
        },
        latest_worker::LatestWorker,
        solid_preview::preview_state::CameraPose,
        window_local::release_all,
    },
};
use pleochroma::{optics::raytracer::surface::FacetingMachine, render_setup::Backdrop};
use pleochroma_cut_core::{
    ConstraintTier, Design, History, MaterialSelection, ObjectiveComponents, OptimizeOutcome,
    PreformSpec, ScheduleMeta,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{
    EditorSession, ResultBasis,
    compare_view::session::{
        CompareOrigin, FrameBook, KEEP_WAITS, Renderer, SolveFailure, TRACED_SPP, TracedProgress,
        comparison_failed_text, resolve_side_material,
    },
};
use slint::{ComponentHandle, Timer};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError, atomic::AtomicU64, mpsc},
    time::Duration,
};

/// Both surfaces as the app sets them up, over an editor that holds one design.
struct Bench {
    ui: MainWindow,
    window: CompareWindow,
    deps: CompareDeps,
}

/// The main window and the handles alone: the Compare window is not made yet.
fn main_only(design: Design) -> (MainWindow, CompareDeps) {
    let ui = MainWindow::new().expect("the window builds");
    let session = EditorSession::with_history(design, History::new());
    let watch = session.design_watch();
    let deps = CompareDeps {
        ui: ui.as_weak(),
        state: Rc::new(RefCell::new(EditorState::fresh_from_session(session))),
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        watch,
    };
    wiring::setup_entry_callbacks(&ui, &deps);
    (ui, deps)
}

/// Both surfaces, the window's callbacks registered.
fn bench(design: Design) -> Bench {
    let (ui, deps) = main_only(design);
    let window = CompareWindow::new().expect("the compare window builds");
    wiring::register_window_callbacks(&window, &deps);
    store_window(&window);
    Bench { ui, window, deps }
}

/// `job` built, with workers that have no thread, on view generation 1.
fn ready(job: SolveJob) -> ReadySession {
    let (session, metrics) = build_job(job, &|| false).expect("the job builds");
    let mut frames = FrameBook::default();
    let generation = frames.bump();
    ReadySession {
        session,
        frames,
        latest: Arc::new(AtomicU64::new(generation)),
        solid: LatestWorker::without_thread(),
        traced: LatestWorker::without_thread(),
        traced_timer: Timer::default(),
        traced_progress: TracedProgress::Waiting,
        traced_spp: [TRACED_SPP; 2],
        trace_refusal: None,
        draw_problem: None,
        metrics,
    }
}

/// Makes a session the live one of `surface`, solved from `job`, and returns its id.
fn show(surface: Surface, origin: CompareOrigin, guard: KeepGuard, job: SolveJob) -> u64 {
    let (id, _) = replace_live(NewLive {
        surface,
        origin,
        guard,
        renderer: Renderer::Solid,
        size_px: (32, 32),
        reference_index: 0,
        follow: None,
    });
    let solved = ready(SolveJob { origin, ..job });
    COMPARE.with_mut(|host| {
        let live = host.place_mut(surface).live.as_mut();
        live.expect("the session was just made").ready = Some(solved);
    });
    if let Some(shown) = handle(surface) {
        shown.with_model(|model| model.set_is_open(true));
    }
    id
}

/// A design with an Optimize result that may be shown and applied.
fn optimizable() -> (Design, OptimizeOutcome) {
    let (session, _, candidate) = fixture();
    (session.design, outcome_of(&candidate))
}

/// Puts `outcome` into `pending_optimize` as the result for the design `deps.state` holds now.
fn hold_result(deps: &CompareDeps, outcome: OptimizeOutcome) {
    let st = deps.state.borrow();
    let basis = ResultBasis::of(&st.session);
    *st.pending_optimize
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some((outcome, basis));
}

/// The guard of an Optimize result that describes `basis`.
fn keep_target(basis: ResultBasis) -> KeepGuard {
    let components = ObjectiveComponents {
        windowing_pct: 10.0,
        extinction_pct: 10.0,
        tilt_brilliance_pct: 80.0,
    };
    KeepGuard::Optimize {
        outcome: Box::new(OptimizeOutcome {
            provenance: None,
            before: components,
            before_score: 10.0,
            before_yield_loss_pct: 0.0,
            after: components,
            after_score: 9.0,
            after_yield_loss_pct: 0.0,
            evaluations: 1,
            changes: Vec::new(),
            cancelled: false,
            polish_evaluations: 0,
            polish_improvement: 0.0,
        }),
        basis,
    }
}

/// The status line of the live session, `None` without one.
fn live_status() -> Option<String> {
    COMPARE.with(|host| host.popped_out.live.as_ref().map(current_status))
}

/// The round brilliant with a Crown Main angle that names proposal `number`.
fn proposal(number: u64) -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        name: Some("Diamond".to_owned()),
        ..MaterialSelection::default()
    };
    let main = design
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the standard round brilliant has a Crown Main tier");
    main.angle_deg = f64::from(u32::try_from(number).expect("small")).mul_add(0.1, 34.5);
    design
}

fn side_input(design: Design, label: String) -> SideInput {
    let material = resolve_side_material(&design, &[]);
    SideInput {
        physics_color: None,
        machine: FacetingMachine::DEFAULT,
        design,
        label,
        material,
    }
}

fn job(number: u64) -> SolveJob {
    SolveJob {
        id: number,
        sides: (
            Some(side_input(proposal(0), "current".to_owned())),
            Some(side_input(proposal(number), format!("proposal {number}"))),
        ),
        origin: CompareOrigin::Optimize,
        pose: CameraPose {
            roll: 0.0,
            yaw: 0.6,
            pitch: 0.45,
            distance: 2.4,
            pan: [0.0, 0.0],
        },
    }
}

fn new_live() -> NewLive {
    NewLive {
        surface: Surface::Window,
        origin: CompareOrigin::Snapshot,
        guard: KeepGuard::ViewOnly,
        renderer: Renderer::Traced,
        size_px: (0, 0),
        reference_index: 0,
        follow: None,
    }
}

/// Session ids are never reused, also by a host that was recreated: a late frame of the
/// session before a release of the window is not taken by the one after it.
#[test]
fn a_late_frame_of_an_earlier_session_is_refused() {
    let (first, _) = replace_live(new_live());
    release_all();
    let (second, _) = replace_live(new_live());
    assert!(second > first, "a recreated host must not repeat an id");
    let mut live = COMPARE
        .with_mut(|host| host.popped_out.live.take())
        .expect("the session is live");
    // `ready` bumps the view generation once.
    let solved = ready(job(1));
    let generation = solved.frames.generation();
    assert_eq!(generation, 1);
    live.ready = Some(solved);
    let frame = |session_id| FrameMsg {
        session_id,
        generation,
        event: FrameEvent::Solid {
            before: Some(Pixels::new(1, 1)),
            after: Some(Pixels::new(1, 1)),
            overlay: None,
        },
    };
    assert!(accept_frame(&mut live, frame(first)).is_none());
    let update = accept_frame(&mut live, frame(second)).expect("the report is the session's");
    assert!(update.images.is_some());
    release_all();
}

/// A session whose solve never lands is reported only while it is the live one and still
/// solving. The state of the session is read: with no window the answer of the call is
/// `false` for every id.
#[test]
fn a_failed_solve_is_reported_only_for_the_live_session() {
    let failure = || {
        COMPARE.with(|host| {
            let live = host.popped_out.live.as_ref();
            live.and_then(|live| live.failure.clone())
        })
    };
    let (first, _) = replace_live(new_live());
    let (second, _) = replace_live(new_live());
    for (id, case) in [(first, "replaced session"), (second + 1, "unknown session")] {
        on_session_failed(id, SolveFailure::Stopped);
        assert_eq!(
            live_status().as_deref(),
            Some("Solving both sides..."),
            "{case}"
        );
        assert_eq!(failure(), None, "{case}");
    }
    on_session_failed(second, SolveFailure::Stopped);
    assert_eq!(
        live_status().as_deref(),
        Some(
            "The comparison stopped after an internal error. Open the comparison again to retry."
        ),
        "the control: the live session"
    );

    let built = show(
        Surface::Window,
        CompareOrigin::Snapshot,
        KeepGuard::ViewOnly,
        job(1),
    );
    let status = live_status();
    on_session_failed(built, SolveFailure::Stopped);
    assert_eq!(failure(), None, "a built session cannot fail to solve");
    assert_eq!(live_status(), status);
    release_all();
}

/// After a failed solve the apply button does not go on promising an answer.
#[test]
fn a_comparison_that_stopped_says_so_on_the_button() {
    on_ui_thread(|| {
        let window = CompareWindow::new().expect("the compare window builds");
        store_window(&window);
        let model = window.global::<CompareModel>();
        push_keep_problem(&model, Some(KEEP_WAITS));
        let (first, _) = replace_live(new_live());
        let (second, _) = replace_live(new_live());
        let read = || (model.get_keep_problem().to_string(), model.get_can_keep());

        assert!(!on_session_failed(first, SolveFailure::Stopped));
        assert_eq!(read(), (KEEP_WAITS.to_owned(), false), "a replaced session");

        assert!(on_session_failed(second, SolveFailure::Stopped));
        let said = comparison_failed_text(SolveFailure::Stopped, CompareOrigin::Snapshot);
        assert_eq!(read(), (said, false), "the live session");
        release_all();
    });
}

/// A built session is published (and its render threads started) only while it is still the
/// live session that waits for its solve; a replaced, unknown or absent session is refused
/// before anything is spawned.
#[test]
fn a_built_session_is_published_only_while_it_is_the_live_one_awaiting_its_solve() {
    let (first, _) = replace_live(new_live());
    let (second, _) = replace_live(new_live());
    COMPARE.with(|host| {
        let live = host.popped_out.live.as_ref();
        assert!(awaits(live, second), "the live session waits");
        assert!(!awaits(live, first), "a replaced session is refused");
        assert!(!awaits(live, second + 1), "an unknown id is refused");
    });
    assert!(!awaits(None, second), "no live session: nothing to publish");
    release_all();
}

/// A session whose solve cannot start, or panicked, keeps saying so. Fails when a later view
/// change brings "Solving both sides..." back, or when the failure of a closed session reaches
/// the one opened after it.
#[test]
fn a_failed_session_keeps_its_status_and_a_late_failure_stays_out() {
    let sentence = |what| comparison_failed_text(what, CompareOrigin::Snapshot);
    let (first, _) = replace_live(new_live());
    on_session_failed(first, SolveFailure::NotStarted);
    assert_eq!(live_status(), Some(sentence(SolveFailure::NotStarted)));
    release_all();
    let (second, _) = replace_live(new_live());
    // The first session's completion arrives after the close and the reopen.
    on_session_failed(first, SolveFailure::Stopped);
    assert_eq!(
        live_status().as_deref(),
        Some("Solving both sides..."),
        "the new session is still solving"
    );
    on_session_failed(second, SolveFailure::Stopped);
    assert_eq!(live_status(), Some(sentence(SolveFailure::Stopped)));
    release_all();
}

/// A burst of distinct proposals while one solves builds that one (which stops at its first
/// check) and the newest, nothing between. Fails when each proposal starts a solve of its own,
/// or when an older one is what gets built.
#[test]
fn a_burst_of_proposals_builds_only_the_running_and_the_newest_one() {
    let (picked_tx, picked_rx) = mpsc::channel();
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let (built_tx, built_rx) = mpsc::channel();
    let worker = LatestWorker::new(
        "compare-solve",
        |job: &SolveJob| job.id,
        move |job: SolveJob, turn| {
            let id = job.id;
            let _ = picked_tx.send(id);
            if id == 1 {
                let _ = gate_rx.recv();
            }
            let built = build_job(job, &|| turn.superseded());
            let after = built.map(|(session, _)| {
                let side = session.after.as_ref().expect("an after side");
                (side.label.clone(), side.stone.planes.clone())
            });
            let _ = built_tx.send((id, after));
        },
        |_, _| {},
    );
    assert!(worker.submit(job(1)).is_ok());
    assert_eq!(
        picked_rx.recv(),
        Ok(1),
        "the first proposal is being solved"
    );
    for number in 2..=20 {
        assert!(worker.submit(job(number)).is_ok());
    }
    gate_tx.send(()).expect("the handler waits");
    let (first, nothing) = built_rx.recv().expect("the first proposal ends");
    assert_eq!(
        (first, nothing.is_none()),
        (1, true),
        "replaced, so not built"
    );
    let (last, after) = built_rx.recv().expect("the newest proposal is built");
    let (label, planes) = after.expect("it is the newest");
    assert_eq!((last, label.as_str()), (20, "proposal 20"));
    let solved = proposal(20).solve().expect("solves");
    assert_eq!(
        planes,
        pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved(&proposal(20), &solved)
    );
    drop(worker);
    assert!(built_rx.recv().is_err(), "nothing else was solved");
    assert_eq!(picked_rx.try_iter().collect::<Vec<_>>(), vec![20]);
}

/// A solve thread that cannot start hands the job back, and the next proposal starts the
/// thread. Fails when a refusal leaves the worker without a thread for good.
#[test]
fn a_refused_solve_thread_is_started_again_by_the_next_proposal() {
    let (seen_tx, seen_rx) = mpsc::channel();
    let worker = LatestWorker::new(
        "compare-solve",
        |n: &u32| *n,
        move |n, _| {
            let _ = seen_tx.send(n);
        },
        |_, _| {},
    );
    let fault = crate::harness_support::refuse_next_thread("compare-solve");
    let refused = worker.submit(1).expect_err("the start is refused");
    assert_eq!(*refused.request, 1);
    assert!(fault.reached());
    assert!(worker.submit(2).is_ok());
    assert_eq!(seen_rx.recv(), Ok(2));
}

/// A solve that panics reports the id of its own session, so only that session ends.
#[test]
fn a_solve_that_panics_ends_its_own_session() {
    let (failed_tx, failed_rx) = mpsc::channel();
    let worker = LatestWorker::new(
        "compare-solve",
        |n: &u32| *n,
        |n, _| assert_ne!(n, 7, "this solve panics"),
        move |id, _| {
            let _ = failed_tx.send(id);
        },
    );
    assert!(worker.submit(7).is_ok());
    assert_eq!(failed_rx.recv_timeout(Duration::from_secs(10)), Ok(7));
}

/// After a burst, "Apply This Candidate" acts on the newest proposal's guard. Fails when an earlier
/// proposal's guard stays with the live session.
#[test]
fn the_keep_target_of_a_burst_is_the_newest_proposal() {
    let mut session = EditorSession::fresh();
    for width in 1..=20 {
        session
            .apply(pleochroma_cut_core::Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(f64::from(width)),
            })
            .expect("the width applies");
        replace_live(NewLive {
            guard: keep_target(ResultBasis::of(&session)),
            ..new_live()
        });
    }
    let kept = COMPARE.with(|host| host.popped_out.live.as_ref().map(|live| live.guard.clone()));
    assert_eq!(kept, Some(keep_target(ResultBasis::of(&session))));
    release_all();
}

/// The live session takes worker reports in the shared order: after the trace of the current
/// view neither an older trace, an older solid pair nor a late solid pair of the same view
/// replaces it, and the solid pair of a new view does.
#[test]
fn the_live_sessions_trace_survives_older_and_late_frames() {
    let (id, _) = replace_live(new_live());
    let mut live = COMPARE
        .with_mut(|host| host.popped_out.live.take())
        .expect("the session is live");
    let mut solved = ready(job(1));
    let older = solved.frames.generation();
    let current = solved.frames.bump();
    live.ready = Some(solved);
    let solid = || FrameEvent::Solid {
        before: Some(Pixels::new(1, 1)),
        after: Some(Pixels::new(1, 1)),
        overlay: None,
    };
    let traced = || FrameEvent::Traced {
        before: Some(Pixels::new(1, 1)),
        after: Some(Pixels::new(1, 1)),
        spp: [TRACED_SPP; 2],
        refusal: None,
    };
    let mut shows = |generation, event| {
        let msg = FrameMsg {
            session_id: id,
            generation,
            event,
        };
        let update = accept_frame(&mut live, msg).expect("the report is the session's");
        update.images.is_some()
    };
    assert!(shows(current, traced()));
    assert!(!shows(older, solid()));
    assert!(!shows(older, traced()));
    assert!(
        !shows(current, solid()),
        "a late solid pair of the same view"
    );
    let next = live
        .ready
        .as_mut()
        .expect("the session is ready")
        .frames
        .bump();
    let msg = FrameMsg {
        session_id: id,
        generation: next,
        event: solid(),
    };
    let update = accept_frame(&mut live, msg).expect("the report is the session's");
    assert!(update.images.is_some(), "the control: a new view publishes");
    release_all();
}

/// No trace is asked for while the mouse button is held on the image; the release starts the
/// wait again and its expiry asks for exactly the current view. The traced worker here records
/// every request it is given. Fails when a held drag traces.
#[test]
fn no_trace_is_asked_for_while_a_drag_is_held() {
    let (_, _) = replace_live(new_live());
    let mut live = COMPARE
        .with_mut(|host| host.popped_out.live.take())
        .expect("the session is live");
    let (asked_tx, asked_rx) = mpsc::channel();
    let mut solved = ready(job(1));
    let held_generation = solved.frames.generation();
    solved.traced = LatestWorker::new(
        "test-compare-trace",
        |request: &ViewRequest| request.generation,
        move |request: ViewRequest, _| {
            let _ = asked_tx.send(request.generation);
        },
        |_, _| {},
    );
    live.size_px = (32, 32);
    live.ready = Some(solved);
    assert_eq!(held_generation, 1);

    assert!(!hold_drag(&mut live, true), "pressing restarts nothing");
    assert_eq!(trace_if_due(&mut live, Backdrop::Grey), TraceDue::Nothing);
    let ready = live.ready.as_mut().expect("the session is ready");
    assert_eq!(ready.traced_progress, TracedProgress::Waiting);
    // The drag moved the view on while the button stayed down.
    let released_generation = ready.frames.bump();
    assert_eq!(trace_if_due(&mut live, Backdrop::Grey), TraceDue::Nothing);

    assert!(hold_drag(&mut live, false), "the release restarts the wait");
    assert_eq!(trace_if_due(&mut live, Backdrop::Grey), TraceDue::Submitted);
    assert_eq!(
        asked_rx.recv_timeout(Duration::from_secs(60)),
        Ok(released_generation)
    );
    // Dropping the worker ends its thread; nothing else was ever asked for.
    drop(live);
    assert_eq!(
        asked_rx.recv_timeout(Duration::from_secs(60)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    release_all();
}

/// The control of the drag test and the layout wait: without a held button the expiry
/// traces at once, after a layout switch it first waits for the new slot size a bounded
/// number of times, and the solid view never traces.
#[test]
fn the_debounce_expiry_traces_unless_the_layout_size_is_due() {
    let (_, _) = replace_live(new_live());
    let mut live = COMPARE
        .with_mut(|host| host.popped_out.live.take())
        .expect("the session is live");
    let traced = LatestWorker::new(
        "test-compare-due",
        |request: &ViewRequest| request.generation,
        |_, _| {},
        |_, _| {},
    );
    live.ready = Some(ReadySession {
        traced,
        ..ready(job(1))
    });
    let due = |live: &mut super::LiveSession| trace_if_due(live, Backdrop::Grey);
    assert_eq!(due(&mut live), TraceDue::Submitted);
    live.size_settling = true;
    for _ in 0..3 {
        assert_eq!(due(&mut live), TraceDue::WaitForLayout);
    }
    assert_eq!(due(&mut live), TraceDue::Submitted);
    live.renderer = Renderer::Solid;
    assert_eq!(due(&mut live), TraceDue::Nothing);
    release_all();
}

mod drawing;
mod emptied;
mod follow;
mod keep;
mod maps;
mod pairs;
mod sides;
