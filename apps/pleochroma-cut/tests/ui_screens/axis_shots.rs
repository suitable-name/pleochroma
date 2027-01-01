//! The shots of the Crystal Axis: the Stone tab's section (a sapphire and a tanzanite with its
//! Second Axis), the editor with Show Crystal Axis on, the Rough Planner's axis panel, rule line
//! and stone rows, the rough view with the stones' axes, and Cutting Mode's first step with the
//! picture of the axis. Each drives the real app through the model calls its controls make.
//!
//! Not here: the cutting sheet's Orientation block. The sheet is an exported HTML file
//! (`gui::editor::cut_sheet`), not a window of the app, so the harness has nothing to photograph.

use crate::{
    frame::{ScreenRect, rect_of, stone_card_to_top},
    kit::{Sc, click_first, size_window},
    nav::{FVS, STUDIO},
    support::{WindowView, app::pump, reach},
    window_shots::{plan_and_select_best, planner_with_block, wait_planner_view},
};
use pleochroma_cut::{
    CrystalAxisModel, CuttingModeModel, ParametersModel, RoughPlanModel, RoughPlannerWindow,
    SettingsModel,
};
use pleochroma_cut_test_support::shot_rules::holds_row;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::screenshot::Shot;

/// The Rough Planner's size in these shots, logical pixels: tall enough for the axis panel and
/// the stone rows to show without scrolling the left column.
const AXIS_PLANNER_SIZE: (u32, u32) = (1280, 1280);
/// The tilt and azimuth the overlay and Cutting Mode shots set, degrees: an axis that leans
/// visibly across the stone.
const SHOWN_AXIS: (f32, f32) = (35.0, 40.0);

/// How a shot turns the Crystal Axis, through the controls the Stone tab has.
#[derive(Clone, Copy)]
enum Orient {
    /// "Set for This Stone" with this tilt and azimuth.
    Angles(f32, f32),
    /// A geometry preset (0 Through the Table, 1 In the Table Plane, 2 Along the Width).
    Geometry(i32),
    /// A color-named preset, by its place in the list.
    Color(i32),
}

/// Gives the open design the material called `wanted` (the Stone tab's Material pick) and
/// waits until the Crystal Axis section is offered for it.
fn take_axis_material(sc: &Sc<'_, '_>, wanted: &str) -> Result<(), String> {
    let name = sc.choose_material(wanted)?;
    let ui = sc.ui();
    let settings = ui.global::<SettingsModel>();
    reach(
        "the crystal axis of the material",
        Duration::from_secs(15),
        || settings.get_c_axis_override_available(),
    )
    .map_err(|_| format!("{name} offers no crystal axis"))
}

/// Turns the Crystal Axis of whatever is on the viewport the way `how` says, and lets the render
/// context and the section follow.
fn orient(sc: &Sc<'_, '_>, how: Orient) -> Result<(), String> {
    let ui = sc.ui();
    let axis = ui.global::<CrystalAxisModel>();
    match how {
        Orient::Angles(tilt, azimuth) => {
            let settings = ui.global::<SettingsModel>();
            settings.set_c_axis_override_enabled(true);
            settings.invoke_c_axis_override_changed(true);
            settings.set_c_axis_tilt_deg(tilt);
            settings.set_c_axis_azimuth_deg(azimuth);
            settings.invoke_c_axis_angles_changed(tilt, azimuth);
        }
        Orient::Geometry(index) => axis.invoke_geometry_preset_chosen(index),
        Orient::Color(index) => {
            let wanted = usize::try_from(index).unwrap_or(0);
            axis.invoke_refresh();
            if !Sc::wait(15, || axis.get_color_preset_names().row_count() > wanted) {
                return Err("the material offers no color-named presets".to_owned());
            }
            axis.invoke_color_preset_chosen(index);
        }
    }
    pump(800);
    Ok(())
}

