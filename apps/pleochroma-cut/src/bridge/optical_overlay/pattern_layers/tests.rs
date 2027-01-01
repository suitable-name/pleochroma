//! The desktop's lifecycle around the shared rock layers. The layer rules themselves (flags,
//! crown entry, painting, hatch, map extent) are tested in `pleochroma-editor`.
use super::super::{Controller, beat_runs, press_look, setup, tick_controller, wake};
use super::*;
use crate::{SolidPreviewModel, ViewportModel, bridge::render_thread::RenderContext};
use pleochroma::{
    color::metrics::{CellState, PatternCell, PatternPose, PatternStack},
    optics::{materials::GemMaterial, raytracer::LightingPreset},
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::optical_view::{
    lifecycle::Displayed,
    patterns::{NOTE_FAILED, NOTE_NO_STONE},
};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

mod wish;

/// A 2 by 2 stack on the stone, one column of states per pose.
fn stack(poses: &[[CellState; 4]]) -> PatternStack {
    let cell = |state| PatternCell {
        state,
        zone: [0.0; 3],
        exit: None,
        path: None,
    };
    PatternStack {
        grid: 2,
        region: vec![1; 4],
        poses: poses
            .iter()
            .map(|states| PatternPose {
                cells: states.iter().copied().map(cell).collect(),
            })
            .collect(),
    }
}

fn scene(ctx: &mut RenderContext) -> Arc<OpticalSnapshot> {
    Arc::new(OpticalSnapshot::capture(ctx).unwrap())
}

fn stone(ctx: &RenderContext) -> Arc<StoneInputs> {
    Arc::new(StoneInputs::capture(ctx).expect("a stone"))
}

fn looked(stone: &StoneInputs, state: CellState) -> Looked {
    Looked::new(stone, &[], traced(state))
}

/// Lets the running job end and takes its answer.
fn land(state: &mut State) {
    if let Some(running) = state.running.as_mut() {
        running.job.wait();
    }
    state.poll();
}

fn sapphire_ctx() -> RenderContext {
    RenderContext {
        material_override: Some(GemMaterial::sapphire()),
        ..RenderContext::default()
    }
}

/// A state with a finished stack of `stone`.
fn sensed_state(stone: &Arc<StoneInputs>, state: CellState) -> State {
    let mut layers = State::new();
    layers.sensed = Some(Sensed {
        stone: Arc::clone(stone),
        looked: Arc::new(looked(stone, state)),
        id: 1,
    });
    layers
}

/// Starts a look that waits for the returned sender before it answers.
fn hold_look(state: &mut State, stone: &Arc<StoneInputs>) -> mpsc::Sender<()> {
    let (open, gate) = mpsc::channel::<()>();
    state.look_with(Ok(Arc::clone(stone)), move |stone, _| {
        let _ = gate.recv();
        Ok(looked(stone, CellState::Lit))
    });
    open
}

fn paint(static_layer: bool, viewer_layer: bool) -> Paint {
    Paint {
        static_layer,
        viewer_layer,
        high_contrast: false,
        opacity: 0.5,
    }
}

fn traced(state: CellState) -> Traced {
    Traced {
        stack: stack(&[[state; 4]]),
        half_extent: 1.0,
        half_cell_shift: false,
    }
}

#[test]
fn a_finished_look_carries_its_flags_its_center_and_the_key_of_its_stone() {
    let stone = stone(&RenderContext::default());
    let looked = Looked::new(&stone, &[], traced(CellState::Observer));
    assert_eq!(looked.flags, flags_of(&traced(CellState::Observer).stack));
    assert_eq!(looked.flags.len(), 4);
    assert_eq!(
        looked.center,
        pattern_figures(&traced(CellState::Observer).stack).center
    );
    assert_eq!(
        looked.stone_key,
        stone_key_of(stone.geometry(), &[], &stone.material.name)
    );
    assert_eq!(looked.traced, traced(CellState::Observer));
}

#[test]
fn a_look_starts_at_the_press_and_lands_as_a_stack() {
    let mut ctx = RenderContext {
        lighting_preset: LightingPreset::Aset,
        ..RenderContext::default()
    };
    ctx.stone_pose.tilt_deg = 40.0;
    let stone = stone(&ctx);
    let mut state = State::new();
    state.poll();
    assert!(!state.looking());
    assert!(state.sensed.is_none());
    state.look_with(Ok(Arc::clone(&stone)), |stone, _| {
        Ok(looked(stone, CellState::Lit))
    });
    assert!(state.looking());
    assert!(state.note.is_none());
    land(&mut state);
    assert!(!state.looking());
    assert!(state.note.is_none());
    let sensed = state.sensed.expect("a stack");
    assert_eq!(sensed.id, 1);
    assert!(Arc::ptr_eq(&sensed.stone, &stone));
}

#[test]
fn a_refused_press_says_why_and_starts_nothing() {
    let mut state = State::new();
    state.look(Err(NOTE_NO_STONE.to_owned()));
    assert!(!state.looking());
    assert!(state.sensed.is_none());
    assert!(matches!(
        &state.note,
        Some((None, text))
            if text == "There is no solved stone to look at. Solve the design first."
    ));

    let first = stone(&RenderContext::default());
    let mut state = sensed_state(&first, CellState::Lit);
    state.look(Err("Citrine X is not in the library.".to_owned()));
    assert!(state.sensed.is_some());
    assert!(matches!(
        &state.note,
        Some((None, text)) if text == "Citrine X is not in the library."
    ));
    state.keep_current(&first);
    assert!(state.note.is_none());
    assert!(state.sensed.is_some());
}

#[test]
fn a_second_press_changes_nothing_while_a_look_runs_or_a_stack_is_there() {
    let stone = stone(&RenderContext::default());
    let runs = Arc::new(AtomicUsize::new(0));
    let (open, gate) = mpsc::channel::<()>();
    let mut state = State::new();
    let counted = Arc::clone(&runs);
    state.look_with(Ok(Arc::clone(&stone)), move |stone, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        let _ = gate.recv();
        Ok(looked(stone, CellState::Lit))
    });
    let press = |state: &mut State| {
        let counted = Arc::clone(&runs);
        state.look_with(Ok(Arc::clone(&stone)), move |stone, _| {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(looked(stone, CellState::Lit))
        });
    };
    state.poll();
    assert!(state.looking());
    press(&mut state);
    assert!(state.looking());
    open.send(()).expect("the job waits");
    land(&mut state);
    assert_eq!(state.sensed.as_ref().map(|sensed| sensed.id), Some(1));
    press(&mut state);
    state.poll();
    assert!(!state.looking());
    assert_eq!(state.sensed.as_ref().map(|sensed| sensed.id), Some(1));
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[test]
fn a_refused_look_thread_is_told_and_the_next_press_works() {
    let stone = stone(&RenderContext::default());
    let mut state = State::new();
    let fault = crate::harness_support::refuse_next_thread("optical-look");
    let press = |state: &mut State| {
        state.look_with(Ok(Arc::clone(&stone)), |stone, _| {
            Ok(looked(stone, CellState::Lit))
        });
    };
    press(&mut state);
    assert!(!state.looking());
    let Some((Some(about), text)) = &state.note else {
        panic!("the refusal is told with its stone");
    };
    assert!(Arc::ptr_eq(about, &stone));
    assert!(
        text.starts_with("The look could not be started: the worker thread could not be created ("),
        "{text}"
    );
    assert!(text.ends_with(")."), "{text}");
    assert!(fault.reached());
    press(&mut state);
    land(&mut state);
    assert!(state.note.is_none());
    assert_eq!(state.sensed.as_ref().map(|sensed| sensed.id), Some(1));
}

#[test]
fn a_design_edit_drops_the_stack_and_cancels_a_running_look() {
    let first = stone(&RenderContext::default());
    let other = stone(&sapphire_ctx());
    let mut state = sensed_state(&first, CellState::Lit);
    state.keep_current(&first);
    assert!(state.sensed.is_some(), "the same stone keeps its stack");
    state.keep_current(&other);
    assert!(state.sensed.is_none(), "another material drops it");

    let mut state = State::new();
    let (told, seen) = mpsc::channel::<bool>();
    let (open, gate) = mpsc::channel::<()>();
    state.look_with(Ok(Arc::clone(&first)), move |_, control| {
        let _ = gate.recv();
        let _ = told.send(control.cancelled());
        Err(NoPattern::Cancelled)
    });
    state.keep_current(&first);
    assert!(state.looking());
    state.keep_current(&other);
    assert!(!state.looking());
    assert!(state.note.is_none());
    open.send(()).expect("the job waits");
    assert_eq!(seen.recv(), Ok(true), "the dropped job was cancelled");
}

#[test]
fn a_cancelled_look_traces_nothing() {
    let stone = stone(&RenderContext::default());
    let (open, gate) = mpsc::channel::<()>();
    let for_job = Arc::clone(&stone);
    let mut job = PolledJob::start("optical-look", 1, move |control| {
        let _ = gate.recv();
        look_at(&for_job, control)
    })
    .expect("the thread starts");
    job.cancel();
    open.send(()).expect("the job waits");
    job.wait();
    assert!(matches!(
        job.poll(),
        JobPoll::Finished(Err(NoPattern::Cancelled))
    ));
}

#[test]
fn the_center_card_follows_the_stack_and_only_what_this_module_put_there() {
    let mut ctx = RenderContext::default();
    let first = scene(&mut ctx);
    let mut state = State::new();
    assert!(
        matches!(state.center_change(), CenterChange::Keep),
        "nothing shown, nothing taken away"
    );
    let stone = Arc::clone(&first.stone);
    state.sensed = sensed_state(&stone, CellState::Lit).sensed;
    let CenterChange::Show(center, key) = state.center_change() else {
        panic!("a new stack is shown");
    };
    assert_eq!(center, pattern_figures(&traced(CellState::Lit).stack).center);
    assert_eq!(
        key,
        stone_key_of(stone.geometry(), &[], &stone.material.name)
    );
    assert!(matches!(state.center_change(), CenterChange::Keep));
    state.sensed = None;
    assert!(matches!(state.center_change(), CenterChange::Hide));
    assert!(matches!(state.center_change(), CenterChange::Keep));
}

/// A look without a stack ends, is not running any more, and its note belongs to its stone.
#[test]
fn a_look_that_fails_or_dies_leaves_its_note_until_the_stone_changes_or_a_new_look_starts() {
    let first = stone(&RenderContext::default());
    let other = stone(&sapphire_ctx());
    let failed_row = |state: &State| {
        assert!(!state.looking());
        assert!(state.sensed.is_none());
        assert!(matches!(
            &state.note,
            Some((Some(about), text))
                if Arc::ptr_eq(about, &first) && text == "This design could not be looked at."
        ));
    };
    let mut state = State::new();
    state.look_with(Ok(Arc::clone(&first)), |_, _| Err(NoPattern::NoStone));
    land(&mut state);
    failed_row(&state);

    let mut state = State::new();
    state.look_with(Ok(Arc::clone(&first)), |_, _| panic!("boom"));
    land(&mut state);
    failed_row(&state);

    state.keep_current(&first);
    failed_row(&state);
    state.keep_current(&other);
    assert!(state.note.is_none(), "another stone drops the note");
    state.note = Some((Some(Arc::clone(&other)), NOTE_FAILED.to_owned()));
    state.look_with(Ok(Arc::clone(&other)), |stone, _| {
        Ok(looked(stone, CellState::Lit))
    });
    assert!(state.note.is_none(), "a new look clears the old failure");
    assert!(state.looking());
    land(&mut state);
    assert!(state.sensed.is_some());
}

/// A painting of an observer stack on `scene`.
fn job(scene: &OpticalSnapshot, frame: [u32; 2], paint: Paint) -> (DrawKey, RockPaint) {
    let hits = HitKey::new(
        1,
        scene.pose,
        scene.camera_roll,
        scene.camera_pan,
        frame,
    );
    let job = RockPaint {
        planes: Arc::clone(&scene.stone.planes),
        looked: Arc::new(looked(&scene.stone, CellState::Observer)),
        camera: scene.camera().expect("a camera"),
        frame,
        paint,
    };
    (DrawKey::new(hits, paint), job)
}

#[test]
fn a_style_edit_does_not_look_the_cells_up_again() {
    let scene = scene(&mut RenderContext::default());
    let mut moved = (*scene).clone();
    moved.pose[0] += 0.1;
    let mut painter = RockPainter::default();
    let mut run = |scene: &OpticalSnapshot, frame: [u32; 2], style: Paint| {
        let (key, job) = job(scene, frame, style);
        let pixels = painter.paint(&key, &job);
        (pixels, painter.lookups)
    };
    let mut style = paint(false, true);
    let (first, lookups) = run(&scene, [64, 48], style);
    assert_eq!((first.width(), first.height(), lookups), (64, 48, 1));
    style.opacity = 0.9;
    let (second, lookups) = run(&scene, [64, 48], style);
    assert_eq!((second.width(), second.height(), lookups), (64, 48, 1));
    assert_ne!(first.as_bytes(), second.as_bytes());
    style.high_contrast = true;
    style.static_layer = true;
    let (third, lookups) = run(&scene, [64, 48], style);
    assert_eq!((third.width(), third.height(), lookups), (64, 48, 1));
    let (larger, lookups) = run(&scene, [80, 60], style);
    assert_eq!((larger.width(), larger.height(), lookups), (80, 60, 2));
    let (turned, lookups) = run(&moved, [80, 60], style);
    assert_eq!((turned.width(), turned.height(), lookups), (80, 60, 3));
    let (empty, lookups) = run(&scene, [0, 48], style);
    assert_eq!((empty.width(), empty.height(), lookups), (0, 0, 4));
}

/// A painter of the rock layers that paints one picture for each token sent to it.
fn gated_painter() -> (Painter<DrawKey, RockPaint>, mpsc::Sender<()>) {
    let (open, gate) = mpsc::channel::<()>();
    let painter = Painter::new(|answer| {
        let mut rock = RockPainter::default();
        LatestWorker::new(
            "optical-test-rock",
            |job: &(DrawKey, RockPaint)| job.0,
            painting(answer.clone(), move |key: &DrawKey, job: &RockPaint| {
                let _ = gate.recv();
                rock.paint(key, job)
            }),
            unpainted(answer),
        )
    });
    (painter, open)
}

#[test]
fn the_rock_layers_keep_a_restyled_picture_and_clear_one_of_another_camera() {
    let scene = scene(&mut RenderContext::default());
    let mut moved = (*scene).clone();
    moved.pose[0] += 0.1;
    let mut state = sensed_state(&scene.stone, CellState::Observer);
    let (painter, open) = gated_painter();
    state.painter = painter;
    let change = |state: &mut State, scene: &OpticalSnapshot, style: Paint, above: bool| {
        state
            .image_change(scene, scene.camera().ok(), [64, 48], style, above)
            .expect("painted or waiting")
    };
    let land = |state: &State| {
        open.send(()).expect("the painting waits");
        state.painter.settle();
    };
    let mut style = paint(false, true);

    let first = change(&mut state, &scene, style, true);
    assert!(matches!(first, ImageChange::Keep), "nothing shown yet");
    land(&state);
    assert!(matches!(
        change(&mut state, &scene, style, true),
        ImageChange::Set(pixels) if (pixels.width(), pixels.height()) == (64, 48)
    ));
    assert!(matches!(
        change(&mut state, &scene, style, true),
        ImageChange::Keep
    ));
    style.opacity = 0.9;
    assert!(matches!(
        change(&mut state, &scene, style, true),
        ImageChange::Keep
    ));
    land(&state);
    assert!(matches!(
        change(&mut state, &scene, style, true),
        ImageChange::Set(_)
    ));
    assert!(matches!(
        change(&mut state, &moved, style, true),
        ImageChange::Clear
    ));
    assert!(matches!(
        change(&mut state, &moved, style, true),
        ImageChange::Keep
    ));
    land(&state);
    assert!(matches!(
        change(&mut state, &moved, style, true),
        ImageChange::Set(_)
    ));
    assert!(matches!(
        change(&mut state, &moved, paint(false, false), true),
        ImageChange::Clear
    ));
    assert!(matches!(
        change(&mut state, &moved, style, true),
        ImageChange::Set(_)
    ));
    assert!(matches!(
        change(&mut state, &moved, style, false),
        ImageChange::Clear
    ));
    let empty = state
        .image_change(&moved, moved.camera().ok(), [0, 48], style, true)
        .expect("nothing to paint");
    assert!(matches!(empty, ImageChange::Keep));
}

#[test]
fn a_refused_rock_painter_leaves_its_note() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let optical = ui.global::<OpticalModel>();
        let scene = scene(&mut RenderContext::default());
        let mut state = sensed_state(&scene.stone, CellState::Observer);
        optical.set_viewer_reflection(true);
        let mut style = OpticalPresentation::default();
        let fault = crate::harness_support::refuse_next_thread("optical-rock");

        draw(&ui, &mut state, &scene, [64, 48], &style);
        show_state(&ui, &mut state);
        let note = optical.get_pattern_note();
        assert!(
            note.starts_with(
                "The diagnostic picture could not be painted: the worker thread could not be created ("
            ),
            "{note}"
        );
        assert!(fault.reached());
        assert!(!optical.get_pattern_ready());
        assert!(state.sensed.is_some());

        style.opacity = 0.9;
        draw(&ui, &mut state, &scene, [64, 48], &style);
        show_state(&ui, &mut state);
        assert_eq!(optical.get_pattern_note().as_str(), "");
    });
}

