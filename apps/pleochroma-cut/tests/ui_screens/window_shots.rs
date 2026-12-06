//! The shots of the comparison the Optimize tab opens (the pane in the main editor viewport) and
//! of the Rough Planner before and after a plan.

use crate::{
    editor_shots::{busy_status, pick_best_candidate, run_optimize},
    kit::{Rect, Sc, clickable, rect_of, size_window},
    support::app::pump,
};
use pleochroma_cut::{
    CompareModel, LibraryModel, RoughPlanModel, RoughPlannerWindow, harness_support,
};
use slint::{ComponentHandle, Model};
use uiprobe::screenshot::Shot;

/// The Rough Planner's preferred size, logical pixels.
const PLANNER_SIZE: (u32, u32) = (1280, 820);
/// How long the tilt average may take, in seconds.
const TILT_SECS: u64 = 600;
/// How long a plan may take, in seconds.
const PLAN_SECS: u64 = 900;
/// The edges of the five cuts (indices into the planner's 12 edge names).
const CUT_EDGES: [i32; 5] = [1, 3, 5, 7, 9];
/// The library shape filter the planner's Current Filter candidates come from.
const PLANNER_SHAPE: &str = "oval";
/// How long the planner's 3D view may take to show its final picture, in seconds.
const VIEW_SECS: u64 = 120;
/// The least share of the 3D view's pixels that must differ from its background: below it the
/// picture counts as empty.
const MIN_DRAWN_SHARE: f64 = 0.01;

/// Runs Optimize, picks the best candidate and opens the comparison from the tab.
///
/// The comparison is the pane inside the main editor viewport (`OptimizerComparePane`), not a
/// separate window.
pub fn open_compare(sc: &Sc<'_, '_>) -> Result<(), String> {
    run_optimize(sc)?;
    pick_best_candidate(sc);
    let ui = sc.ui();
    let model = ui.global::<CompareModel>();
    model.invoke_open_optimize();
    let opened = Sc::wait(60, || {
        model.get_optimizer_inline_open() && rect_of(&sc.view(), "OptimizerComparePane").is_ok()
    });
    if opened {
        Ok(())
    } else {
        Err("the comparison did not open in the editor viewport from the Optimize tab".to_owned())
    }
}

/// Waits until the pane shows a finished frame; a timeout is a note.
pub fn settle_compare(sc: &mut Sc<'_, '_>) {
    let ui = sc.ui();
    let model = ui.global::<CompareModel>();
    let seconds = sc.cfg.render_timeout.as_secs();
    let settled = Sc::wait(seconds, || {
        model.get_after_image().size().width > 0 && !busy_status(model.get_status().as_str())
    });
    if !settled {
        sc.note(format!(
            "the comparison did not finish within {seconds} s; photographed anyway"
        ));
    }
    pump(800);
}

/// Presses the pill called `label` in the comparison pane.
pub fn press_pill(sc: &Sc<'_, '_>, label: &str) -> Result<(), String> {
    let view = sc.view();
    let pane = rect_of(&view, "OptimizerComparePane")?;
    let pill = view
        .by_label(label)
        .into_iter()
        .find(|element| clickable(element) && pane.holds(Rect::of(element)));
    pill.map_or_else(
        || Err(format!("the comparison pane has no {label:?} button")),
        |pill| {
            pill.invoke_accessible_default_action();
            pump(400);
            Ok(())
        },
    )
}

/// The main window with the comparison pane kept: the pane's own rectangle.
pub fn snap_compare(sc: &Sc<'_, '_>) -> Result<Shot, String> {
    let shot = sc.snap_main()?;
    Ok(rect_of(&sc.view(), "OptimizerComparePane")?.crop(&shot))
}

/// `optimizer__compare_1.png`: the comparison against the current design, Overlay and Solid.
///
/// # Errors
///
/// Optimize does not deliver or the comparison does not open.
pub fn compare_1(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    open_compare(sc)?;
    press_pill(sc, "Overlay")?;
    press_pill(sc, "Solid")?;
    settle_compare(sc);
    snap_compare(sc)
}

