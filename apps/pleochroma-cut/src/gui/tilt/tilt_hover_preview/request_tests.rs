//! What a request for a hover picture does: ask, refuse, deliver, follow the stone, end.

use super::{
    Delivery, HoverPreview, HoverShared, HoverState, Landed, Overlaid, Request, draw, landed,
    overlaid, panicked, prepare, serve, setup_tilt_hover_preview_callback, show,
    tests::{GUARD, request_for, turning_map_context},
    unavailable, withheld,
};
use crate::{
    MainWindow, TiltModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::{FinishedStoneJob, Withheld},
        latest_worker::LatestWorker,
        tilt::tilt_profile::bench::measurable,
    },
    harness_support::refuse_next_thread,
};
use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
};

/// Hover pictures whose worker keeps every request instead of drawing it.
fn recorded(
    ui: &MainWindow,
    ctx: &Arc<Mutex<RenderContext>>,
) -> (HoverPreview, mpsc::Receiver<Request>) {
    let (sent, queued) = mpsc::channel();
    let worker = LatestWorker::new(
        "tilt-hover-picture",
        |request: &Request| request.serial,
        move |request, _| {
            let _ = sent.send(request);
        },
        |_, _| {},
    );
    (
        HoverPreview::with_worker(ui, HoverShared::new(ctx), worker),
        queued,
    )
}

#[test]
fn only_a_possible_pose_is_asked_for() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = measurable("Diamond");
        let (hover, queued) = recorded(&ui, &ctx);
        let model = ui.global::<TiltModel>();

        for (axis, tilt) in [(-1, 10.0), (0, f32::NAN), (0, f32::INFINITY)] {
            hover.ask(axis, tilt);
        }
        assert_eq!(hover.shared.latest.load(Ordering::Acquire), 0);
        assert_eq!(model.get_hover_status(), "");

        model.set_hover_inspect(true);
        model.set_hover_diagnostics(false);
        hover.shared.set_shown(Some(4));
        hover.ask(1, 30.0);
        assert_eq!(hover.shared.shown(), None);
        let first = queued.recv_timeout(GUARD).expect("the request is queued");
        assert_eq!((first.serial, first.axis, first.inspect), (1, 1, true));
        assert_eq!(first.tilt.to_bits(), 30.0_f32.to_bits());
        assert!(first.diagnostics.is_none());
        assert!(first.finished.is_none());
        assert_eq!(model.get_hover_axis(), 1);
        assert_eq!(model.get_hover_tilt().to_bits(), 30.0_f32.to_bits());
        assert!(!model.get_hover_ready());
        assert_eq!(model.get_hover_status(), "Updating");

        model.set_hover_diagnostics(true);
        hover.ask(2, -5.0);
        let second = queued.recv_timeout(GUARD).expect("the request is queued");
        assert_eq!(second.serial, 2);
        assert!(second.diagnostics.is_some());
    });
}

#[test]
fn a_refused_hover_worker_says_why_and_the_next_hover_is_asked() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = measurable("Diamond");
        let (hover, queued) = recorded(&ui, &ctx);
        let model = ui.global::<TiltModel>();

        let fault = refuse_next_thread("tilt-hover-picture");
        hover.ask(0, 10.0);
        assert!(fault.reached());
        assert_eq!(
            model.get_hover_status(),
            "The hover picture could not be drawn: the worker thread could not be created \
             (refused by the UI harness)."
        );
        assert!(!model.get_hover_ready());

        hover.ask(0, 11.0);
        assert_eq!(model.get_hover_status(), "Updating");
        let request = queued.recv_timeout(GUARD).expect("the request is queued");
        assert_eq!(request.tilt.to_bits(), 11.0_f32.to_bits());
    });
}

#[test]
fn a_delivery_is_shown_by_its_kind() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<TiltModel>();
        let picture = || Delivery::Picture {
            serial: 1,
            generation: 1,
            edge: 1,
            rgba: vec![9; 4],
            status: "ok".into(),
        };
        let lost = "Unavailable: the picture could not be drawn because of an internal error";

        show(&ui, panicked(1));
        assert_eq!(model.get_hover_status(), lost);
        assert!(!model.get_hover_ready());

        show(&ui, picture());
        assert_eq!(model.get_hover_status(), lost);
        assert!(!model.get_hover_ready());

        model.set_dialog_open(true);
        show(&ui, picture());
        assert_eq!(model.get_hover_status(), "ok");
        assert!(model.get_hover_ready());
        let size = model.get_hover_preview_image().size();
        assert_eq!((size.width, size.height), (1, 1));
    });
}