#[test]
fn the_panel_shows_the_state_of_the_look() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let optical = ui.global::<OpticalModel>();
        let viewport = ui.global::<ViewportModel>();
        let first = stone(&RenderContext::default());
        let other = stone(&sapphire_ctx());

        optical.set_pattern_looking(true);
        optical.set_pattern_sensed(true);
        optical.set_pattern_note("old".into());
        show_state(&ui, &mut State::new());
        assert!(!optical.get_pattern_looking());
        assert!(!optical.get_pattern_sensed());
        assert_eq!(optical.get_pattern_note().as_str(), "");

        let mut state = State::new();
        let open = hold_look(&mut state, &first);
        show_state(&ui, &mut state);
        assert!(optical.get_pattern_looking());
        assert!(!optical.get_pattern_sensed());

        open.send(()).expect("the job waits");
        land(&mut state);
        show_state(&ui, &mut state);
        assert!(!optical.get_pattern_looking());
        assert!(optical.get_pattern_sensed());
        assert_eq!(
            viewport.get_center_stone().as_str(),
            stone_key_of(first.geometry(), &[], &first.material.name)
        );
        optical.set_static_when_rocked(true);
        show_state(&ui, &mut state);
        assert!(optical.get_static_when_rocked());

        state.shown = Some(DrawKey::new(
            HitKey::new(1, [0.0; 3], 0.0, [0.0; 2], [64, 48]),
            paint(true, false),
        ));
        optical.set_pattern_ready(true);
        state.keep_current(&other);
        show_state(&ui, &mut state);
        assert!(!optical.get_pattern_sensed());
        assert!(!optical.get_static_when_rocked());
        assert!(!optical.get_viewer_reflection());
        assert!(!optical.get_pattern_ready());
        assert_eq!(viewport.get_center_stone().as_str(), "");
        assert_eq!(viewport.get_center_reflection_pct().to_bits(), (-1.0_f32).to_bits());

        state.look(Err("why".to_owned()));
        show_state(&ui, &mut state);
        assert_eq!(optical.get_pattern_note().as_str(), "why");
    });
}

