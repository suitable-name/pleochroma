//! The handlers of the window over a planner that a test fills in.

use super::{
    CACHED_VIEW_MASK_TEXT, fit_export::write_report, masks_done, photos::file_picked,
    refresh_from_planner,
};
use crate::{
    RoughColourWindow,
    gui::rough_colour::wizard::{
        brush::BrushMode,
        compare::fixtures::sample_fit,
        fitwork::FitOutput,
        host::{Host, refuse_while_busy, spawn_job},
        state::{ShownFit, State},
        steps::Step,
        test_fixtures::{
            Planner, context, fitted_state, image, one_zone, ready_state, shown_fit_state,
            two_view_rig, wizard,
        },
        view_model::push_all,
        work::{BacklightChoice, Calibration, CameraChoice, PreparedView, build_calibration},
    },
};
use pleochroma::color::led::LedKind;
use pleochroma_cut_core::rough_plan::photometry::flag;
use pleochroma_cut_ui_units::{Calls, keys, on_ui_thread, pump};
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

mod inputs;

const GONE: &str = "The Rough Planner no longer holds this rough. Open the wizard again.";

/// A fit for saved plan 7 of rough 1, with its one zone.
fn worked_state() -> State {
    let mut state = fitted_state();
    state.context = Some(context(1, Some(7)));
    state.geometry = state.fit_output().map(|output| output.zoned.clone());
    state
}

/// The work of the earlier rough is gone, the planner's rough is taken and `error` is shown.
fn expect_cleared(host: &Host, error: &str, mesh_id: Option<u64>) {
    assert_eq!(host.window.get_error_text().as_str(), error);
    let state = host.state.borrow();
    assert!(state.fit.is_none() && state.geometry.is_none() && state.job.is_none());
    assert_eq!(state.context.as_ref().map(|c| c.mesh_id), mesh_id);
}

#[test]
fn accept_over_another_rough_is_refused_and_the_app_runs_on() {
    on_ui_thread(|| {
        let planner = Planner::default();
        let host = wizard(&planner, worked_state());
        host.window.invoke_accept_result();
        expect_cleared(&host, GONE, None);

        planner.context.replace(Some(context(2, None)));
        let host = wizard(&planner, worked_state());
        host.window.invoke_accept_result();
        expect_cleared(
            &host,
            "The rough in the Rough Planner changed since the fit. Fit the new rough, then accept.",
            Some(2),
        );

        // Opening the window refreshes without a reason: nothing is said.
        let host = wizard(&Planner::default(), worked_state());
        refresh_from_planner(&host, None);
        expect_cleared(&host, "", None);
    });
}

#[test]
fn accept_without_a_saved_plan_or_a_fit_asks_for_the_plan() {
    on_ui_thread(|| {
        const SAVE: &str = "Save the plan in the Rough Planner first, then accept.";
        let planner = Planner::default();
        planner.context.replace(Some(context(1, None)));
        let mut state = worked_state();
        state.context = Some(context(1, None));
        let host = wizard(&planner, state);
        host.window.invoke_accept_result();
        assert_eq!(host.window.get_error_text().as_str(), SAVE);
        assert!(host.state.borrow().fit.is_some());
        assert!(host.state.borrow().job.is_none());

        planner.context.replace(Some(context(1, Some(7))));
        let mut state = worked_state();
        state.fit = None;
        let host = wizard(&planner, state);
        host.window.invoke_accept_result();
        assert_eq!(host.window.get_error_text().as_str(), SAVE);
        assert!(host.state.borrow().job.is_none());
    });
}

#[test]
fn a_step_change_looks_at_the_plan_first() {
    on_ui_thread(|| {
        const REPLACED: &str = "The Rough Planner now shows another plan, so the fit and zones of the earlier plan were cleared.";
        let planner = Planner::default();
        planner.context.replace(Some(context(1, Some(7))));
        let mut state = worked_state();
        state.show_fit(ShownFit {
            output: Arc::new(FitOutput::from_stored(one_zone(), sample_fit())),
            accepted: true,
        });
        state.step = Step::Accept;
        let host = wizard(&planner, state);
        let step = || host.state.borrow().step;

        host.window.invoke_go_step(6);
        assert_eq!(step(), Step::Compare);
        assert_eq!(host.window.get_error_text().as_str(), "");

        host.window.invoke_go_step(3);
        assert_eq!(step(), Step::Compare);

        planner.context.replace(Some(context(1, None)));
        host.window.invoke_go_step(6);
        assert_eq!(step(), Step::Checklist);
        {
            let state = host.state.borrow();
            assert!(state.fit.is_none() && state.geometry.is_none());
        }
        assert_eq!(host.window.get_error_text().as_str(), REPLACED);

        host.window.invoke_go_step(-1);
        assert_eq!(step(), Step::Checklist);
        assert_eq!(host.window.get_error_text().as_str(), REPLACED);
    });
}

