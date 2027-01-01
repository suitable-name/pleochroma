pub(crate) mod background;
mod batch;
// Console programs without a console window on Windows -- see the module's own doc comment.
mod child_process;
// The command palette (Ctrl+K): one table of commands with a fuzzy search and
// availability rules -- see the module's own doc comment.
mod commands;
// Converting a startup custom-materials row read into the render context's
// material/specific-gravity lists -- see the module's own doc comment.
mod custom_material_startup;
// The `pleochroma-cut-core`-backed editor of the Design place.
mod editor;
#[cfg(feature = "ui-harness")]
pub(crate) use editor::{
    handles_hidden_reason, harness_end_cutting_worker, land_solid_frame, meet_pick_report,
    shown_cut_tiers, solid_stone_bounds, with_editor_held,
};
// Hand-made Color Patterns of custom materials: the vault storage API and the Color Pattern
// Editor window -- see the module's own doc comment.
mod color_pattern;
// The side panel's resizable Tiers width and collapsible-section layout persistence -- see
// the module's own doc comment.
mod editor_layout;
// The side panel's persisted folded/tab state -- see the module's own doc comment.
mod parameters_dock;
// The long jobs of the window: what runs, what it holds and how it ends -- see the module's
// own doc comment.
pub(crate) mod long_jobs;
// "Is an export running?" for the start guards, the header export indicator's wording and the
// close guard's sentence for a dialog export -- see the module's own doc comment.
mod export_run;
// Opening the bundled user manual and revealing the editor's last-saved folder --
// see the module's own doc comment.
mod external_links;
// The one folder exports start in.
mod exports_folder;
// The in-app help: the manual compiled into the program and shown in its own window, the
// glossary dialog, and the topic ids a panel's "?" button opens -- see the module's own doc
// comment.
pub mod help;
pub(crate) mod index_list;
pub(crate) mod keyboard_home;
pub(crate) mod latest_worker;
mod library;
// A pause of the live viewport that is given back when it is dropped.
mod live_view_hold;
// Building and wiring the `MainWindow` and its `MainWindowHandle` RAII guard -- see the
// module's own doc comment.
mod main_window;
// The kit's struct of the block "Where the light goes", filled by the view card and the
// editor's card. `pub` for the UI harness, which fills the block through the same function.
pub mod light_rows;
// The Material Reference window: the table of every material and the details of one -- see the
// module's own doc comment.
mod material_reference;
// The menu titles as the native menu bar has to be given them.
mod menu_text;
pub(crate) mod messages;
pub use messages::MessageKind;
// How a row list reaches its Slint model: only changed rows are written.
mod model_sync;
pub(crate) mod optics;
// App-wide preferences (Simple/Advanced, UI scale, high contrast, larger handles, the
// remembered Snap/Slice pills) -- see the module's own doc comment. `pub` only for
// `apply_saved_ui_scale`, which `main` calls before the first window exists.
pub mod preferences;
// The RADV shader workaround: the start-up environment step (`main` calls it first), the
// one-time question, the Preferences switch and the restart -- see the module's own doc
// comment. `pub` for `main`, which runs the start-up step and the restart after the event loop.
pub mod radv_workaround;
// The bar, stage and time left of one picture, read from its progress messages.
mod picture_timeline;
// Every native file and folder picker -- see the module doc comment.
mod pickers;
// The recent design files of File > Open Recent and of the start card.
mod recent_designs;
mod remote;
pub(crate) mod render;
// Render jobs: the frozen job <-> scene conversion, the one executor that renders a job
// (the app's queue and `pleochroma-cli render`/`tilt-video` both call it) and the public
// headless entry point -- see the module's own doc comment.
pub mod render_jobs;
// The Library menu's "Plan Rough..." dialog: up to K stones of library designs out of
// one rough block -- see the module's own doc comment.
mod rough_plan;
// Rough color and color zoning -- see the module's own doc comment. Kept out of `rough_plan`
// so its tests do not depend on that module's test filter.
pub mod rough_colour;
pub mod solid_preview;
// The `PreviewSink` that hands a finished solid-preview frame to the UI thread -- see the
// module's own doc comment.
mod solid_sink;
// Applying the saved ray-trace options to the render context and settings controls at start-up.
mod startup_ray;
// Start-up settings application and the settings-value <-> UI-pill-index conversions. Several
// of its items are used beyond start-up, so they are re-exported below.
mod startup_settings;
pub(crate) mod view_modes;
// A design file named on the command line (an OS double-click association starts the
// program with it as the argument) -- see the module's own doc comment.
pub mod startup_file;
// The files that macOS hands over to the running program -- see the module's own doc comment.
#[cfg(target_os = "macos")]
mod macos_open;
mod tilt;
// Reports what happens on screen (a facet picked, a file exported, ...) to the open tutorial --
// see the module's own doc comment.
pub(crate) mod tutorial_events;
// Fits the main window to its monitor on first show -- see the module doc for why the
// .slint preferred size alone is not enough on Full HD displays.
mod window_sizing;
// The small-screen layout default, which the UI harness applies without a monitor.
#[cfg(feature = "ui-harness")]
pub(crate) use window_sizing::apply_small_screen_layout_default;
// The one place a window action starts its thread, so a refused start is that action's failure.
pub(crate) mod thread_start;
// Work that waits for a window's first rendered frame (the startup preview scan).
pub(crate) mod first_frame;
// The library reached off the window thread -- see the module's own doc comment.
pub(crate) mod vault_desk;
mod vault_write;
// The new-version check (consent, Preferences switch, notice) -- see the module's own doc
// comment.
mod update_check;
// The window-close unsaved-changes guard's Save/Discard callbacks -- see the
// module's own doc comment.
mod window_close;
// Shows a window, restores it and gives it the focus.
pub(crate) mod window_front;
// Thread-local holders that register for release with the window.
pub(crate) mod window_local;
// Which thread is the window thread, and the record of blocking work on it.
pub(crate) mod window_thread;
// Releases the handles and secondary windows left by a main window.
mod window_release;
// The zoning UI's host-picker switch (follows the physical color feature) -- see the module's
// own doc comment.
pub(crate) mod zoning_ui;
// A rolling, regression-based time-remaining estimator shared by the still-image
// export queue (`render::render_export::queue`) and the tilt-video export
// (`tilt::video_export::run`) -- see the module's own doc comment for why a
// regression over a window rather than an instantaneous rate.
mod progress_eta;