/// The Stone tab of a design in `material`, scrolled to the Crystal Axis section, with the axis
/// turned as `how` says.
fn stone_tab(sc: &Sc<'_, '_>, material: &str, how: Orient) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    sc.show_design()?;
    sc.choose_material(material)?;
    let ui = sc.ui();
    // The Crystal Axis card is folded until opened; the folds are read when the tab mounts, so the
    // bits are set first and the tab is mounted again through another one.
    let dock = ui.global::<ParametersModel>();
    dock.set_stone_folds(15);
    dock.invoke_show_tab(1);
    pump(300);
    dock.invoke_show_tab(0);
    pump(1000);
    let settings = ui.global::<SettingsModel>();
    if !Sc::wait(15, || settings.get_c_axis_override_available()) {
        return Err(format!("{material} offers no crystal axis"));
    }
    orient(sc, how)?;
    let axis = ui.global::<CrystalAxisModel>();
    if !Sc::wait(10, || axis.get_active_preset() >= 0) && !matches!(how, Orient::Angles(..)) {
        return Err("the Stone tab lights no preset after the choice".to_owned());
    }
    pump(1500);
    let (panel, title) = stone_card_to_top(sc, "Crystal Axis")?;
    holds_row("the heading \"Crystal Axis\"", panel, Some(title))?;
    let shot = sc.snap_aside()?;
    Ok(panel.crop(&shot))
}

/// `crystal_axis_stone_tab.png`: the Stone tab of a sapphire with the In the Table Plane geometry
/// preset chosen.
///
/// # Errors
///
/// The design or the material is missing, or the section is not on screen.
pub fn stone_tab_sapphire(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    stone_tab(sc, "Sapphire", Orient::Geometry(1))
}

/// `crystal_axis_second_axis.png`: the Stone tab of a tanzanite with Best Blue Face-Up chosen,
/// which sets the Second Axis too.
///
/// # Errors
///
/// As [`stone_tab_sapphire`], or the material has no color-named presets.
pub fn stone_tab_tanzanite(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    stone_tab(sc, "Tanzanite", Orient::Color(0))
}

/// The Design place in Solid shading, the design in `material`, the axis turned as `how` says and
/// Show Crystal Axis on; cropped to the viewport.
fn overlay(sc: &Sc<'_, '_>, material: &str, how: Orient) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    take_axis_material(sc, material)?;
    sc.set_view_mode(0)?;
    orient(sc, how)?;
    let ui = sc.ui();
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_show_axis(true);
    pump(500);
    if !Sc::wait(30, || axis.get_overlay_visible()) {
        return Err("the crystal axis was not drawn over the stone".to_owned());
    }
    pump(1500);
    let shot = sc.snap_main()?;
    let viewport = rect_of(&sc.view(), "SolidViewportView")?;
    Ok(viewport.crop(&shot))
}

/// `crystal_axis_overlay.png`: a sapphire in the Design place with the crystal axis drawn over it and
/// its handle at the upper end.
///
/// # Errors
///
/// The design or the material is missing, or the axis is not drawn.
pub fn overlay_sapphire(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    overlay(sc, "Sapphire", Orient::Angles(SHOWN_AXIS.0, SHOWN_AXIS.1))
}

/// `crystal_axis_overlay_second.png`: a tanzanite at Best Blue Face-Up with both handles, the
/// Crystal Axis and the Second Axis.
///
/// # Errors
///
/// As [`overlay_sapphire`], or the material has no color-named presets.
pub fn overlay_tanzanite(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    overlay(sc, "Tanzanite", Orient::Color(0))
}