#[test]
fn a_step_change_is_refused_while_a_step_runs() {
    on_ui_thread(|| {
        const BUSY: &str = "A step is still running. Wait for it or press Cancel, then change this.";
        let mut state = shown_fit_state();
        state.step = Step::Compare;
        let host = wizard(&Planner::default(), state);
        push_all(&host);
        assert!(
            host.state
                .borrow_mut()
                .begin_job(5, Arc::new(AtomicBool::new(false)))
        );
        let w = &host.window;
        let message = w.global::<crate::MessageModel>();
        let step = || host.state.borrow().step;
        let presses: [&dyn Fn(); 4] = [
            &|| w.invoke_add_zones_from_prompt(),
            &|| w.invoke_go_step(0),
            &|| w.invoke_next(),
            &|| w.invoke_back(),
        ];
        for (index, press) in presses.into_iter().enumerate() {
            // A warning that is still on screen is not posted a second time.
            message.invoke_dismiss_newest();
            assert_eq!(message.get_text(), "", "press {index}");
            press();
            assert_eq!(step(), Step::Compare, "press {index}");
            assert_eq!(message.get_text(), BUSY, "press {index}");
        }

        host.state.borrow_mut().job = None;
        w.invoke_back();
        assert_eq!(step(), Step::Fit);
    });
}

/// `state` with the rigs "test" and "Cube", the first one in use.
fn two_rigs(mut state: State) -> State {
    let mut second = two_view_rig();
    second.name = "Cube".to_owned();
    state.rigs = vec![two_view_rig(), second];
    state.rig_index = Some(0);
    state
}

/// The fit of [`worked_state`] and a brush mark on view 0, with two rigs.
fn marked_state() -> State {
    let mut state = two_rigs(worked_state());
    if let Some(view) = state.prepared[0].as_mut().map(Arc::make_mut) {
        view.paint([0.5, 0.5], 0.75, BrushMode::Exclude);
    }
    state
}

fn has_view(host: &Host) -> bool {
    host.state.borrow().prepared[0].is_some()
}

#[test]
fn the_rig_in_use_changes_nothing_and_another_one_asks() {
    on_ui_thread(|| {
        let planner = Planner::default();
        let host = wizard(&planner, marked_state());
        for index in [0, -1, 7] {
            host.window.invoke_rig_selected(index);
            assert!(has_view(&host), "pick {index}");
            assert!(!host.window.get_question_open(), "pick {index}");
            assert_eq!(host.window.get_rig_index(), 0, "pick {index}");
        }
        host.window.invoke_rig_selected(1);
        assert!(host.window.get_question_open());
        assert_eq!(
            host.window.get_question_heading().as_str(),
            "Change the Camera Rig?"
        );
        assert!(has_view(&host));
        host.window.invoke_question_kept();
        assert!(!host.window.get_question_open());
        assert!(has_view(&host));
        assert_eq!(host.window.get_rig_index(), 0);
        host.window.invoke_rig_selected(1);
        host.window.invoke_question_accepted();
        assert!(!host.window.get_question_open());
        assert_eq!(host.state.borrow().rig_index, Some(1));
        assert!(!has_view(&host));

        // Without a mark and without a fit the rig is taken at once.
        let host = wizard(&planner, two_rigs(ready_state()));
        host.window.invoke_rig_selected(1);
        assert!(!host.window.get_question_open());
        assert_eq!(host.state.borrow().rig_index, Some(1));

        // With no question open the answers do nothing.
        let mut view = PreparedView::from_cache(0, "A", image(4, 3));
        view.paint([0.5, 0.5], 0.75, BrushMode::Exclude);
        host.state.borrow_mut().prepared[0] = Some(Arc::new(view));
        host.window.invoke_question_accepted();
        host.window.invoke_question_kept();
        assert!(has_view(&host));
        assert_eq!(host.state.borrow().rig_index, Some(1));
        assert!(!host.window.get_question_open());
    });
}