/// `optimizer__compare_2.png`: Side by Side and Path Traced after the Tilt Average.
///
/// # Errors
///
/// As [`compare_1`].
pub fn compare_2(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    open_compare(sc)?;
    press_pill(sc, "Side by Side")?;
    press_pill(sc, "Path Traced")?;
    settle_compare(sc);
    let ui = sc.ui();
    let model = ui.global::<CompareModel>();
    // The tilt average starts by itself with the comparison; the button is only there after a
    // Cancel or a failure.
    let going = model.get_tilt_running() || model.get_tilt_done();
    if going || model.get_tilt_available() {
        if !going {
            press_pill(sc, "Tilt Average")?;
        }
        let done = Sc::wait(TILT_SECS, || model.get_tilt_done());
        if !done {
            sc.note(format!(
                "the Tilt Average did not finish within {TILT_SECS} s; photographed anyway"
            ));
        }
        pump(800);
    } else {
        sc.note("the comparison offers no Tilt Average for this pair");
    }
    snap_compare(sc)
}

/// Narrows the library to one shape, as the Shape drop-down in the header does.
fn filter_library_shape(sc: &Sc<'_, '_>, shape: &str) -> Result<(), String> {
    let ui = sc.ui();
    let library = ui.global::<LibraryModel>();
    let options: Vec<String> = library
        .get_shape_options()
        .iter()
        .map(String::from)
        .collect();
    let index = options
        .iter()
        .position(|option| option.eq_ignore_ascii_case(shape))
        .or_else(|| {
            options
                .iter()
                .position(|option| option.to_lowercase().contains(shape))
        })
        .ok_or_else(|| format!("the library offers no {shape} shape among {options:?}"))?;
    let before = library.get_diagram_list().row_count();
    library.set_selected_shape_index(i32::try_from(index).unwrap_or(0));
    library.invoke_filter_shape_changed(options[index].as_str().into());
    let _ = Sc::wait(30, || library.get_diagram_list().row_count() != before);
    pump(1500);
    Ok(())
}

/// Filters the library to oval designs, opens the Rough Planner and fills in the sapphire
/// block with five edge cuts.
///
/// # Errors
///
/// The planner does not open, or rejects the rough.
pub fn planner_with_block(sc: &Sc<'_, '_>) -> Result<RoughPlannerWindow, String> {
    filter_library_shape(sc, PLANNER_SHAPE)?;
    let ui = sc.ui();
    ui.global::<RoughPlanModel>().invoke_open();
    let ready = Sc::wait(30, || {
        harness_support::rough_planner_window()
            .is_some_and(|w| w.global::<RoughPlanModel>().get_materials().row_count() > 0)
    });
    let window = harness_support::rough_planner_window()
        .filter(|_| ready)
        .ok_or_else(|| "the Rough Planner did not open".to_owned())?;
    size_window(&window, PLANNER_SIZE);
    let model = window.global::<RoughPlanModel>();
    let names: Vec<String> = model.get_materials().iter().map(String::from).collect();
    let wanted = |text: &str| names.iter().position(|n| n.to_lowercase().contains(text));
    let index = wanted("sapphire")
        .or_else(|| wanted("corundum"))
        .ok_or_else(|| format!("the planner lists no sapphire among {names:?}"))?;
    model.set_material_index(i32::try_from(index).unwrap_or(0));
    model.invoke_set_base(0);
    model.set_rough_x("14".into());
    model.set_rough_y("38".into());
    model.set_rough_z("9".into());
    model.invoke_base_field_committed();
    pump(500);
    for (row, edge) in CUT_EDGES.into_iter().enumerate() {
        model.invoke_add_cut(0);
        pump(400);
        model.invoke_cut_faces_changed(i32::try_from(row).unwrap_or(0), edge);
        pump(400);
    }
    pump(1500);
    if model.get_cuts().row_count() != CUT_EDGES.len() {
        return Err(format!(
            "the planner holds {} cut(s), expected {}: {}",
            model.get_cuts().row_count(),
            CUT_EDGES.len(),
            model.get_model_error()
        ));
    }
    if !model.get_model_error().is_empty() {
        return Err(format!(
            "the rough is not valid: {}",
            model.get_model_error()
        ));
    }
    Ok(window)
}