/// Cutting Mode on its first step for a sapphire whose axis is set for the stone: the page shows
/// the Orientation note and the picture of the axis.
///
/// # Errors
///
/// The design or the material is missing, or Cutting Mode shows no picture of the axis.
pub fn cutting_mode_axis(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    take_axis_material(sc, "Sapphire")?;
    orient(sc, Orient::Angles(SHOWN_AXIS.0, SHOWN_AXIS.1))?;
    // The axis is committed to the design after the debounce; Cutting Mode reads the design.
    pump(2000);
    sc.open_cutting_mode()?;
    let ui = sc.ui();
    let cutting = ui.global::<CuttingModeModel>();
    if !Sc::wait(10, || cutting.get_axis_shown()) {
        return Err("the first step shows no picture of the crystal axis".to_owned());
    }
    sc.snap_main()
}

/// The Rough Planner on the sapphire block of `rough_planner.png` with the rough's crystal axis
/// set by Fit to Crystal Length, in a window tall enough for the left column.
fn planner_with_axis(sc: &Sc<'_, '_>) -> Result<RoughPlannerWindow, String> {
    let window = planner_with_block(sc)?;
    let model = window.global::<RoughPlanModel>();
    if !Sc::wait(15, || model.get_axis_available()) {
        return Err("the Rough Planner offers no crystal axis for the sapphire rough".to_owned());
    }
    model.invoke_axis_fit_length();
    if !Sc::wait(15, || model.get_axis_set()) {
        return Err(format!(
            "the crystal axis of the rough was not set: {}",
            model.get_axis_note()
        ));
    }
    // The axis panel is the second step of the left column; a closed step shows only its summary.
    model.set_open_step(1);
    pump(800);
    if model.get_rule_line().is_empty() {
        return Err("the planner shows no rule line for the sapphire".to_owned());
    }
    size_window(&window, AXIS_PLANNER_SIZE);
    Ok(window)
}

/// `crystal_axis_planner_axis.png`: the Rough Planner with the Crystal Axis panel (the axis set,
/// the ways to find it) and the Orientation Rule with its sentence.
///
/// # Errors
///
/// The planner does not open, or the axis cannot be set.
pub fn planner_axis(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let window = planner_with_axis(sc)?;
    wait_planner_view(sc, &window)?;
    sc.snap_window("RoughPlannerWindow", &window)
}

/// The sapphire block planned with the axis set (at most two designs per layout) and the best
/// layout selected, once its stone rows are listed.
///
/// # Errors
///
/// The planner does not open, the axis cannot be set, or the plan fails or lists no stone rows.
pub fn planned_with_axis(sc: &mut Sc<'_, '_>) -> Result<RoughPlannerWindow, String> {
    let window = planner_with_axis(sc)?;
    plan_and_select_best(sc, &window)?;
    let model = window.global::<RoughPlanModel>();
    if !Sc::wait(30, || model.get_stone_rows().row_count() > 0) {
        return Err("the selected layout lists no stone rows".to_owned());
    }
    // The stone rows sit in the layout's "Stones" fold, closed until its link is pressed.
    let view = WindowView::of("RoughPlannerWindow", &window);
    if !click_first(&view, "Stones and the Crystal Axis") {
        return Err("the selected layout has no Stones fold to open".to_owned());
    }
    pump(1500);
    wait_planner_view(sc, &window)?;
    Ok(window)
}

/// `crystal_axis_planner_stones.png`: the planner after Plan with the best layout selected: each
/// stone's axis line, its rule mark and its menu.
///
/// # Errors
///
/// As [`planner_axis`], or the plan fails or lists no stone rows.
pub fn planner_stones(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let window = planned_with_axis(sc)?;
    sc.snap_window("RoughPlannerWindow", &window)
}

/// `crystal_axis_planner_view.png`: the 3D view of the planned layout with the crystal axis of
/// the rough and of each stone drawn in it.
///
/// # Errors
///
/// As [`planner_stones`], or the view is not on screen.
pub fn planner_view(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let window = planned_with_axis(sc)?;
    let shot = sc.snap_window("RoughPlannerWindow", &window)?;
    let view = WindowView::of("RoughPlannerWindow", &window);
    Ok(rect_of(&view, "FitView")?.crop(&shot))
}