#[test]
fn the_layers_are_drawn_from_above_and_cleared_from_below() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let optical = ui.global::<OpticalModel>();
        let mut ctx = RenderContext::default();
        let above = scene(&mut ctx);
        ctx.pitch = -0.6;
        let below = scene(&mut ctx);
        assert!(above.camera().expect("a camera").origin.y >= 0.0, "premise");
        assert!(below.camera().expect("a camera").origin.y < 0.0, "premise");
        let style = OpticalPresentation::default();
        let mut state = sensed_state(&above.stone, CellState::Observer);
        optical.set_viewer_reflection(true);

        draw(&ui, &mut state, &above, [64, 48], &style);
        state.painter.settle();
        draw(&ui, &mut state, &above, [64, 48], &style);
        assert!(optical.get_pattern_ready());
        assert!(optical.get_pattern_from_above());

        draw(&ui, &mut state, &below, [64, 48], &style);
        assert!(!optical.get_pattern_from_above());
        assert!(!optical.get_pattern_ready());

        let mut waiting = State::new();
        let _open = hold_look(&mut waiting, &above.stone);
        draw(&ui, &mut waiting, &above, [64, 48], &style);
        assert!(!optical.get_pattern_ready());
        assert!(waiting.looking(), "the job is neither taken nor started again");
    });
}

