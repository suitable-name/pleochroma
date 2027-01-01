//! Every handler that changes an input of the fit shows what follows from it, and a refused or
//! empty edit keeps the fit on show.

use crate::gui::rough_colour::wizard::{
    actions::{photos::calibration_done, zones::marks_done},
    brush::BrushMode,
    fitwork::MarkedZone,
    host::Host,
    state::State,
    steps::Step,
    test_fixtures::{Planner, one_zone, shown_fit_state, wizard},
    view_model::push_all,
    work::BacklightChoice,
};
use pleochroma::{color::led::LedKind, optics::zoning::ZoneShape};
use pleochroma_cut_core::rough_plan::{colour_fit::zones::ZoneSuggestion, photometry::flag};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::Model as _;
use std::rc::Rc;

/// A change to the state before the window is built.
type Prepare = fn(&mut State);
/// A press on the window.
type Press = fn(&Rc<Host>);

/// A fresh wizard on a shown fit that has something for every handler to change.
fn fresh(prepare: Prepare) -> Rc<Host> {
    let mut state = shown_fit_state();
    if let Some(view) = state.prepared[0].as_mut().map(std::sync::Arc::make_mut) {
        view.paint([0.5, 0.5], 0.75, BrushMode::Exclude);
        view.triangles = vec![3; view.grid.width * view.grid.height];
    }
    state.windows.insert(7);
    state.push_zone_undo();
    state.backlight = BacklightChoice::Led(LedKind::B3);
    prepare(&mut state);
    let host = wizard(&Planner::default(), state);
    push_all(&host);
    host
}

fn cylinder() -> ZoneShape {
    one_zone().zones[0].shape.clone()
}

fn untouched(_: &mut State) {}

fn step_open(host: &Host, row: usize) -> Option<bool> {
    host.window.get_step_ok().row_data(row)
}

/// View 0 as it comes from the saved plan's cache.
fn cached_view(state: &mut State) {
    if let Some(view) = state.prepared[0].as_mut().map(std::sync::Arc::make_mut) {
        view.white_frame = None;
    }
}

/// One suggestion of the cylinder's shape.
fn with_a_suggestion(state: &mut State) {
    state.suggestions = vec![ZoneSuggestion {
        shape: cylinder(),
        score: 0.5,
        views_supporting: 2,
        rms_mm: 0.1,
        boundary_points: 10,
        labels: [0, 1],
        target_label: 0,
        target_centre: [0.0; 3],
    }];
}

/// Every handler that changes an input of the fit.
fn edits() -> [(Prepare, Press); 17] {
    [
        (untouched, |h| h.window.invoke_clear_brush()),
        (untouched, |h| h.window.invoke_clear_windows()),
        (untouched, |h| h.window.invoke_surface_selected(2)),
        (
            |s| s.step = Step::Masks,
            |h| {
                h.window.set_brush_mode(1);
                h.window.invoke_canvas_clicked(0.5, 0.5);
            },
        ),
        (
            |s| s.step = Step::Surfaces,
            |h| {
                h.window.set_paint_mode(1);
                h.window.invoke_canvas_clicked(0.5, 0.5);
            },
        ),
        (untouched, |h| h.window.invoke_add_zone(0)),
        (untouched, |h| h.window.invoke_remove_zone(1)),
        (untouched, |h| {
            h.window.invoke_param_edited(1, "4".into());
            h.window.invoke_typed_committed();
        }),
        (untouched, |h| {
            h.window.set_softness_text("0.5".into());
            h.window.invoke_typed_committed();
        }),
        (untouched, |h| h.window.invoke_undo_zone_edit()),
        (untouched, |h| h.window.invoke_camera_selected(1)),
        (untouched, |h| h.window.invoke_backlight_selected(0)),
        (untouched, |h| h.window.invoke_led_selected(4)),
        (untouched, |h| {
            let calibration = h.state.borrow_mut().calibration.take().expect("one");
            calibration_done(h, Ok(calibration));
        }),
        (untouched, |h| calibration_done(h, Err("no".to_owned()))),
        (with_a_suggestion, |h| h.window.invoke_accept_suggestion(0)),
        (untouched, |h| {
            marks_done(
                h,
                Ok(MarkedZone {
                    shape: cylinder(),
                    quality: "rms 0.08 mm".into(),
                }),
            );
        }),
    ]
}

