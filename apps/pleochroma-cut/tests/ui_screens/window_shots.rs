//! The shots of the comparison the Optimize tab opens (the pane in the main editor viewport) and
//! of the Rough Planner before and after a plan.

use crate::{
    axis_shots::planned_with_axis,
    editor_shots::{pick_best_candidate, run_optimize},
    frame::{ScreenRect, rect_of},
    kit::{Sc, clickable, size_window},
    support::{app::pump, reach},
};
use pleochroma_cut::{
    CompareModel, LibraryModel, RoughPlanModel, RoughPlannerWindow, harness_support,
};
use pleochroma_cut_test_support::{
    screen_rect::Rect,
    screens_gate::{exact_name, without_gravity},
    shot_rules::{Comparison, layout_pictures},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::screenshot::Shot;

/// The Rough Planner's preferred size, logical pixels.
const PLANNER_SIZE: (u32, u32) = (1280, 820);
/// The edges of the five cuts (indices into the planner's 12 edge names).
const CUT_EDGES: [i32; 5] = [1, 3, 5, 7, 9];
/// The library shape filter the planner's Current Filter candidates come from.
const PLANNER_SHAPE: &str = "Oval";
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

/// Waits until the comparison shows the pictures of the present view and has measured them: the
/// app is asked, not its status line.
///
/// # Errors
///
/// It stands still, or it ends without the tilt average or the pattern rating.
pub fn settle_comparison(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let model = ui.global::<CompareModel>();
    let comparison = || Comparison {
        unsettled: harness_support::comparison_unsettled(),
        tilt_running: model.get_tilt_running(),
        tilt_done: model.get_tilt_done(),
        tilt_progress: model.get_tilt_progress(),
        pattern_state: model.get_pattern_state(),
    };
    sc.until_done("the comparison", || {
        let now = comparison();
        (now.finished(), now.mark())
    })?;
    comparison().measured(&model.get_metric_note())?;
    pump(800);
    Ok(())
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
    let shot = sc.snap_aside()?;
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
    settle_comparison(sc)?;
    snap_compare(sc)
}

/// Sees that the comparison's Tilt Average is under way. It starts by itself a moment after the
/// comparison is solved; its button is only there after a Cancel or a failure, and is pressed
/// then. [`settle_comparison`] waits for the end.
///
/// # Errors
///
/// The comparison offers none.
pub fn finish_tilt_average(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let model = ui.global::<CompareModel>();
    let going = || model.get_tilt_running() || model.get_tilt_done();
    if !Sc::wait(VIEW_SECS, going) {
        if !model.get_tilt_available() {
            return Err("the comparison offers no Tilt Average for this pair".to_owned());
        }
        press_pill(sc, "Tilt Average")?;
    }
    Ok(())
}

/// `optimizer__compare_2.png`: Side by Side and Path-Traced after the Tilt Average.
///
/// # Errors
///
/// As [`compare_1`].
pub fn compare_2(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    open_compare(sc)?;
    press_pill(sc, "Side by Side")?;
    press_pill(sc, "Path-Traced")?;
    finish_tilt_average(sc)?;
    // The pictures are traced beside the tilt average, on the same cores.
    settle_comparison(sc)?;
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
    let index = exact_name("shape", &options, shape)?;
    library.set_selected_shape_index(i32::try_from(index).unwrap_or(0));
    library.invoke_filter_shape_changed();
    reach("the designs of the shape", Duration::from_secs(30), || {
        let rows = library.get_diagram_list();
        rows.row_count() > 0 && rows.iter().all(|row| row.shape.as_str() == shape)
    })?;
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
    let names: Vec<String> = model
        .get_materials()
        .iter()
        .map(|entry| without_gravity(&entry).to_owned())
        .collect();
    let index = exact_name("material", &names, "Sapphire")?;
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
    // A view picture holds far fewer than `u32::MAX` pixels.
    let count = |n: usize| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
    count(drawn) / count(pixels.len())
}

/// Plans the rough of `window` (at most two designs per layout; the stones are not capped),
/// selects the best layout and waits for the small pictures of the layouts.
///
/// # Errors
///
/// The plan stands still or fails, or a layout has no picture.
pub fn plan_and_select_best(sc: &Sc<'_, '_>, window: &RoughPlannerWindow) -> Result<(), String> {
    let model = window.global::<RoughPlanModel>();
    model.set_max_designs(2);
    pump(300);
    model.invoke_plan();
    pump(500);
    sc.until_done("the plan", || {
        let done = !model.get_running()
            && (model.get_results().row_count() > 0 || !model.get_error_text().is_empty());
        (done, model.get_stage().to_string())
    })?;
    if !model.get_error_text().is_empty() {
        return Err(format!("the plan failed: {}", model.get_error_text()));
    }
    model.invoke_select_result(0);
    pump(500);
    reach("the pictures of the layouts", Duration::from_secs(120), || {
        harness_support::rough_planner_view_unsettled().is_none()
    })?;
    let has: Vec<bool> = model
        .get_results()
        .iter()
        .map(|result| result.has_thumbnail)
        .collect();
    layout_pictures(&has)
}

/// `rough_planner.png`: the planner before planning.
///
/// # Errors
///
/// The planner does not open or rejects the rough.
pub fn rough_planner(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let window = planner_with_block(sc)?;
    let model = window.global::<RoughPlanModel>();
    reach("the candidates of the planner", Duration::from_secs(60), || {
        !model.get_view_busy() && model.get_filter_count() > 0 && model.get_library_count() > 0
    })?;
    wait_planner_view(sc, &window)?;
    sc.snap_window("RoughPlannerWindow", &window)
}

/// The Rough Planner's size in which its columns are narrow, logical pixels.
const NARROW_PLANNER_SIZE: (u32, u32) = (1040, 820);

/// `rough_planner_narrow_photos.png`: the narrow planner with the two photo buttons of the
/// inclusions, which no font may cut off.
///
/// # Errors
///
/// As [`rough_planner`].
pub fn rough_planner_narrow_photos(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let window = planner_with_block(sc)?;
    size_window(&window, NARROW_PLANNER_SIZE);
    let model = window.global::<RoughPlanModel>();
    model.set_inclusions_possible(true);
    model.set_locate_possible(true);
    pump(800);
    sc.snap_window("RoughPlannerWindow", &window)
}

/// `rough_planner_narrow_stones.png`: the narrow planner with the stone rows of the best layout
/// open, whose buttons no font may cut off.
///
/// # Errors
///
/// As [`rough_planner_result`], or the layout lists no stone rows.
pub fn rough_planner_narrow_stones(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let window = planned_with_axis(sc)?;
    size_window(&window, NARROW_PLANNER_SIZE);
    pump(800);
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
    plan_and_select_best(sc, &window)?;
    wait_planner_view(sc, &window)?;
    sc.snap_window("RoughPlannerWindow", &window)
}
