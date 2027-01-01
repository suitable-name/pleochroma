//! The typed numbers in the window: every action takes them first, and every field shows what
//! the state holds.

use super::{ready_to_start, settled};
use crate::{
    MessageModel,
    gui::rough_colour::wizard::{
        actions::masks_done,
        fitwork::SurfaceChoice,
        host::Host,
        state::{Job, State},
        steps::Step,
        test_fixtures::{
            Planner, cylinder_state, fitted_state, ready_state, wizard,
        },
        view_model,
        zone_rows::{ShapeKind, default_shape},
    },
};
use glam::DVec3;
use pleochroma::optics::zoning::ZoneShape;
use pleochroma_cut_core::rough_plan::{
    colour_fit::zones::{ZoneParameter, ZoneSuggestion},
    photometry::flag,
};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::{ComponentHandle as _, Model as _};
use std::{rc::Rc, sync::Arc};

const NOT_A_NUMBER: &str = "The softness is not a number.";

fn job() -> Job {
    Job {
        ticket: 1,
        cancel: Arc::default(),
        epoch: 0,
    }
}

fn suggestion() -> ZoneSuggestion {
    ZoneSuggestion {
        shape: default_shape(ShapeKind::Cylinder, DVec3::ZERO, 12.0),
        score: 0.5,
        views_supporting: 2,
        rms_mm: 0.1,
        boundary_points: 10,
        labels: [0, 1],
        target_label: 0,
        target_centre: [0.0; 3],
    }
}

/// The Fit step with every step before it open: one cylinder, a suggestion and a mark.
fn stocked() -> State {
    let mut state = ready_state();
    for files in state.files.iter_mut().take(2) {
        files.stone = Some("stone.png".into());
        files.white.push("white.png".into());
    }
    state.geometry = cylinder_state().geometry;
    state.selected_zone = 1;
    state.step = Step::Fit;
    state.suggestions = vec![suggestion()];
    state.marks.resize(2);
    state.marks.click(0, [1.0, 2.0]);
    state
}

fn dump(state: &State) -> String {
    format!(
        "{:?}",
        (
            state.step,
            &state.geometry,
            &state.locks,
            state.zone_undo.len(),
            state.selected_zone,
            &state.camera,
            &state.backlight,
            state.surface,
            &state.marks,
            state.job.is_some(),
            state.suggestions.len()
        )
    )
}

fn softness(host: &Host) -> f32 {
    host.state
        .borrow()
        .geometry
        .as_ref()
        .map_or(0.0, |geometry| geometry.boundary_softness_mm)
}

fn radii(host: &Host) -> (f64, f64) {
    match host.state.borrow().geometry.as_ref().map(|g| &g.zones[0].shape) {
        Some(ZoneShape::CoaxialCylinder { r_in, r_out, .. }) => (*r_in, *r_out),
        _ => panic!("a cylinder"),
    }
}

fn rows(host: &Host) -> Vec<String> {
    host.window
        .get_param_rows()
        .iter()
        .map(|row| row.value.to_string())
        .collect()
}

#[test]
fn the_softness_field_follows_undo_a_restored_plan_and_another_plan() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), cylinder_state());
        let w = &host.window;
        w.set_softness_text("0.5".into());
        w.invoke_typed_committed();
        w.invoke_undo_zone_edit();
        assert_eq!(w.get_softness_text().as_str(), "0");

        if let Some(geometry) = host.state.borrow_mut().geometry.as_mut() {
            geometry.boundary_softness_mm = 0.3;
        }
        view_model::push_all(&host);
        assert_eq!(w.get_softness_text().as_str(), "0.3");

        host.state.borrow_mut().forget_zones();
        view_model::push_all(&host);
        assert_eq!(w.get_softness_text().as_str(), "0");

        w.set_softness_text("0.7".into());
        w.invoke_undo_zone_edit();
        assert_eq!(w.get_softness_text().as_str(), "0");
        assert_eq!(w.get_error_text().as_str(), "");
    });
}

/// A press on the window.
type Press = fn(&crate::RoughColourWindow);