/// Ready, pending and the text change together for each event.
#[test]
fn the_hover_line_says_what_happened_to_the_picture() {
    let state = |ready: bool, pending: bool, status: &str| HoverState {
        ready,
        pending,
        status: status.to_owned(),
    };
    assert_eq!(HoverState::asked(None), state(false, true, "Updating"));
    assert_eq!(
        HoverState::asked(Some("The editor is busy.".into())),
        state(false, false, "The editor is busy.")
    );
    let picture = Delivery::Picture {
        serial: 1,
        generation: 1,
        edge: 1,
        rgba: vec![0; 4],
        status: "Finished".into(),
    };
    assert_eq!(
        HoverState::delivered(&picture),
        Some(state(true, false, "Finished"))
    );
    let refused = Delivery::Unavailable {
        serial: 1,
        message: "no stone".into(),
    };
    assert_eq!(
        HoverState::delivered(&refused),
        Some(state(false, false, "Unavailable: no stone"))
    );
    assert_eq!(
        HoverState::delivered(&Delivery::SceneMoved { serial: 1 }),
        None
    );
    assert_eq!(HoverState::ended(), state(false, false, ""));
}

/// A cancel takes the waiting and its text out of the model.
#[test]
fn closing_the_dialog_ends_the_waiting() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let _hover = setup_tilt_hover_preview_callback(&ui, &ctx);
        let model = ui.global::<TiltModel>();
        model.set_hover_pending(true);
        model.set_hover_ready(true);
        model.set_hover_status("Updating".into());

        model.invoke_cancel_hover();

        assert!(!model.get_hover_pending());
        assert!(!model.get_hover_ready());
        assert_eq!(model.get_hover_status(), "");
    });
}

/// A request the worker took is waited for; one it did not is answered with the reason.
#[test]
fn a_request_waits_and_a_refused_worker_does_not() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let _hover = setup_tilt_hover_preview_callback(&ui, &ctx);
        let model = ui.global::<TiltModel>();
        model.set_dialog_open(true);

        let fault = refuse_next_thread("tilt-hover-picture");
        model.invoke_request_tilt_hover_preview(0, 10.0);
        assert!(fault.reached());
        assert!(!model.get_hover_pending());
        assert!(!model.get_hover_ready());
        let status = model.get_hover_status();
        assert!(
            status.starts_with("The hover picture could not be drawn"),
            "{status}"
        );

        model.invoke_request_tilt_hover_preview(0, 10.0);
        assert!(model.get_hover_pending());
        assert_eq!(model.get_hover_status(), "Updating");
        assert_eq!(model.get_hover_axis(), 0);
        assert_eq!(model.get_hover_tilt().to_bits(), 10.0_f32.to_bits());
    });
}

/// A delivery of an older request is dropped; one whose scene moved on is asked for again.
#[test]
fn a_picture_whose_scene_moved_is_asked_for_again() {
    let picture = Delivery::Picture {
        serial: 3,
        generation: 8,
        edge: 1,
        rgba: vec![0; 4],
        status: String::new(),
    };
    let refused = Delivery::Unavailable {
        serial: 3,
        message: String::new(),
    };
    let moved = Delivery::SceneMoved { serial: 3 };
    for (delivery, latest, scene, answer) in [
        (&picture, 3, 8, Landed::Show),
        (&picture, 3, 9, Landed::AskAgain),
        (&picture, 4, 8, Landed::Drop),
        (&picture, 4, 9, Landed::Drop),
        (&refused, 3, 9, Landed::Show),
        (&refused, 4, 8, Landed::Drop),
        (&moved, 3, 8, Landed::AskAgain),
        (&moved, 4, 8, Landed::Drop),
    ] {
        assert_eq!(landed(delivery, latest, scene), answer, "{latest} {scene}");
    }
}