#[test]
fn a_press_without_a_stone_says_why_and_the_next_beat_keeps_the_sentence() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let mut c = Controller::new();
        let optical = ui.global::<OpticalModel>();
        optical.set_enabled(true);
        ui.global::<SolidPreviewModel>().set_view_mode(1);
        let no_stone = "There is no solved stone to look at. Solve the design first.";
        let shows = |note: &str, c: &Controller| {
            assert_eq!(optical.get_pattern_note().as_str(), note);
            assert!(!optical.get_pattern_looking());
            assert!(!c.patterns.looking());
        };

        ui.global::<ViewportModel>().set_trace_stale(true);
        press_look(&ui, &mut c, &ctx);
        shows(no_stone, &c);
        tick_controller(&ui, &mut c, &ctx);
        shows(no_stone, &c);
        ui.global::<ViewportModel>().set_trace_stale(false);
        tick_controller(&ui, &mut c, &ctx);
        shows("", &c);
        RenderContext::lock(&ctx).material_unresolved =
            Some("Citrine X is not in the library.".to_owned());
        press_look(&ui, &mut c, &ctx);
        shows("Citrine X is not in the library.", &c);
    });
}

#[test]
fn a_beat_takes_the_look_where_the_map_is_off_hidden_waiting_or_refused() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let optical = ui.global::<OpticalModel>();
        let beat = |looked_at: RenderContext,
                    set: &dyn Fn(&mut Controller, &mut RenderContext)| {
            let mut c = Controller::new();
            let mut ctx = RenderContext::default();
            c.patterns
                .look_with(Ok(stone(&looked_at)), |stone, _| {
                    Ok(looked(stone, CellState::Lit))
                });
            c.patterns
                .running
                .as_mut()
                .expect("a job")
                .job
                .wait();
            set(&mut c, &mut ctx);
            tick_controller(&ui, &mut c, &Arc::new(Mutex::new(ctx)));
            assert!(!optical.get_pattern_looking());
            optical.get_pattern_sensed()
        };
        let view = |mode| ui.global::<SolidPreviewModel>().set_view_mode(mode);
        let refused = |c: &mut Controller, ctx: &mut RenderContext| {
            ctx.lighting_preset = LightingPreset::Aset;
            c.displayed = Some(Displayed {
                generation: ctx.scene_generation(),
                width: 64,
                height: 48,
            });
        };

        optical.set_enabled(false);
        assert!(beat(RenderContext::default(), &|_, _| {}), "off");
        optical.set_enabled(true);
        view(0);
        assert!(beat(RenderContext::default(), &|_, _| {}), "hidden");
        view(1);
        assert!(beat(RenderContext::default(), &|_, _| {}), "no frame");
        assert!(beat(RenderContext::default(), &refused), "refused");
        assert_eq!(optical.get_status().as_str(), "Unavailable");
        assert!(!beat(sapphire_ctx(), &refused), "another stone");
        assert!(
            beat(sapphire_ctx(), &|c, ctx| {
                refused(c, ctx);
                ctx.holds.camera_moving = true;
            }),
            "the stone is not read while the camera moves"
        );
    });
}

#[test]
fn a_beat_goes_on_for_a_hidden_look_and_a_released_window_is_not_woken() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup(&ui, &ctx);
        let handle = RenderContext::lock(&ctx).optical_overlay.handle.clone();
        let held = stone(&RenderContext::lock(&ctx));
        let open = handle
            .lock()
            .as_mut()
            .map(|c| hold_look(&mut c.patterns, &held))
            .expect("a controller");
        wake();
        pump(50);
        assert!(beat_runs());
        open.send(()).expect("the job waits");
        if let Some(running) = handle
            .lock()
            .as_mut()
            .and_then(|c| c.patterns.running.as_mut())
        {
            running.job.wait();
        }
        pump(50);
        assert!(!beat_runs());
        assert!(ui.global::<OpticalModel>().get_pattern_sensed());
        crate::gui::window_local::release_all();
        wake();
        assert!(!beat_runs());
    });
}