/// Every action of the window that takes the typed numbers first.
fn presses() -> [Press; 27] {
    [
        |w| w.invoke_go_step(4),
        |w| w.invoke_next(),
        |w| w.invoke_back(),
        |w| w.invoke_add_zones_from_prompt(),
        |w| w.invoke_undo_zone_edit(),
        |w| w.invoke_add_zone(0),
        |w| w.invoke_remove_zone(1),
        |w| w.invoke_select_zone(0),
        |w| w.invoke_toggle_lock(1),
        |w| w.invoke_accept_suggestion(0),
        |w| w.invoke_accept_result(),
        |w| w.invoke_export_report(),
        |w| w.invoke_camera_selected(1),
        |w| w.invoke_backlight_selected(1),
        |w| w.invoke_led_selected(1),
        |w| w.invoke_pick_camera_file(),
        |w| w.invoke_pick_backlight_file(),
        |w| w.invoke_surface_selected(1),
        |w| w.invoke_marks_undo(),
        |w| w.invoke_marks_clear(),
        |w| w.invoke_start_fit(),
        |w| w.invoke_refine(),
        |w| w.invoke_suggest_zones(),
        |w| w.invoke_marks_fit(),
        |w| w.invoke_prepare(),
        |w| w.invoke_apply_calibration(),
        |w| {
            w.set_mark_mode(true);
            w.invoke_canvas_clicked(0.5, 0.5);
        },
    ]
}

/// An accepted press and what shows that it happened.
type Effect = (Press, fn(&State) -> bool);

#[test]
fn every_action_takes_the_typed_numbers_first_or_stops() {
    on_ui_thread(|| {
        for (row, press) in presses().into_iter().enumerate() {
            let host = wizard(&Planner::default(), stocked());
            host.window.set_softness_text("abc".into());
            let before = dump(&host.state.borrow());
            press(&host.window);
            assert_eq!(dump(&host.state.borrow()), before, "row {row}");
            assert!(host.state.borrow().job.is_none(), "row {row}");
            assert_eq!(
                host.window.get_error_text().as_str(),
                NOT_A_NUMBER,
                "row {row}"
            );
            assert_eq!(host.window.get_softness_text().as_str(), "abc", "row {row}");
        }

        let effects: [Effect; 7] = [
            (|w| w.invoke_go_step(4), |s| s.step == Step::Surfaces),
            (
                |w| w.invoke_add_zone(0),
                |s| s.geometry.as_ref().is_some_and(|g| g.zones.len() == 2),
            ),
            (|w| w.invoke_select_zone(0), |s| s.selected_zone == 0),
            (
                |w| w.invoke_toggle_lock(1),
                |s| s.locks.is_locked(1, ZoneParameter::ROut),
            ),
            (
                |w| w.invoke_remove_zone(1),
                |s| s.geometry.as_ref().is_some_and(|g| g.zones.is_empty()),
            ),
            (
                |w| w.invoke_marks_clear(),
                |s| s.marks.polylines().is_empty(),
            ),
            (
                |w| w.invoke_surface_selected(1),
                |s| matches!(s.surface, SurfaceChoice::Frosted(_)),
            ),
        ];
        for (row, (press, happened)) in effects.into_iter().enumerate() {
            let host = wizard(&Planner::default(), stocked());
            host.window.set_softness_text("0.5".into());
            press(&host.window);
            assert!((softness(&host) - 0.5).abs() < f32::EPSILON, "row {row}");
            assert_eq!(host.window.get_error_text().as_str(), "", "row {row}");
            assert!(happened(&host.state.borrow()), "row {row}");
        }
    });
}

#[test]
fn an_action_that_starts_a_step_waits_for_the_running_one() {
    on_ui_thread(|| {
        const BUSY: &str = "A step is still running. Wait for it or press Cancel, then change this.";
        let host = wizard(&Planner::default(), stocked());
        host.state.borrow_mut().job = Some(job());
        host.window.set_softness_text("0.5".into());
        let message = || host.window.global::<MessageModel>().get_text();

        assert!(!ready_to_start(&host));
        assert_eq!(message(), BUSY);
        assert!(softness(&host).abs() < f32::EPSILON);

        assert!(settled(&host));
        assert!(softness(&host).abs() < f32::EPSILON);
        assert_eq!(host.window.get_error_text().as_str(), "");

        host.window.invoke_typed_committed();
        assert!(softness(&host).abs() < f32::EPSILON);
        assert_eq!(message(), BUSY);

        host.state.borrow_mut().job = None;
        assert!(ready_to_start(&host));
        assert!((softness(&host) - 0.5).abs() < f32::EPSILON);
        assert_eq!(host.state.borrow().zone_undo.len(), 1);
    });
}

/// The controls are off while a step runs; the refusal behind them stays.
#[test]
fn the_refusal_behind_the_control_stays() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), stocked());
        host.state.borrow_mut().job = Some(job());
        let before = dump(&host.state.borrow());
        let w = &host.window;
        w.set_mark_mode(true);
        w.invoke_marks_undo();
        w.invoke_marks_clear();
        w.invoke_toggle_lock(0);
        w.invoke_canvas_clicked(0.5, 0.5);
        assert_eq!(dump(&host.state.borrow()), before);
        assert_eq!(
            w.global::<MessageModel>().get_text(),
            "A step is still running. Wait for it or press Cancel, then change this."
        );
    });
}