/// Both checks of the scene number deliver that the scene moved, and a picture drawn meanwhile
/// is asked for again.
#[test]
fn a_request_whose_scene_moved_says_so() {
    let ctx = turning_map_context();

    let mut older = request_for(1, &ctx);
    older.generation = older.generation.wrapping_sub(1);
    assert!(matches!(
        prepare(older, &ctx, &|| false),
        Err(Some(Delivery::SceneMoved { serial: 1 }))
    ));

    let checks = AtomicUsize::new(0);
    let turn_after_the_capture = || {
        if checks.fetch_add(1, Ordering::SeqCst) == 1 {
            RenderContext::lock(&ctx).hdr_yaw = 2.0;
        }
        false
    };
    assert!(matches!(
        prepare(request_for(1, &ctx), &ctx, &turn_after_the_capture),
        Err(Some(Delivery::SceneMoved { serial: 1 }))
    ));

    let request = request_for(1, &ctx);
    let asked_for = request.generation;
    let Ok(prepared) = prepare(request, &ctx, &|| false) else {
        panic!("the request is prepared");
    };
    RenderContext::lock(&ctx).hdr_yaw = 3.0;
    let picture = draw(prepared, &|| false).expect("a picture");
    assert!(matches!(
        picture,
        Delivery::Picture { generation, .. } if generation == asked_for
    ));
    let scene = RenderContext::lock(&ctx).scene_generation();
    assert_eq!(landed(&picture, 1, scene), Landed::AskAgain);
}

/// Every reason a finished stone is withheld for.
fn every_reason() -> [Withheld; 7] {
    [
        Withheld::Unsolvable("tier C1 meets nothing".into()),
        Withheld::Stale,
        Withheld::Displaced,
        Withheld::Busy,
        Withheld::ViewportMoved,
        Withheld::WindowClosed,
        Withheld::NotStarted("The design could not be solved: no thread.".into()),
    ]
}

#[test]
fn a_stone_that_moved_is_asked_for_again_and_a_stone_that_does_not_solve_is_not() {
    for reason in every_reason() {
        let moved = matches!(reason, Withheld::Stale | Withheld::ViewportMoved);
        match withheld(1, &reason) {
            Delivery::SceneMoved { serial } => assert_eq!((moved, serial), (true, 1)),
            Delivery::Unavailable { serial, message } => {
                assert_eq!((moved, serial), (false, 1));
                assert_eq!(message, unavailable(&reason));
            }
            Delivery::Picture { .. } => panic!("a refusal is no picture"),
        }
    }
}

#[test]
fn no_reason_of_a_hover_speaks_of_an_export() {
    for reason in every_reason() {
        let text = unavailable(&reason);
        assert_eq!(text, format!("{}.", reason.reason()));
        assert!(text.ends_with('.') && !text.ends_with(".."), "{text}");
        assert!(!text.to_ascii_lowercase().contains("export"), "{text}");
    }
    let [first, .., last] = every_reason();
    assert_eq!(
        unavailable(&first),
        "the design does not solve (tier C1 meets nothing)."
    );
    assert_eq!(
        unavailable(&last),
        "The design could not be solved: no thread."
    );
}

#[test]
fn a_hover_on_a_design_that_does_not_solve_names_the_design() {
    let ctx = Mutex::new(RenderContext::default());
    let request = Request {
        finished: Some(FinishedStoneJob::unsolvable_for_test()),
        ..request_for(1, &ctx)
    };
    let Err(Some(Delivery::Unavailable { serial, message })) = prepare(request, &ctx, &|| false)
    else {
        panic!("the stone is refused");
    };
    assert_eq!(serial, 1);
    assert!(
        message.starts_with("the design does not solve ("),
        "{message}"
    );
    assert!(message.ends_with(")."), "{message}");
    assert!(!message.to_ascii_lowercase().contains("export"), "{message}");
}

#[test]
fn a_busy_editor_is_named_and_the_next_hover_asks_again() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = measurable("Diamond");
        RenderContext::lock(&ctx).planes_owner = PlanesOwner::Editor { generation: 1 };
        let (hover, queued) = recorded(&ui, &ctx);
        let model = ui.global::<TiltModel>();

        hover.ask(0, 10.0);
        assert_eq!(
            model.get_hover_status(),
            "Unavailable: the editor was busy."
        );
        assert!(!model.get_hover_ready());

        RenderContext::lock(&ctx).planes_owner = PlanesOwner::Job { job_id: 1 };
        hover.ask(0, 11.0);
        assert_eq!(model.get_hover_status(), "Updating");
        let request = queued.recv_timeout(GUARD).expect("the request is queued");
        assert_eq!(request.serial, 2);
        assert_eq!(request.tilt.to_bits(), 11.0_f32.to_bits());
    });
}