/// Waits until the planner's 3D view shows its final picture: the newest frame, at full size,
/// of a built scene. Frames come from the render thread after `view_busy` clears, so without
/// this a shot catches an empty view or the previous scene. The view's state goes into the
/// report as a note.
///
/// # Errors
///
/// The view does not settle within [`VIEW_SECS`], or its picture is empty (under
/// [`MIN_DRAWN_SHARE`] of the pixels differ from the background); the error says what the view
/// holds.
pub fn wait_planner_view(sc: &mut Sc<'_, '_>, window: &RoughPlannerWindow) -> Result<(), String> {
    // Twice: a resize timer or a scene answer may ask for one more frame right after the first
    // settles.
    for _ in 0..2 {
        if !Sc::wait(VIEW_SECS, || {
            harness_support::rough_planner_view_unsettled().is_none()
        }) {
            let reason = harness_support::rough_planner_view_unsettled().unwrap_or_default();
            return Err(format!(
                "the planner's 3D view did not settle within {VIEW_SECS} s: {reason} ({})",
                harness_support::rough_planner_view_report()
            ));
        }
        pump(500);
    }
    let report = harness_support::rough_planner_view_report();
    let drawn = drawn_share(window);
    if drawn < MIN_DRAWN_SHARE {
        return Err(format!(
            "the planner's 3D view shows an empty picture ({:.2} % drawn; {report})",
            drawn * 100.0
        ));
    }
    sc.note(format!(
        "planner view: {report}, {:.1} % drawn",
        drawn * 100.0
    ));
    Ok(())
}

/// The share of the 3D view picture's pixels that differ from its top-left pixel (the
/// background); 0 without a picture.
#[expect(
    clippy::cast_precision_loss,
    reason = "pixel counts of one view picture are far below 2^52"
)]
fn drawn_share(window: &RoughPlannerWindow) -> f64 {
    let Some(buffer) = window
        .global::<RoughPlanModel>()
        .get_view_image()
        .to_rgba8()
    else {
        return 0.0;
    };
    let pixels = buffer.as_slice();
    let Some(&background) = pixels.first() else {
        return 0.0;
    };
    let drawn = pixels.iter().filter(|&&pixel| pixel != background).count();
    drawn as f64 / pixels.len() as f64
}

/// `rough_planner.png`: the planner before planning.
///
/// # Errors
///
/// The planner does not open or rejects the rough.
pub fn rough_planner(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let window = planner_with_block(sc)?;
    let model = window.global::<RoughPlanModel>();
    let _ = Sc::wait(60, || {
        !model.get_view_busy() && model.get_filter_count() > 0 && model.get_library_count() > 0
    });
    wait_planner_view(sc, &window)?;
    sc.snap_window("RoughPlannerWindow", &window)
}

/// `rough_planner_result.png`: the planner after Plan (at most two designs per layout; the
/// stones are not capped) with the best layout selected.
///
/// # Errors
///
/// As [`rough_planner`], or the plan fails.
pub fn rough_planner_result(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let window = planner_with_block(sc)?;
    let model = window.global::<RoughPlanModel>();
    model.set_max_designs(2);
    pump(300);
    model.invoke_plan();
    pump(500);
    let done = Sc::wait(PLAN_SECS, || {
        !model.get_running()
            && (model.get_results().row_count() > 0 || !model.get_error_text().is_empty())
    });
    if !done {
        return Err(format!(
            "the plan did not finish within {PLAN_SECS} s: {}",
            model.get_stage()
        ));
    }
    if !model.get_error_text().is_empty() {
        return Err(format!("the plan failed: {}", model.get_error_text()));
    }
    model.invoke_select_result(0);
    pump(500);
    let _ = Sc::wait(120, || {
        !model.get_thumbnails_pending() && !model.get_view_busy()
    });
    wait_planner_view(sc, &window)?;
    sc.snap_window("RoughPlannerWindow", &window)
}