#[test]
fn the_lists_keep_the_file_and_apply_names_what_is_missing() {
    on_ui_thread(|| {
        const CAMERA: &str = "Choose the camera file first (Choose File... under CAMERA).";
        const BACKLIGHT: &str =
            "Choose the backlight file first (Choose File... under BACKLIGHT).";
        let host = wizard(&Planner::default(), State::new());
        let error = || host.window.get_error_text().to_string();
        let camera = || host.state.borrow().camera.clone();
        let camera_list = || {
            (
                host.window.get_camera_index(),
                host.window.get_camera_file_text().to_string(),
            )
        };

        host.window.invoke_apply_calibration();
        assert_eq!(
            error(),
            "Prepare the photos first: the white frames set the backlight."
        );
        assert!(host.state.borrow().job.is_none());

        let mut view = PreparedView::from_cache(0, "view", image(4, 3));
        view.white_rgb = Some([1.0; 3]);
        host.state.borrow_mut().prepared = vec![Some(Arc::new(view))];

        host.window.invoke_camera_selected(1);
        assert_eq!(camera(), CameraChoice::Curves(None));
        assert_eq!(camera_list(), (1, String::new()));
        host.window.invoke_apply_calibration();
        assert_eq!(error(), CAMERA);
        assert!(host.state.borrow().job.is_none());

        host.state.borrow_mut().camera = CameraChoice::Curves(Some("c.csv".into()));
        host.window.invoke_camera_selected(2);
        assert_eq!(camera(), CameraChoice::Filters(Some("c.csv".into())));
        assert_eq!(camera_list(), (2, "c.csv".to_owned()));

        host.window.invoke_camera_selected(0);
        assert_eq!(camera(), CameraChoice::Fallback);
        assert_eq!(camera_list(), (0, String::new()));

        host.window.invoke_backlight_selected(2);
        assert_eq!(host.state.borrow().backlight, BacklightChoice::Csv(None));
        assert_eq!(host.window.get_backlight_index(), 2);
        assert_eq!(host.window.get_backlight_file_text().as_str(), "");
        host.window.invoke_apply_calibration();
        assert_eq!(error(), BACKLIGHT);
        assert!(host.state.borrow().job.is_none());
    });
}

/// The state of a calibration made with the LED kind B3.
fn led_state() -> State {
    let mut state = State::new();
    state.backlight = BacklightChoice::Led(LedKind::B3);
    state.calibration = Some(batch_calibration());
    state
}

fn batch_calibration() -> Calibration {
    build_calibration(
        &CameraChoice::Fallback,
        &BacklightChoice::Led(LedKind::B3),
        [1.0; 3],
        None,
    )
    .expect("the fallback calibration needs no file")
}

#[test]
fn the_picked_led_kind_stays_and_reaches_the_calibration() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), led_state());
        push_all(&host);
        let b5 = i32::try_from(
            LedKind::ALL
                .iter()
                .position(|kind| *kind == LedKind::B5)
                .expect("B5 is a kind"),
        )
        .expect("a short list");
        let shown = |host: &Host| {
            assert_eq!(host.window.get_led_index(), b5);
            let state = host.state.borrow();
            assert_eq!(state.led, LedKind::B5);
            assert_eq!(state.backlight, BacklightChoice::Led(LedKind::B5));
        };
        assert!(host.window.get_calibration_rows().row_count() > 0);

        host.window.invoke_led_selected(b5);
        shown(&host);
        assert!(host.state.borrow().calibration.is_none());
        assert_eq!(host.window.get_calibration_rows().row_count(), 0);
        host.window.invoke_go_step(0);
        shown(&host);
        host.window.invoke_led_selected(99);
        shown(&host);
        host.window.invoke_led_selected(-1);
        shown(&host);
        host.state.borrow_mut().calibration = Some(batch_calibration());
        host.window.invoke_led_selected(b5);
        shown(&host);
        assert!(host.state.borrow().calibration.is_some());
    });
}

#[test]
fn the_led_list_tells_the_program() {
    on_ui_thread(|| {
        let w = RoughColourWindow::new().expect("the wizard window");
        w.set_step(2);
        w.set_backlight_index(1);
        let names: Vec<SharedString> = ["a", "b", "c"].into_iter().map(SharedString::from).collect();
        w.set_led_names(ModelRc::new(VecModel::from(names)));
        let calls = Calls::<i32>::default();
        w.on_led_selected(calls.sink());
        w.show().expect("a window");

        let mut got = Vec::new();
        for _ in 0..40 {
            keys(&w, "Tab");
            keys(&w, "Down");
            // Down on the list before it chooses another source and hides the LED list.
            w.set_backlight_index(1);
            got = calls.take();
            if !got.is_empty() {
                break;
            }
        }
        assert_eq!(got, [1]);
    });
}

/// One press on the wizard.
type Press<'a> = &'a dyn Fn(&Rc<Host>);