/// The calls of the hover request callback of `ui`.
fn requests_of(ui: &MainWindow) -> Calls<(i32, f32)> {
    let calls = Calls::<(i32, f32)>::default();
    let sink = calls.sink();
    ui.global::<TiltModel>()
        .on_request_tilt_hover_preview(move |axis, tilt| sink((axis, tilt)));
    calls
}

#[test]
fn a_delivery_that_lost_its_scene_asks_with_the_pose_of_the_model() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = measurable("Diamond");
        let (hover, _queued) = recorded(&ui, &ctx);
        let calls = requests_of(&ui);
        let model = ui.global::<TiltModel>();
        model.set_hover_axis(2);
        model.set_hover_tilt(-12.5);
        hover.shared.latest.store(1, Ordering::Release);

        model.set_dialog_open(true);
        hover
            .shared
            .land(&ui, Delivery::SceneMoved { serial: 1 });
        assert_eq!(calls.take(), [(2, -12.5)]);

        model.set_dialog_open(false);
        hover
            .shared
            .land(&ui, Delivery::SceneMoved { serial: 1 });
        assert_eq!(calls.take(), [] as [(i32, f32); 0]);

        model.set_dialog_open(true);
        hover
            .shared
            .land(&ui, Delivery::SceneMoved { serial: 0 });
        assert_eq!(calls.take(), [] as [(i32, f32); 0]);

        let generation = RenderContext::lock(&ctx).scene_generation();
        hover.shared.land(
            &ui,
            Delivery::Picture {
                serial: 1,
                generation,
                edge: 1,
                rgba: vec![9; 4],
                status: "ok".into(),
            },
        );
        assert!(model.get_hover_ready());
        assert_eq!(hover.shared.shown(), Some(generation));
    });
}

/// One row of the table of `a_picture_follows_the_stone_or_goes`.
#[derive(Clone, Copy, Debug)]
struct Follow {
    /// Whether a picture is on screen.
    shown: bool,
    /// Whether the stone changes before the call.
    moved: bool,
    inspect: bool,
}

#[test]
fn a_picture_follows_the_stone_or_goes() {
    on_ui_thread(|| {
        // (row, inspection ended before the pump, ready, status, asked after the pump)
        for (row, ended, ready, status, asked) in [
            (follow(false, true, true), false, true, "old", false),
            (follow(true, false, true), false, true, "old", false),
            (follow(true, true, true), false, false, "Updating", true),
            (follow(true, true, false), false, false, "", false),
            (follow(true, true, true), true, false, "Updating", false),
        ] {
            let ui = MainWindow::new().expect("the window is built");
            let ctx = measurable("Diamond");
            let (hover, _queued) = recorded(&ui, &ctx);
            let calls = requests_of(&ui);
            let model = ui.global::<TiltModel>();
            let before = RenderContext::lock(&ctx).scene_generation();
            model.set_dialog_open(true);
            hover.shared.set_shown(row.shown.then_some(before));
            model.set_hover_ready(true);
            model.set_hover_status("old".into());
            model.set_hover_axis(1);
            model.set_hover_tilt(20.0);
            model.set_hover_inspect(row.inspect);
            if row.moved {
                RenderContext::lock(&ctx).material_name = "Ruby".to_owned();
            }

            hover.scene_moved();

            assert_eq!(model.get_hover_ready(), ready, "{row:?}");
            assert_eq!(model.get_hover_status(), status, "{row:?}");
            assert_eq!(model.get_hover_pending(), status == "Updating", "{row:?}");
            assert_eq!(calls.take(), [] as [(i32, f32); 0], "{row:?}");
            if row.shown && row.moved {
                assert_eq!(hover.shared.shown(), None, "{row:?}");
            }
            if ended {
                model.set_hover_inspect(false);
            }
            pump(1);
            let wanted: &[(i32, f32)] = if asked { &[(1, 20.0)] } else { &[] };
            assert_eq!(calls.take(), wanted, "{row:?}");
        }
    });
}

const fn follow(shown: bool, moved: bool, inspect: bool) -> Follow {
    Follow {
        shown,
        moved,
        inspect,
    }
}

