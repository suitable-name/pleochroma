//! The Rough Planner window (Library menu, "Plan Rough..."): model a rough, plan the
//! ten best ways to cut library designs from it.
//!
//! This module wires the main window's menu entry to the window in [`host`]. The
//! window's callbacks live with what they drive: model editing in [`editing`], the plan
//! run in [`run`], the live model figures in [`shape_worker`], the 3D view in [`view`],
//! library links in [`library_link`], "Open in Editor" (a stone's design, with its piece of
//! rough as the preform, in the main window's editor) in [`editor_link`], saved plans in
//! [`saved`], the designs excluded from planning in [`exclusions`], the inclusions of a mesh
//! rough in [`inclusions`] and locating an inclusion from photos on a camera rig (the locate
//! window and the rig window) in [`locate`]. What the left column's four steps and the header
//! line say lives in [`steps`], the design legend under the view in [`legend`].

mod axis;
mod carat;
mod colour_link;
mod counts;
mod editing;
mod editor_link;
mod exclusions;
mod format;
mod host;
mod inclusions;
mod inputs;
mod legend;
mod library_link;
mod locate;
mod mesh_task;
mod metrics;
mod obj_import;
mod plan_color;
mod run;
mod saved;
mod session;
mod settle;
mod shape_worker;
mod steps;
#[cfg(test)]
mod test_host;
mod view;
mod zoning_hooks;

#[cfg(feature = "ui-harness")]
pub use self::host::harness_window as harness_planner_window;

/// Why the planner's 3D view does not show its final picture yet, or `None` when it does (see
/// `view::frame_unsettled`). UI harness only.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_view_unsettled() -> Option<String> {
    host::with_host(view::frame_unsettled)
        .unwrap_or_else(|| Some("the planner is not open".to_owned()))
}

/// The planner's 3D view state in one line (see `view::frame_report`). UI harness only.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_view_report() -> String {
    host::with_host(view::frame_report).unwrap_or_else(|| "the planner is not open".to_owned())
}
/// Where the handle of the rough's Crystal Axis is in the planner's view area (see
/// `view::handle_at`). UI harness only.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_axis_tip() -> Option<(f32, f32)> {
    host::with_host(view::handle_at).flatten()
}

/// Where the point `mm` of the rough frame is drawn in the planner's view area. UI harness only.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_point_at(mm: [f64; 3]) -> Option<(f32, f32)> {
    host::with_host(|host| view::point_at(host, mm)).flatten()
}

/// Yaw, pitch and distance of the camera of the planner's 3D view. UI harness only.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_view_camera() -> Option<[f32; 3]> {
    host::with_host(view::camera)
}
use self::host::open_planner;
#[cfg(feature = "ui-harness")]
pub use self::locate::{harness_locate_window, harness_rig_window};
#[cfg(feature = "ui-harness")]
pub use self::saved::harness_seed::{
    PLAN_NAME as HARNESS_SEED_PLAN_NAME, seed_legend_plan as harness_seed_legend_plan,
    seed_rough_color_plan as harness_seed_rough_color_plan,
    store_color_of as harness_store_color_of,
};

/// How many times the planner asked for result rows; `None` before the planner window was
/// created. UI harness only.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_results_requests() -> Option<u64> {
    host::with_host(|host| host.session.borrow().run.generation)
}

/// The revision of the result list on screen, for matching a planner dispatch to its layouts.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_plan_identity(window: &crate::RoughPlannerWindow) -> Option<u64> {
    host::with_host(|host| {
        std::ptr::eq(host.window.window(), window.window())
            .then(|| host.session.borrow().run.revision.identity())
    })
    .flatten()
}

/// The actual displayed plan, before any save or its receipt.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_plan_contents() -> Option<crate::harness_effects::receipts::PlanContents> {
    host::with_host(|host| {
        let session = host.session.borrow();
        let run = &session.run;
        Some(crate::harness_effects::receipts::PlanContents {
            revision: run.revision.snapshot(),
            model: run.shown.plan_model.clone()?,
            source_frame: run.shown.source_frame,
            layouts: run.shown.layouts.clone(),
        })
    })
    .flatten()
}

/// [`colour_stored`] for the harness, as the wizard's Accept calls it.
#[cfg(feature = "ui-harness")]
pub fn harness_colour_stored() {
    colour_stored();
}
#[cfg(feature = "ui-harness")]
pub use self::saved::naming::EXPORT_SUFFIX;
pub(in crate::gui) use self::{
    colour_link::{StoredPlan, stored_plan_mesh_id},
    host::{close_planner_window, planner_work_at_risk, refresh_links_enabled, rough_axis_known},
};
use crate::{MainWindow, RoughPlanModel, bridge::library::source::LibrarySource};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// Redraws the rough view: the Rough color wizard changed the zones whose
/// handles the view draws.
pub(in crate::gui) fn redraw_rough_view() {
    host::on_host(view::redraw);
}

/// The Rough color wizard stored a color for a saved plan: the shown results,
/// if they are that plan's, are drawn again with it.
pub(in crate::gui) fn colour_stored() {
    host::on_host(zoning_hooks::refresh);
}

/// The library changed which designs are excluded from the planner (a toggle in the
/// library window): the planner, if it exists, re-reads the list and the counts.
pub(in crate::gui) fn exclusions_changed() {
    host::on_host(exclusions::changed);
}

/// The library shows a new list: the planner's count for "Current Filter" follows.
pub(in crate::gui) fn library_list_changed() {
    host::on_host(host::recount_on_filter_change);
}

/// Wires the main window's `RoughPlanModel.open` (the Library menu item), which opens
/// the planner window. Every other callback belongs to the planner window and is
/// registered when that window is first created. Called once, while the main window is built.
/// `color_presets` is the main window's color-preset memo, which the planner shares.
pub(in crate::gui) fn setup_rough_plan_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    color_presets: pleochroma_cut_core::crystal_axis::ColorPresetMemo,
) {
    let (weak, db, source) = (ui.as_weak(), Arc::clone(db), Arc::clone(source));
    ui.global::<RoughPlanModel>().on_open(move || {
        if let Some(ui) = weak.upgrade() {
            open_planner(&ui, &db, &source, &color_presets);
        }
    });
}