#[test]
fn a_press_during_a_step_is_answered_and_starts_nothing() {
    on_ui_thread(|| {
        const BUSY: &str = "A step is still running. Wait for it or press Cancel, then change this.";
        let dir = tempfile::tempdir().expect("a folder");
        let folder = dir.path().to_path_buf();
        let presses: [Press<'_>; 5] = [
            &|host| host.window.invoke_accept_result(),
            &|host| host.window.invoke_clear_trace_cache(),
            &|host| host.window.invoke_clear_brush(),
            &|host| write_report(host, folder.clone()),
            &|host| {
                spawn_job(host, "x", |_, _| Ok::<(), String>(()), |_, _| {});
            },
        ];
        for (index, press) in presses.into_iter().enumerate() {
            let planner = Planner::default();
            planner.context.replace(Some(context(1, Some(7))));
            let mut state = fitted_state();
            state.context = Some(context(1, Some(7)));
            let flag = Arc::new(AtomicBool::new(false));
            assert!(state.begin_job(5, Arc::clone(&flag)));
            let host = wizard(&planner, state);
            let busy_text = host.window.get_busy_text();

            press(&host);

            let message = host.window.global::<crate::MessageModel>();
            assert_eq!(message.get_text(), BUSY, "press {index}");
            assert_eq!(message.get_kind(), "warning", "press {index}");
            assert_eq!(host.state.borrow().job.as_ref().map(|j| j.ticket), Some(5));
            assert!(!flag.load(Ordering::Relaxed), "press {index}");
            assert_eq!(host.window.get_busy_text(), busy_text, "press {index}");
        }
        assert_eq!(
            std::fs::read_dir(dir.path()).expect("the folder").count(),
            0
        );

        let host = wizard(&Planner::default(), State::new());
        assert!(!refuse_while_busy(&host));
        assert_eq!(host.window.global::<crate::MessageModel>().get_text(), "");
    });
}

/// Modes, clicks and buttons that change nothing keep the fit and Compare open; one that does
/// closes both.
#[test]
fn a_click_without_effect_leaves_compare_open() {
    on_ui_thread(|| {
        let mut state = ready_state();
        for files in state.files.iter_mut().take(2) {
            files.stone = Some("stone.png".into());
            files.white = vec!["white.png".into()];
        }
        state.fit = fitted_state().fit;
        state.step = Step::Masks;
        let host = wizard(&Planner::default(), state);
        push_all(&host);
        let w = &host.window;
        let fit_there = || host.state.borrow().fit.is_some();
        let compare_open = || w.get_step_ok().row_data(6);

        for mode in [0, 2] {
            w.set_brush_mode(mode);
            w.invoke_canvas_clicked(0.5, 0.5);
            assert!(fit_there(), "mode {mode}");
            assert_eq!(compare_open(), Some(true), "mode {mode}");
        }
        w.set_brush_mode(1);
        w.invoke_canvas_clicked(2.0, 0.5);
        assert!(fit_there(), "outside the picture");
        assert_eq!(compare_open(), Some(true));
        w.invoke_canvas_clicked(0.5, 0.5);
        assert!(!fit_there(), "excluded");
        assert_eq!(compare_open(), Some(false));
        assert!(w.get_mask_text().ends_with("your brush 100 %"));

        host.state.borrow_mut().prepared[0] =
            Some(Arc::new(PreparedView::from_cache(0, "A", image(4, 3))));
        w.set_brush_mode(1);
        let refused = |press: &dyn Fn()| {
            w.set_error_text("".into());
            press();
            assert_eq!(w.get_error_text().as_str(), CACHED_VIEW_MASK_TEXT);
            let state = host.state.borrow();
            let view = state.prepared[0].as_ref().expect("view 0");
            assert_eq!(view.masks.user().clear_count(), 12);
        };
        refused(&|| w.invoke_canvas_clicked(0.5, 0.5));
        refused(&|| w.invoke_clear_brush());

        host.state.borrow_mut().fit = fitted_state().fit;
        push_all(&host);
        w.invoke_surface_selected(0);
        assert!(fit_there(), "the active pill");
        w.invoke_clear_windows();
        assert!(fit_there(), "no window to clear");
        w.invoke_surface_selected(2);
        assert!(!fit_there());
        assert_eq!(compare_open(), Some(false));
    });
}