// Re-exported for the downstream binary that `lib.rs` describes.
pub use main_window::{MainWindowHandle, build_main_window};
// The view card's receiver for the UI harness; not part of the app.
#[cfg(feature = "ui-harness")]
pub use main_window::{HarnessResult, HarnessViewReceiver, harness_push_view_metrics};
// The palette title of a command, for the video harness; not part of the app.
#[cfg(any(test, feature = "ui-harness"))]
pub(crate) use commands::title_of as harness_command_title;
// What the UI harness reads of the editor; not part of the app.
#[cfg(feature = "ui-harness")]
pub use editor::{
    HarnessDesignTier, harness_design_dump, harness_design_generation, harness_design_revision,
    harness_design_tiers, harness_detail_asks, harness_optimize_candidate_identity,
    harness_paths_window, harness_preform_state,
    harness_publish_sweep, harness_publish_sweep_2d, harness_rebuild_paths_grid,
    harness_repeat_paths, harness_show_baseline_cells, harness_show_paths_result,
    harness_show_paths_view,
    harness_baseline_at_rest, harness_baseline_design_score, harness_baseline_has_masts,
    harness_baseline_reference_score,
    harness_solved_masts_generation, harness_stone_preview_is_off, harness_stone_state,
    harness_stone_status, harness_source_entry_id, PreviewStatus, harness_plane_counts, harness_forget_anchor_card,
    harness_solved_design_is_shared, harness_forget_picture_solve,
};
#[cfg(feature = "ui-harness")]
pub(crate) use remote::probe_live_dispatch;
// The library list's remote search, which the harness cannot reach without a library that
// answers the probe (`harness_support::search_remote_library`).
#[cfg(feature = "ui-harness")]
pub(crate) fn harness_search_remote_library(ui: &crate::MainWindow, address: &str) {
    let worker = crate::settings::WorkerSettings {
        address: address.to_owned(),
        ..crate::settings::WorkerSettings::default()
    };
    library::search::refresh_diagram_list_remote(ui, worker);
}
// The list's worker lives as long as the window; a scenario that refuses its start drops it first
// (`harness_support::retire_library_search_worker`).
#[cfg(feature = "ui-harness")]
pub(crate) fn harness_retire_library_search_worker() {
    library::search::retire_list_worker();
}
// Browsing a remote library without the probe, which the harness has no library to answer
// (`harness_support::browse_remote_library`).
#[cfg(feature = "ui-harness")]
pub(crate) fn harness_browse_remote_library(
    ui: &crate::MainWindow,
    source: &std::sync::Arc<std::sync::Mutex<crate::bridge::library::source::LibrarySource>>,
    address: &str,
) {
    let worker = crate::settings::WorkerSettings {
        address: address.to_owned(),
        ..crate::settings::WorkerSettings::default()
    };
    library::remote::browse_remote(ui, source, worker);
}