/// The chosen zone is the one marked row, and its numbers are shown; the base zone has none.
#[test]
fn choosing_a_row_shows_its_numbers() {
    on_ui_thread(|| {
        let mut state = cylinder_state();
        state
            .add_zone(default_shape(ShapeKind::Slab, DVec3::ZERO, 12.0))
            .expect("room for a slab");
        let host = wizard(&Planner::default(), state);
        view_model::push_all(&host);
        let w = &host.window;
        let selected = || -> Vec<bool> { w.get_zone_rows().iter().map(|row| row.selected).collect() };
        for (index, rows, numbers) in [
            (2, [false, false, true], 2),
            (0, [true, false, false], 0),
            (-1, [true, false, false], 0),
        ] {
            w.invoke_select_zone(index);
            assert_eq!(selected(), rows, "{index}");
            assert_eq!(w.get_param_rows().row_count(), numbers, "{index}");
        }
    });
}

#[test]
fn a_good_commit_clears_the_error_line() {
    on_ui_thread(|| {
        let mut state = stocked();
        state.fit = fitted_state().fit;
        let host = wizard(&Planner::default(), state);
        view_model::push_all(&host);
        let w = &host.window;
        let commit = |text: &str| {
            w.set_softness_text(text.into());
            w.invoke_typed_committed();
        };

        commit("abc");
        assert_eq!(w.get_error_text().as_str(), NOT_A_NUMBER);
        assert_eq!(w.get_softness_text().as_str(), "abc");
        assert!(host.state.borrow().fit.is_some());
        assert_eq!(w.get_step_ok().row_data(6), Some(true));

        commit("0.4");
        assert_eq!(w.get_error_text().as_str(), "");
        assert!((softness(&host) - 0.4).abs() < f32::EPSILON);
        assert!(host.state.borrow().fit.is_none());
        assert_eq!(w.get_step_ok().row_data(6), Some(false));

        commit("-2");
        assert_eq!(
            w.get_error_text().as_str(),
            "The softness must not be negative."
        );
        assert_eq!(w.get_softness_text().as_str(), "-2");
        assert!((softness(&host) - 0.4).abs() < f32::EPSILON);
    });
}

#[test]
fn a_number_typed_without_enter_is_used_by_the_next_action() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), cylinder_state());
        view_model::push_all(&host);
        let w = &host.window;

        w.invoke_param_edited(1, "6".into());
        assert_eq!(rows(&host)[1], "6");
        assert_eq!(radii(&host), (0.0, 3.0));

        w.invoke_toggle_lock(0);
        assert_eq!(radii(&host), (0.0, 6.0));
        assert_eq!(rows(&host)[1], "6");
        assert!(w.get_param_rows().row_data(0).expect("row 0").locked);
        let summary = w.get_zone_rows().row_data(1).expect("zone 1").summary;
        assert!(summary.contains('6'), "{summary}");

        w.invoke_param_edited(1, "abc".into());
        w.invoke_start_fit();
        assert!(host.state.borrow().job.is_none());
        let error = w.get_error_text();
        assert!(error.starts_with("Outer Radius (mm):"), "{error}");
        assert_eq!(rows(&host)[1], "abc");

        let before = rows(&host);
        w.invoke_param_edited(7, "1".into());
        w.invoke_param_edited(-1, "1".into());
        assert_eq!(rows(&host), before);
    });
}

#[test]
fn a_refused_number_stays_beside_its_sentence() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), cylinder_state());
        view_model::push_all(&host);
        let w = &host.window;

        w.invoke_param_edited(0, "5".into());
        w.invoke_param_edited(1, "4".into());
        w.invoke_typed_committed();
        assert_eq!(radii(&host), (0.0, 4.0));
        assert_eq!(rows(&host), ["5", "4"]);
        let name = w.get_param_rows().row_data(0).expect("row 0").name;
        let error = w.get_error_text();
        assert!(error.starts_with(name.as_str()), "{error}");
        assert!(error.contains("The zone edit was refused: "), "{error}");

        w.invoke_param_edited(1, "8".into());
        w.invoke_typed_committed();
        assert_eq!(radii(&host), (5.0, 8.0));
        assert_eq!(rows(&host), ["5", "8"]);
        assert_eq!(w.get_error_text().as_str(), "");
    });
}