#[test]
fn every_edit_of_an_input_closes_compare() {
    on_ui_thread(|| {
        for (index, (prepare, press)) in edits().into_iter().enumerate() {
            let case = index + 1;
            let host = fresh(prepare);
            assert_eq!(step_open(&host, 6), Some(true), "case {case}");
            press(&host);
            if case == 15 {
                assert_eq!(step_open(&host, 6), Some(true), "case {case}");
                assert_eq!(host.window.get_error_text().as_str(), "no");
                continue;
            }
            assert_eq!(step_open(&host, 6), Some(false), "case {case}");
            assert_eq!(step_open(&host, 7), Some(false), "case {case}");
            assert_eq!(host.window.get_fit_rows().row_count(), 0, "case {case}");
            let zones = host.window.get_zone_rows();
            match case {
                6 => {
                    assert_eq!(host.state.borrow().selected_zone, 2);
                    assert!(zones.row_data(2).expect("zone 2").selected);
                }
                7 => {
                    assert_eq!(host.state.borrow().selected_zone, 0);
                    assert_eq!(zones.row_count(), 1);
                }
                8 => {
                    let row = host.window.get_param_rows().row_data(1).expect("row 1");
                    assert_eq!(row.value.as_str(), "4");
                }
                14 => assert_eq!(
                    host.window.get_status_text().as_str(),
                    "Calibration applied."
                ),
                16 | 17 => assert_eq!(zones.row_count(), 3, "case {case}"),
                _ => {}
            }
        }
    });
}

/// The ways through the handlers that must not drop the fit.
fn refusals() -> [(Prepare, Press); 11] {
    [
        (cached_view, |h| h.window.invoke_clear_brush()),
        (
            |s| {
                cached_view(s);
                s.step = Step::Masks;
            },
            |h| {
                h.window.set_brush_mode(1);
                h.window.invoke_canvas_clicked(0.5, 0.5);
            },
        ),
        (|s| s.windows.clear(), |h| h.window.invoke_clear_windows()),
        (untouched, |h| {
            h.window.invoke_toggle_lock(1);
            h.window.invoke_param_edited(1, "9".into());
            h.window.invoke_typed_committed();
        }),
        (untouched, |h| {
            h.window.invoke_param_edited(1, "abc".into());
            h.window.invoke_typed_committed();
        }),
        (untouched, |h| {
            h.window.set_softness_text("-1".into());
            h.window.invoke_typed_committed();
        }),
        (untouched, |h| {
            h.window.set_softness_text("abc".into());
            h.window.invoke_typed_committed();
        }),
        (
            |s| s.zone_undo.clear(),
            |h| h.window.invoke_undo_zone_edit(),
        ),
        (untouched, |h| h.window.invoke_select_zone(0)),
        (untouched, |h| h.window.invoke_toggle_lock(0)),
        (
            |s| s.backlight = BacklightChoice::Auto,
            |h| h.window.invoke_led_selected(4),
        ),
    ]
}

#[test]
fn an_edit_that_is_refused_or_changes_nothing_keeps_the_fit_on_show() {
    on_ui_thread(|| {
        for (index, (prepare, press)) in refusals().into_iter().enumerate() {
            let case = index + 1;
            let host = fresh(prepare);
            press(&host);
            assert_eq!(step_open(&host, 6), Some(true), "case {case}");
            assert!(host.state.borrow().fit.is_some(), "case {case}");
            let error = host.window.get_error_text();
            let radius = || {
                let row = host.window.get_param_rows().row_data(1).expect("row 1");
                row.value.to_string()
            };
            match case {
                1 | 2 => {
                    assert!(
                        error.starts_with("This view comes from the saved plan's cache"),
                        "{error}"
                    );
                    let state = host.state.borrow();
                    let view = state.prepared[0].as_ref().expect("view 0");
                    assert!(view.masks.user().has(0, 0, flag::USER));
                }
                4 => {
                    assert!(error.contains("The zone edit was refused:"), "{error}");
                    assert_eq!(radius(), "9");
                }
                5 => {
                    assert!(!error.is_empty());
                    assert_eq!(radius(), "abc");
                }
                6 => assert_eq!(error.as_str(), "The softness must not be negative."),
                7 => assert_eq!(error.as_str(), "The softness is not a number."),
                8 => assert_eq!(
                    host.window.get_status_text().as_str(),
                    "No zone edit to undo."
                ),
                11 => assert_eq!(host.state.borrow().led, LedKind::B5),
                _ => {}
            }
        }
    });
}