#[test]
fn closing_the_dialog_ends_the_inspection() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = measurable("Diamond");
        let (started, running) = mpsc::channel();
        let (open, gate) = mpsc::channel::<()>();
        let worker = LatestWorker::new(
            "tilt-hover-picture",
            |request: &Request| request.serial,
            move |request, _| {
                let _ = started.send(request.tilt.to_bits());
                let _ = gate.recv_timeout(GUARD);
            },
            |_, _| {},
        );
        let hover = HoverPreview::with_worker(&ui, HoverShared::new(&ctx), worker);
        let model = ui.global::<TiltModel>();

        hover.ask(0, 10.0);
        assert_eq!(running.recv_timeout(GUARD), Ok(10.0_f32.to_bits()));
        hover.ask(0, 20.0);
        model.set_hover_ready(true);
        model.set_hover_inspect(true);
        model.set_hover_status("Updating".into());
        model.set_hover_diagnostics(true);
        model.set_hover_preview_image(crate::bridge::pixel_buffer::rgba_image(
            slint::SharedPixelBuffer::new(2, 2),
        ));
        hover.shared.set_shown(Some(5));
        let latest = hover.shared.latest.load(Ordering::Acquire);

        hover.cancel();

        assert!(!model.get_hover_ready());
        assert!(!model.get_hover_inspect());
        assert_eq!(model.get_hover_status(), "");
        let size = model.get_hover_preview_image().size();
        assert_eq!((size.width, size.height), (0, 0));
        assert!(model.get_hover_diagnostics());
        assert_eq!(hover.shared.shown(), None);
        assert_eq!(hover.shared.latest.load(Ordering::Acquire), latest + 1);

        open.send(()).expect("the worker waits");
        hover.ask(0, 30.0);
        // The waiting request never ran.
        assert_eq!(running.recv_timeout(GUARD), Ok(30.0_f32.to_bits()));
        open.send(()).expect("the worker waits");
        drop(ui);
        hover.cancel();
    });
}

#[test]
fn a_stopped_request_delivers_nothing_at_any_moment() {
    let ctx = Mutex::new(RenderContext::default());
    let delivered = RefCell::new(Vec::new());
    serve(request_for(1, &ctx), &|| true, &ctx, &|delivery| {
        delivered.borrow_mut().push(delivery);
    });
    assert!(delivered.borrow().is_empty());
    assert!(matches!(
        prepare(request_for(1, &ctx), &ctx, &|| true),
        Err(None)
    ));

    let failed = || Err("Diagnostic pass: x".to_owned());
    let status = Overlaid::Status("s".to_owned());
    assert_eq!(overlaid(Ok("s".to_owned()), false), status);
    assert_eq!(overlaid(Ok("s".to_owned()), true), status);
    assert_eq!(
        overlaid(failed(), false),
        Overlaid::Refused("Diagnostic pass: x".to_owned())
    );
    assert_eq!(overlaid(failed(), true), Overlaid::Stopped);
}

#[test]
fn a_scene_that_cannot_be_captured_is_said() {
    let ctx = Mutex::new(RenderContext {
        material_unresolved: Some("No material fits.".to_owned()),
        ..RenderContext::default()
    });
    let Err(Some(Delivery::Unavailable { serial, message })) =
        prepare(request_for(1, &ctx), &ctx, &|| false)
    else {
        panic!("the capture is refused");
    };
    assert_eq!((serial, message.as_str()), (1, "No material fits."));
}

/// A held old picture does not hold up a new one and is not delivered.
#[test]
fn a_view_reopened_during_a_held_render_traces_and_the_old_render_delivers_nothing() {
    let ctx = Mutex::new(RenderContext::default());
    let Ok(old) = prepare(request_for(1, &ctx), &ctx, &|| false) else {
        panic!("the old request is prepared");
    };
    let (started, running) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let once = AtomicBool::new(false);
    // Holds the old render at its first check, then stops it.
    let gate = move || {
        if !once.swap(true, Ordering::SeqCst) {
            let _ = started.send(());
            let _ = released.lock().expect("unpoisoned").recv_timeout(GUARD);
        }
        true
    };
    std::thread::scope(|scope| {
        let held = scope.spawn(|| draw(old, &gate));
        running.recv_timeout(GUARD).expect("the old render started");

        let delivered = RefCell::new(Vec::new());
        serve(request_for(2, &ctx), &|| false, &ctx, &|delivery| {
            delivered.borrow_mut().push(delivery);
        });
        let delivered = delivered.into_inner();
        let [Delivery::Picture { edge, rgba, .. }] = delivered.as_slice() else {
            panic!("the new view has a picture");
        };
        assert_eq!((*edge, rgba.len()), (96, 96 * 96 * 4));

        release.send(()).expect("the old render still waits");
        let old = held.join().expect("the old render ends");
        assert!(old.is_none(), "the cancelled render delivers nothing");
    });
}