/// The refusal of a click while a step runs comes with its sentence, and the same click paints
/// once the step is over.
#[test]
fn a_click_during_a_step_is_refused_with_the_reason() {
    on_ui_thread(|| {
        const BUSY: &str = "A step is still running. Wait for it or press Cancel, then change this.";
        let mut state = ready_state();
        state.step = Step::Masks;
        assert!(state.begin_job(5, Arc::new(AtomicBool::new(false))));
        let host = wizard(&Planner::default(), state);
        push_all(&host);
        let w = &host.window;
        w.set_brush_mode(1);
        let painted = || {
            let state = host.state.borrow();
            state.prepared[0]
                .as_ref()
                .map(|view| view.masks.user().count(flag::USER))
        };

        w.invoke_canvas_clicked(0.5, 0.5);
        assert_eq!(painted(), Some(0));
        assert_eq!(w.global::<crate::MessageModel>().get_text(), BUSY);

        host.state.borrow_mut().job = None;
        w.invoke_canvas_clicked(0.5, 0.5);
        assert_eq!(painted(), Some(12));
    });
}

#[test]
fn a_click_with_a_small_radius_paints_a_window() {
    on_ui_thread(|| {
        let mut state = ready_state();
        let white_frame = state.prepared[0]
            .as_ref()
            .and_then(|view| view.white_frame.clone());
        let mut view = PreparedView::from_cache(0, "A", image(20, 20));
        view.white_frame = white_frame;
        view.triangles = (0..400).collect();
        view.triangles[0] = u32::MAX;
        state.prepared[0] = Some(Arc::new(view));
        state.step = Step::Surfaces;
        let host = wizard(&Planner::default(), state);
        let w = &host.window;
        w.set_brush_radius_text("0.5".into());

        for (mode, windows) in [(0, 0), (1, 4), (2, 0)] {
            w.set_paint_mode(mode);
            w.invoke_canvas_clicked(0.15, 0.15);
            assert_eq!(host.state.borrow().windows.len(), windows, "mode {mode}");
            if mode == 1 {
                assert!(w.get_windows_text().starts_with("4 faces"));
            }
        }
    });
}

#[test]
fn the_photo_step_shows_the_refused_frame() {
    on_ui_thread(|| {
        let mut state = State::new();
        state.files[0].white = vec!["w.png".into(); 32];
        state.active_view = 1;
        let host = wizard(&Planner::default(), state);
        let epoch = host.state.borrow().input_epoch;
        file_picked(&host, 0, 1, "x.png".into());
        assert_eq!(
            host.window.get_error_text().as_str(),
            "This view already has 32 white frames. Press Clear to start again."
        );
        {
            let state = host.state.borrow();
            assert_eq!(state.files[0].white.len(), 32);
            assert_eq!((state.input_epoch, state.active_view), (epoch, 1));
        }
        file_picked(&host, 0, 2, "d.png".into());
        let state = host.state.borrow();
        assert_eq!(state.files[0].dark.len(), 1);
        assert_eq!(state.active_view, 0);
    });
}

#[test]
fn the_field_shows_the_band_in_effect() {
    on_ui_thread(|| {
        const RANGE: &str = "The edge band must be a whole number of pixels from 0 to 20.";
        let host = wizard(&Planner::default(), State::new());
        let w = &host.window;
        let band = || host.state.borrow().edge_band_px;
        for (typed, stored, error) in [
            ("abc", 3, RANGE),
            ("500", 3, RANGE),
            ("-4", 3, RANGE),
            ("8", 8, ""),
        ] {
            w.set_edge_band_text(typed.into());
            w.invoke_typed_committed();
            assert_eq!(band(), stored, "{typed}");
            assert_eq!(w.get_edge_band_text().as_str(), typed, "{typed}");
            assert_eq!(w.get_error_text().as_str(), error, "{typed}");
        }

        let host = wizard(&Planner::default(), ready_state());
        let w = &host.window;
        w.set_edge_band_text("8".into());
        masks_done(&host, 8, Err("Cancelled.".into()));
        assert_eq!(w.get_error_text().as_str(), "Cancelled.");
        assert_eq!(w.get_edge_band_text().as_str(), "3");

        w.set_edge_band_text("8".into());
        masks_done(&host, 8, Ok(Vec::new()));
        assert_eq!(host.state.borrow().edge_band_px, 8);
        assert_eq!(w.get_edge_band_text().as_str(), "8");
    });
}

#[test]
fn enter_does_not_confirm_the_rig_question() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), marked_state());
        host.window.show().expect("a window");
        host.window.invoke_rig_selected(1);
        pump(0);
        keys(&host.window, "Return");
        assert!(host.window.get_question_open());
        assert!(has_view(&host));
        keys(&host.window, "Escape");
        assert!(!host.window.get_question_open());
        assert!(has_view(&host));
    });
}