// The end of a mirror sync, which the harness has no coordinator to run
// (`harness_support::finish_mirror`).
#[cfg(feature = "ui-harness")]
pub(crate) fn harness_finish_mirror(
    ui: &crate::MainWindow,
    db: &std::sync::Arc<std::sync::Mutex<pleochroma_vault::db::sqlite::Database>>,
    source: &std::sync::Arc<std::sync::Mutex<crate::bridge::library::source::LibrarySource>>,
    new: &[i64],
    updated: &[i64],
) {
    use crate::bridge::library::mirror::{MirrorEnd, MirrorOutcome};
    let counts = pleochroma_library_mirror::MirrorCounts {
        new_count: new.len(),
        updated_count: updated.len(),
        total_found: new.len() + updated.len(),
        ..pleochroma_library_mirror::MirrorCounts::default()
    };
    let end = MirrorEnd {
        outcome: MirrorOutcome::Completed(counts),
        written: [new, updated].concat(),
    };
    library::remote::on_mirror_done(ui, db, source, &end);
}
// For the UI harness (`harness_support::release_window_state`); not part of the app.
#[cfg(feature = "ui-harness")]
pub(crate) use window_release::{live_holders, release_window_state};
// Whether an export is held as running, for the UI harness; not part of the app.
#[cfg(feature = "ui-harness")]
pub(crate) fn harness_export_queue_held() -> bool {
    render::render_export::queue::running_is_held()
}
#[cfg(feature = "ui-harness")]
pub use editor::{CompareSurface, SettledCompareView, harness_settled_view};

// The secondary windows' accessors for the UI harness (`harness_support`); not part of the app.
#[cfg(feature = "ui-harness")]
pub(crate) use {
    color_pattern::{
        close_window as harness_close_color_pattern, harness_open as harness_open_color_pattern,
        harness_render_requests as harness_color_pattern_renders, harness_second_drafts,
        harness_window as harness_color_pattern_window,
    },
    editor::{
        harness_compare_unsettled, harness_compare_window, harness_design,
        harness_design_from_record, harness_printed_proportions, harness_register_guide,
        harness_running_guide, harness_submit_panicking_solve, harness_trial_numbers,
    },
    library::local::apply_measured_metadata as harness_apply_measured_metadata,
    material_reference::{
        harness_window as harness_material_reference_window,
        harness_materials_changed as harness_material_reference_materials_changed,
        harness_work as harness_material_reference_work,
    },
    optics::draft_session::{DraftSession as HarnessDrafts, WeakDraftSession as HarnessWeakDrafts},
    rough_plan::{
        EXPORT_SUFFIX as ROUGH_PLAN_EXPORT_SUFFIX, HARNESS_SEED_PLAN_NAME, harness_locate_window,
        harness_planner_window, harness_rig_window, harness_seed_rough_color_plan,
        harness_colour_stored, harness_plan_contents, harness_plan_identity, harness_results_requests,
        harness_store_color_of,
        harness_axis_tip as harness_planner_axis_tip,
        harness_point_at as harness_planner_point_at,
        harness_view_camera as harness_planner_view_camera,
        harness_view_report as harness_planner_view_report,
        harness_view_unsettled as harness_planner_view_unsettled,
    },
};
#[cfg(feature = "ui-harness")]
pub use rough_plan::harness_seed_legend_plan;
// `gui::library::search::fetch` opens a read-only connection to the same on-disk
// design library for background search -- see `db_path`'s own doc comment.
#[cfg(test)]
pub(in crate::gui) use main_window::answer_while_locked;
pub(in crate::gui) use main_window::{db_path, reader_path};
// Flat re-exports: the callers in `gui` use these as `gui::X`.
pub(in crate::gui) use startup_settings::{
    color_space_from_index, is_c_axis_override_available, local_compute_target_from_index, local_preview_scale_from_index,
    refresh_lighting_preset_options, refresh_material_options,
};

use crate::MainWindow;
use anyhow::Context as _;
use slint::ComponentHandle;