#[test]
fn frosted_fixed_takes_the_number_on_screen() {
    on_ui_thread(|| {
        let mut state = ready_state();
        state.step = Step::Surfaces;
        let host = wizard(&Planner::default(), state);
        let w = &host.window;
        let surface = || host.state.borrow().surface;

        w.invoke_surface_selected(1);
        w.set_roughness_text("0.45".into());
        w.invoke_surface_selected(0);
        w.invoke_surface_selected(1);
        assert_eq!(surface(), SurfaceChoice::Frosted(0.45));
        assert_eq!(w.get_roughness_text().as_str(), "0.45");

        w.set_roughness_text("abc".into());
        w.invoke_surface_selected(2);
        w.invoke_next();
        assert_eq!(surface(), SurfaceChoice::Frosted(0.45));
        assert_eq!(w.get_surface_index(), 1);
        assert_eq!(host.state.borrow().step, Step::Surfaces);
        assert_eq!(
            w.get_error_text().as_str(),
            "The roughness is not a number."
        );
    });
}

/// Painting and clearing show the number fields again: a typed number is taken before, and a
/// refused one stops the press and stays.
#[test]
fn painting_and_clearing_take_the_typed_numbers_first() {
    on_ui_thread(|| {
        let mut state = ready_state();
        state.step = Step::Surfaces;
        state.windows.insert(7);
        if let Some(view) = state.prepared[0].as_mut().map(Arc::make_mut) {
            view.paint(
                [0.5, 0.5],
                0.75,
                crate::gui::rough_colour::wizard::brush::BrushMode::Exclude,
            );
        }
        let host = wizard(&Planner::default(), state);
        let w = &host.window;
        let windows = || host.state.borrow().windows.len();

        w.invoke_surface_selected(1);
        w.set_roughness_text("abc".into());
        w.invoke_clear_windows();
        w.set_paint_mode(1);
        w.invoke_canvas_clicked(0.5, 0.5);
        assert_eq!(windows(), 1);
        assert_eq!(w.get_roughness_text().as_str(), "abc");
        assert_eq!(
            w.get_error_text().as_str(),
            "The roughness is not a number."
        );

        w.set_roughness_text("0.45".into());
        w.invoke_clear_windows();
        assert_eq!(windows(), 0);
        assert_eq!(host.state.borrow().surface, SurfaceChoice::Frosted(0.45));
        assert_eq!(w.get_roughness_text().as_str(), "0.45");

        w.set_edge_band_text("50".into());
        w.invoke_clear_brush();
        assert_eq!(w.get_edge_band_text().as_str(), "50");
        let error = w.get_error_text();
        assert!(error.contains("from 0 to 20"), "{error}");
        let state = host.state.borrow();
        let view = state.prepared[0].as_ref().expect("view 0");
        assert!(view.masks.user().has(0, 0, flag::USER));
    });
}

/// Nothing here waits for a job: no answer lands without an event loop.
#[test]
fn a_new_band_waits_for_its_masks_and_a_refused_one_stays_in_the_field() {
    fn commit_band(host: &Rc<Host>, band: &str) {
        host.window.set_edge_band_text(band.into());
        host.window.invoke_typed_committed();
    }
    on_ui_thread(|| {
        let band = |host: &Host| host.state.borrow().edge_band_px;
        let running = |host: &Host| host.state.borrow().job.is_some();

        let host = wizard(&Planner::default(), State::new());
        commit_band(&host, "8");
        assert_eq!((band(&host), running(&host)), (8, false));

        let host = wizard(&Planner::default(), ready_state());
        commit_band(&host, "8");
        assert_eq!((band(&host), running(&host)), (3, true));
        host.window.invoke_start_fit();
        assert_eq!(
            host.window.global::<MessageModel>().get_text(),
            "A step is still running. Wait for it or press Cancel, then change this."
        );

        host.state.borrow_mut().job = None;
        masks_done(&host, 8, Err("Cancelled.".into()));
        assert_eq!(host.window.get_edge_band_text().as_str(), "3");

        let host = wizard(&Planner::default(), ready_state());
        commit_band(&host, "50");
        assert_eq!((band(&host), running(&host)), (3, false));
        assert_eq!(host.window.get_edge_band_text().as_str(), "50");
        let error = host.window.get_error_text();
        assert!(error.contains("from 0 to 20"), "{error}");

        let host = wizard(&Planner::default(), ready_state());
        host.window.set_iterations_text("500".into());
        commit_band(&host, "8");
        assert!(running(&host));
        let error = host.window.get_error_text();
        assert!(error.starts_with("The refinement iterations"), "{error}");

        let mut state = ready_state();
        state.alignment = None;
        let host = wizard(&Planner::default(), state);
        commit_band(&host, "8");
        assert_eq!((band(&host), running(&host)), (3, false));
        assert_eq!(host.window.get_edge_band_text().as_str(), "3");
    });
}