/// Builds the main window, shows it and runs the event loop until it closes. `main` calls it
/// after the start-up steps that must come first, with the command line in `args`.
///
/// # Errors
///
/// Returns an error when the main window cannot be built or shown, when the window system ends
/// with one, or when a restart the user asked for cannot start the program again. The top
/// context of the error is a sentence for the user.
pub fn run_gui_with_args(args: &[std::ffi::OsString]) -> anyhow::Result<()> {
    const ENDED: &str = "Pleochroma Cut had to close. The window system ended with an error.";
    let handle = build_main_window()
        .context("Pleochroma Cut could not start. The main window could not be prepared.")?;
    // Whether the user has ever touched the side panel's layout, from the settings store's
    // snapshot. `fit_initial_window_size` needs only this flag (see `window_sizing`). The
    // stored layout was applied while the window was built, before the library was opened,
    // so nothing sets it after the fit.
    let editor_layout_touched = handle
        .settings_store
        .snapshot()
        .settings
        .layout_flags
        .editor_layout_touched;
    // Shown and run by hand, so that the monitor fit can be queued between `show` and the
    // event loop (the winit window only exists once the loop turns -- see `window_sizing`).
    handle
        .ui
        .show()
        .context("Pleochroma Cut could not start. The main window could not be shown.")?;
    window_sizing::fit_initial_window_size(&handle.ui, editor_layout_touched);
    // The window made winit's event loop, and with it the application delegate. The system
    // delivers the file of a cold start only when the loop runs. `install` logs a refusal.
    #[cfg(target_os = "macos")]
    macos_open::install();
    slint::run_event_loop().context(ENDED)?;
    crate::bridge::shader_cache::cancel();
    handle.ui.hide().context(ENDED)?;
    // A restart the user asked for (the RADV shader workaround question or the Preferences
    // switch): the window-close guard already ran and the settings are saved, so the program
    // starts again now. The new instance waits for this process to be gone, so it is started
    // after the window state is released and as late as possible.
    drop(handle);
    window_release::release_window_state();
    // An export that was cancelled by the close removes what it staged before it ends.
    if !export_run::wait_for_writers(std::time::Duration::from_secs(3)) {
        tracing::warn!("An export was still writing when the program ended");
    }
    // Remote connections parked for reuse live in a static, which is never dropped: closed
    // here, they end cleanly instead of being cut off when the process exits.
    crate::bridge::remote::remote_render::close_idle_connections();
    restart_if_asked(radv_workaround::take_pending_restart(), |restart| {
        radv_workaround::restart_process(args, &restart)
    })
}

/// Starts the program again with `start` when a restart is `pending`. A start that fails is an
/// error that says what to do.
fn restart_if_asked(
    pending: Option<radv_workaround::Restart>,
    start: impl FnOnce(radv_workaround::Restart) -> Result<(), String>,
) -> anyhow::Result<()> {
    let Some(restart) = pending else {
        return Ok(());
    };
    start(restart).map_err(|message| {
        anyhow::anyhow!(message).context(
            "Pleochroma Cut has closed for the restart, but it could not be started again. \
             Start it yourself.",
        )
    })
}

/// Shows a message in the last focused open window, or in the main window.
///
/// Warnings and errors wait for dismissal. Information and success messages
/// expire 3.5 seconds after their card is drawn.
pub fn show_toast(ui: &MainWindow, msg: &str, kind: MessageKind) {
    messages::tell(ui, msg, kind);
}

#[cfg(test)]
mod restart_tests {
    use super::{radv_workaround::Restart, restart_if_asked};
    use std::cell::Cell;

    #[test]
    fn a_failed_restart_is_returned_with_what_to_do() {
        let started = Cell::new(0);
        restart_if_asked(None, |_| {
            started.set(1);
            Ok(())
        })
        .expect("nothing was asked");
        assert_eq!(started.get(), 0);
        restart_if_asked(Some(Restart::default()), |_| {
            started.set(started.get() + 1);
            Ok(())
        })
        .expect("the program starts");
        assert_eq!(started.get(), 1);
        let error = restart_if_asked(Some(Restart::default()), |_| {
            Err("The program file is gone.".to_owned())
        })
        .expect_err("the start is refused");
        assert_eq!(
            error.to_string(),
            "Pleochroma Cut has closed for the restart, but it could not be started again. \
             Start it yourself."
        );
        assert_eq!(
            error.chain().nth(1).map(ToString::to_string),
            Some("The program file is gone.".to_owned())
        );
    }
}
