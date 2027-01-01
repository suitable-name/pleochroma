//! Test-only seams for the desktop UI harness (`tests/ui_harness`), compiled only with the
//! `ui-harness` Cargo feature.
//!
//! The harness is an integration test, so it can only reach what this crate exports. This
//! module exports the few private things it needs, and nothing else:
//!
//! * a **file-picker answer queue**, the **clipboard** and **opener** captures: one-line
//!   forwards to the `uiprobe-hooks` crate (`picker`, `clipboard`, `opener`). While the seams
//!   are armed (see [`disarm_seams`]), `gui::pickers::pick` opens no OS dialog: it takes the next
//!   queued answer ([`queue_picker_answer`]). A picker call with an empty queue answers
//!   "cancelled" and records an "unexpected file dialog" failure that the harness reads back with
//!   [`take_picker_failures`] and reports (the harness crate reads the same hooks queue);
//! * the **resolved settings and database paths** ([`settings_path`], [`database_path`]), so
//!   the harness can prove they lie inside its throw-away profile before any window is built;
//! * a clean **window close** ([`close_all_windows`]) that stops the render thread, which
//!   dropping a `gui::MainWindowHandle` alone does not.
//!
//! The hooks crate keeps its queues in process-global statics (not thread-locals) because the
//! picker is asked on the UI thread but the harness may inspect it from anywhere.

use slint::ComponentHandle;
use std::{
    cell::RefCell,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};

mod closing;
pub(crate) use closing::retire_main_window;
pub use closing::{
    close_all_windows, fail_next_shutdown, restart_design_file, take_radv_restart_request,
};
mod cutting_gate;
pub mod degree_writes;
mod editor_hold;
pub use editor_hold::with_editor_held;
mod fault_guard;
pub use fault_guard::ArmedFault;
mod focus;
pub use focus::{focus_is_in, focus_path, holder_questions, keyboard_holder, note_holder_question};
use fault_guard::OneShot;
mod generations;
mod holds;
use holds::Switch;
pub use holds::SwitchHold;
mod open_gate;
pub mod optical_pose;
mod seams;
pub use seams::end_scenario;
mod settings_file;
pub use settings_file::settings_on_disk;
pub(crate) mod message_seams;
mod raised;
pub(crate) use raised::note_raised;
pub use raised::raised_windows;
mod messages;
pub(crate) use messages::note_message;
pub use messages::{
    LoggedMessage, first_problem, message_after, message_mark, messages_since, with_message,
};
pub use message_seams::{
    ShownProblem, clear_messages, dismiss_message, raise_message, shown_messages, shown_problem,
    work_in,
};
mod survivors;
use survivors::{REGISTERED, registered_drafts};
pub(crate) use survivors::{register_drafts, register_editor_state, register_window};
pub use survivors::{
    database_released, editor_state_released, force_final_picture_handoff, live_holders,
    report_shutdown_leftovers, shutdowns_with_survivors,
};
mod vault_hold;
mod thread_gate;
#[cfg(feature = "ui-harness")]
pub use thread_gate::FILE_DIALOGS;
pub use thread_gate::{GateHold, ThreadGate};
mod writer_gate;
pub use cutting_gate::{
    CUTTING_LOADS, cutting_loads_delivered, cutting_pictures, end_cutting_worker,
    hold_cutting_design_busy,
};
pub(crate) use cutting_gate::{
    cutting_design_busy, note_cutting_load_delivered, note_cutting_picture, wait_cutting_load_gate,
};
pub use generations::{
    PlanSaveHold, SavedPlanReceipt, capture_plan_dispatch, hold_plan_save, last_deep_solve_end,
    last_save_action, opened_designs, plan_completion, planner_plan_contents, planner_plan_state,
    save_completion,
    plan_saves, preview_job_generation, preview_jobs_landed, render_generation, replan_requests,
    search_landed,
    solve_generation, surface_marks_placed, tutorial_event_count, tutorial_events,
};
pub(crate) use generations::{
    note_deep_solve, note_design_opened, note_frame_landed, note_plan_dispatched, note_plan_ended,
    note_plan_saved, note_save_ended,
    note_preview_job_landed, note_replan_requested, note_save_dispatched, note_search_landed, note_solve_landed,
    note_surface_marks_placed, note_tutorial_event,
};
pub use open_gate::{FOLDER_PROBES, OPEN_READS, open_reads_delivered, panic_next_open_read};
pub(crate) use open_gate::{
    note_open_read_delivered, take_open_read_panic, wait_folder_gate, wait_open_read_gate,
};
pub use vault_hold::{
    DesignLibraryHold, export_vault_reads, hold_design_library, save_preparation_threads,
};
pub(crate) use vault_hold::{note_export_vault_read, note_save_preparation_reading};
pub(crate) use writer_gate::{
    note_held_trial_score_finished, wait_color_solve_gate, wait_hdr_work_gate, wait_native_writer_gate,
};
pub use writer_gate::{
    ANGLE_SWEEPS, AUTO_SOLVE_WORKERS, COLOR_SOLVES, DEEP_SOLVE_WORKERS, EXPORT_MAP_CHECKS,
    HDR_WORK, LIBRARY_OPENINGS, LIBRARY_SEARCHES, NATIVE_WRITERS, PLAN_FORMAT_WORKERS,
    PLAN_WORKERS, SCRIPT_WRITES, STARTUP_SCANS, TRIAL_SCORE_WORKERS, VIDEO_COPY_MEASURES,
    WRITE_SOLVE_WORKERS, finished_held_trial_scores,
};
pub use crate::bridge::shader_cache::{ReportedBuild, report_a_build};
pub mod cutting_rows;
pub mod library_rows;
pub mod rough_color;
pub use rough_color::{add_rough_color_rig, prime_rough_color_wizard};

/// Positions of the stone menu's actions, from the planner's dispatcher.
pub mod stone_menu {
    pub use pleochroma_editor::rough_planner::axis::stone::{
        ACTION_FREE as FREE, ACTION_LOCK as LOCK, ACTION_POSE as POSE, ACTION_REASON as REASON,
        ACTION_REFIT as REFIT,
    };
}
pub mod variants;
pub mod verdicts;

mod batch_fault;
pub use batch_fault::panic_next_batch;
pub(crate) use batch_fault::take_batch_panic;
mod hover_diagnostics;
mod solid_view;
pub use solid_view::{SolidImages, lit_facets, observe_solid_images, solid_view_unsettled};
pub(crate) use solid_view::{SolidRasterRequest, note_solid_image, note_solid_resize};
pub mod tier_work;
pub mod view_work;
pub(crate) mod view_workers;
mod optical_beat;
pub use optical_beat::optical_beat_runs;
pub use hover_diagnostics::{
    FrameDiagnostics, FrameEvent, FrameFacts, HoverDiagnosticSnapshot, HoverObservation,
    HoverProbe, HoverViewport, clear_hover_diagnostics, hover_diagnostic_snapshot,
    record_frame, record_frame_event, record_hover_diagnostic,
};

pub use uiprobe_hooks::picker::Answer as PickerAnswer;
pub use pleochroma_net::atomic_write::{RefusedLinks, refuse_hard_links_in};

/// The index of the backdrop every later preview is drawn on.
#[must_use]
pub fn preview_backdrop() -> i32 {
    crate::bridge::preview_render::PreviewOptics::current()
        .backdrop()
        .index()
}

/// Why the drag handles are hidden right now: the first check that hides them, or
/// "placeable" when none does. For failure messages.
#[must_use]
pub fn handles_hidden_reason(ui: &crate::MainWindow) -> String {
    crate::gui::handles_hidden_reason(ui)
}

/// Every value the Meet Point rings are worked out from right now. For failure messages.
#[must_use]
pub fn meet_pick_report(ui: &crate::MainWindow) -> String {
    crate::gui::meet_pick_report(ui)
}

/// How many flat tiers the cut stone of the frame on screen holds; `None` for a frame of the
/// finished stone.
#[must_use]
pub fn shown_cut_tiers() -> Option<usize> {
    crate::gui::shown_cut_tiers()
}

/// How often the Stone tab's derived state of the Crystal Axis was worked out.
static AXIS_REFRESHES: AtomicUsize = AtomicUsize::new(0);

/// How often the Stone tab's derived state of the Crystal Axis was worked out since the start.
#[must_use]
pub fn axis_refreshes() -> usize {
    AXIS_REFRESHES.load(Ordering::Relaxed)
}

/// Counts one working out of the Stone tab's derived state.
pub(crate) fn note_axis_refresh() {
    AXIS_REFRESHES.fetch_add(1, Ordering::Relaxed);
}

/// How often a highlight of an index-wheel tooth was asked for, a clearing one included.
static TOOTH_HIGHLIGHTS: AtomicU64 = AtomicU64::new(0);

/// How often a highlight of an index-wheel tooth was asked for since the start.
#[must_use]
pub fn tooth_highlights() -> u64 {
    TOOTH_HIGHLIGHTS.load(Ordering::Relaxed)
}

/// Counts one call of the tooth highlight.
pub(crate) fn note_tooth_highlight() {
    TOOTH_HIGHLIGHTS.fetch_add(1, Ordering::Relaxed);
}

/// Delivers a landed solid frame stamped `generation` to the manipulation tools, with the
/// frame on screen; an older generation is a stale frame arriving late.
pub fn land_solid_frame(ui: &crate::MainWindow, generation: u64) {
    crate::gui::land_solid_frame(ui, generation);
}

/// The stone's projected screen bounds in the viewport's logical coordinates, as
/// `(min_x, min_y, max_x, max_y)`; `None` before a frame is drawn.
#[must_use]
pub fn solid_stone_bounds(ui: &crate::MainWindow) -> Option<(f32, f32, f32, f32)> {
    crate::gui::solid_stone_bounds(ui)
}


/// Whether the live viewport renders nothing (see [`disable_viewport_rendering`]).
static VIEWPORT_RENDERING_DISABLED: AtomicBool = AtomicBool::new(false);

/// Set by [`disarm_seams`]: the seams step aside for the real dialogs, clipboard and opener.
static SEAMS_DISARMED: AtomicBool = AtomicBool::new(false);

/// Switches the seams off for the rest of the process.
///
/// File dialogs open, the clipboard and the OS opener are used, the library is found where the
/// app always finds it, and a RADV restart really restarts.
///
/// The binary's `main` calls it, so a `ui-harness` build started as the app behaves like any
/// other. The harness drives the library in-process and never runs `main`, so its scenarios keep
/// every seam.
pub fn disarm_seams() {
    SEAMS_DISARMED.store(true, Ordering::Relaxed);
}

/// Whether the seams answer (see [`disarm_seams`]).
pub(crate) fn seams_armed() -> bool {
    !SEAMS_DISARMED.load(Ordering::Relaxed)
}

thread_local! {
    /// A separate token per launch: an old window's scan cannot complete a newer one's.
    static STARTUP_PREVIEW_SCAN: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// How many startup preview scans this process has spawned.
static STARTUP_PREVIEW_SCANS_STARTED: AtomicUsize = AtomicUsize::new(0);

/// How many startup preview scans have been spawned since the process began; a launch spawns
/// one, and only after the window's first event-loop turn.
#[must_use]
pub fn startup_preview_scans_started() -> usize {
    STARTUP_PREVIEW_SCANS_STARTED.load(Ordering::Acquire)
}

/// Marks the startup preview scan as pending until its UI result has been delivered.
/// This observes the real scan; it does not suppress it or dismiss its offer.
pub(crate) fn begin_startup_preview_scan() -> Arc<AtomicBool> {
    STARTUP_PREVIEW_SCANS_STARTED.fetch_add(1, Ordering::AcqRel);
    let pending = Arc::new(AtomicBool::new(true));
    STARTUP_PREVIEW_SCAN.with_borrow_mut(|slot| *slot = Some(Arc::clone(&pending)));
    pending
}

/// Whether the current launch can still deliver its initial preview-generation offer.
/// Read on the UI thread, after building the main window, while pumping its event loop.
#[must_use]
pub fn startup_preview_scan_pending() -> bool {
    STARTUP_PREVIEW_SCAN.with_borrow(|slot| {
        slot.as_ref()
            .is_some_and(|pending| pending.load(Ordering::Acquire))
    })
}

/// Makes every later launch skip the live viewport's ray tracing.
///
/// No GPU adapter is acquired and no frame is traced, as if the 3D view were an invisible tab
/// (the gemological metrics still update). Harness runs go in parallel: device churn crashed the
/// GPU driver, and parallel CPU tracing starved the planner. The harness never judges rendered
/// pixels, so nothing it checks depends on the traced image.
pub fn disable_viewport_rendering() {
    VIEWPORT_RENDERING_DISABLED.store(true, Ordering::Relaxed);
}

/// See [`disable_viewport_rendering`].
pub(crate) fn viewport_rendering_disabled() -> bool {
    VIEWPORT_RENDERING_DISABLED.load(Ordering::Relaxed)
}

/// Whether a render job waits after its first progress (see [`hold_render_jobs`]).
static RENDER_JOBS_HELD: Switch = Switch::new();

/// Holds a rendering job after its first progress until the guard is dropped or the job is
/// paused, cancelled or closed.
pub fn hold_render_jobs() -> SwitchHold {
    RENDER_JOBS_HELD.hold()
}

/// Releases the render-job holds kept for this scenario.
pub fn let_render_jobs_go() {
    seams::let_go(&RENDER_JOBS_HELD);
}

/// Whether render jobs are held after their first progress (see [`hold_render_jobs`]).
#[must_use]
pub fn render_jobs_held() -> bool {
    RENDER_JOBS_HELD.is_on()
}

/// Queues the answer for the next file dialog the app opens. Answers are consumed in order.
pub fn queue_picker_answer(answer: PickerAnswer) {
    uiprobe_hooks::picker::queue(answer);
}

/// Queues "the user picked `path`" for the next file dialog.
pub fn queue_picker_path(path: impl Into<PathBuf>) {
    uiprobe_hooks::picker::queue_path(path);
}

/// Queues "the user cancelled" for the next file dialog.
pub fn queue_picker_cancel() {
    uiprobe_hooks::picker::queue_cancel();
}

/// Number of queued answers no dialog has consumed yet (a scenario can assert it is zero).
#[must_use]
pub fn pending_picker_answers() -> usize {
    uiprobe_hooks::picker::pending()
}

/// Drops every queued answer.
pub fn clear_picker_answers() {
    uiprobe_hooks::picker::clear();
}

/// Removes and returns the "unexpected file dialog: ..." failures recorded so far.
#[must_use]
pub fn take_picker_failures() -> Vec<String> {
    uiprobe_hooks::picker::take_failures()
}

/// Called by `gui::pickers::pick` (feature `ui-harness` only): the answer for the dialog
/// described by `detail` (title, kind, suggested name). `None` means cancelled. An empty queue
/// records a failure and answers cancelled.
pub(crate) fn next_picker_answer(detail: &str) -> Option<PathBuf> {
    uiprobe_hooks::picker::next(detail)
}

pub mod captures;
pub use captures::{take_clipboard_writes, take_opened};
pub(crate) use captures::{capture_clipboard_write, capture_opened};

/// The settings file the app would read and write right now (follows the `APPDATA` /
/// `XDG_CONFIG_HOME` / `HOME` environment).
#[must_use]
pub fn settings_path() -> PathBuf {
    crate::settings::store::default_settings_path()
}

/// The design library database the app would open right now.
///
/// While the seams are armed that is the library file in the current working directory, whatever
/// the environment says; else the one [`crate::settings::store::default_library_path`] finds.
#[must_use]
pub fn database_path() -> PathBuf {
    crate::settings::store::default_library_path()
}

mod seeding;
pub use seeding::{
    delete_color_pattern_preset, seed_color_pattern_presets, seed_library_asc,
    seed_library_native, seed_patterned_material, seed_relative_zoned_material,
    stored_pattern_record,
};

mod solver_seams;
pub use solver_seams::{
    DEEP_SOLVE_TICKS, SOLVING_TICKS, SolveEntries, SolveEntry, TickLog, auto_solve_held_off,
    closing_notices_told, hold_auto_solve_off, hold_preview_rows, note_closing_notice,
    note_solve_entry, preview_rows_held,
    set_next_deep_solve_mast, solve_entries, submit_panicking_solve, solved_design_is_shared,
    forget_anchor_card, note_panel_built, note_stone_measured, panels_built, stones_measured_here,
    checks_run_here, note_check_run, note_write_solve_answer, write_solve_answers,
    forget_picture_solve,
};
pub(crate) use solver_seams::{override_deep_solve_mast, take_expected_injected_panic};

/// Whether the next Retarget check's edit validation fails (see [`fail_next_prevalidation`]).
static FAIL_NEXT_PREVALIDATION: OneShot<()> = OneShot::new();

/// Makes the next Retarget check that would be allowed fail its edit validation.
///
/// The worker reports the failure and leaves `Checking`, with Apply unavailable. The guard
/// disarms a fault that no check reached and reports it.
pub fn fail_next_prevalidation() -> ArmedFault {
    FAIL_NEXT_PREVALIDATION.arm((), "the failed validation of the next Retarget check")
}

/// Consumes the fault armed by [`fail_next_prevalidation`].
pub(crate) fn take_prevalidation_fault() -> bool {
    FAIL_NEXT_PREVALIDATION.take_if(|()| true).is_some()
}

mod live_marker;
pub use live_marker::{HeldMarker, hold_live_marker};
mod long_jobs;
pub use long_jobs::{HeldJob, hold_long_job, running_jobs};
mod paths;
pub use paths::{paths_window, repeat_paths};
mod thread_fault;
pub(crate) use thread_fault::take_thread_refusal;
pub use thread_fault::refuse_next_thread;
mod window_fault;
pub(crate) use window_fault::take_window_refusal;
pub use window_fault::refuse_next_window;
mod delivery_desk;
mod delivery_gates;
pub use delivery_gates::{
    DEEP_SOLVE_LANDINGS, DEEP_SOLVE_PROGRESS, DESIGN_LOOKUPS, DeliveryGate, DeliveryHold, HDR_ANSWERS,
    JOB_HDR_ANSWERS, LIBRARY_LOADS,
    LIBRARY_REFRESHES, OPTIMIZE_LANDINGS, PATTERN_LANDINGS, PLANNER_COLOR, PLANNER_ROWS,
    RANGE_TRACES, RETARGET_CHECKS, SHEET_TRACES, STONE_ZONING_LANDINGS, TILT_LANDINGS, VERDICT_FIX_PLANS,
    VERDICT_LANDINGS, control_next_options, fail_next_option_validation, probe_warm_ups, probes_idle,
};
mod environment;
mod library_source;
mod mirror;
pub(crate) use library_source::register_library_source;
pub use {library_source::browse_remote_library, mirror::finish_mirror};
pub(crate) use delivery_gates::{
    ProbeWorker, note_probe_warm_up, open_color_read, open_library_load, open_library_refresh,
    open_sheet_trace, option_validation_fault_armed, take_controlled_options,
    take_option_validation_fault,
};
pub use environment::{ActiveEnvironment, active_environment};
mod small_screen;
pub use small_screen::small_screen_layout;
mod shown_picture;
pub use shown_picture::{ShownPicture, shown_picture};

mod lighting_fault;
pub use lighting_fault::fail_next_design_lighting_write;
pub(crate) use lighting_fault::take_design_lighting_write_fault;

mod material_fault;
pub use material_fault::{fail_next_color_solve, refuse_next_material_apply};
pub(crate) use material_fault::{material_edit_or_fault, take_color_solve_fault};

mod exclusion_fault;
pub use exclusion_fault::fail_next_exclusion_write;
pub(crate) use exclusion_fault::take_exclusion_write_fault;

mod plan_fault;
pub use plan_fault::{end_next_plan_at_the_limit, fail_next_plan_format};
pub(crate) use plan_fault::{take_plan_format_fault, take_plan_limit_fault};

mod optimize_seams;
pub use optimize_seams::{
    LandingProbe, OptimizeFinish, OptimizeFinishWatch, latest_pattern_run, panic_next_optimize,
    pattern_base_solves, take_optimize_landings, watch_optimize_finish,
};
pub(crate) use optimize_seams::{
    count_pattern_base_solve, landing_probe, note_optimize_finish, note_optimize_landing,
    note_pattern_run, take_optimize_panic,
};

/// The lesson with the id `id` as the app runs it, or `None` when the app knows no such lesson.
///
/// It can be a built-in lesson or one the app generated: the "Build this design" lesson of a
/// library design, once it has been started. Call it on the UI thread, where the app keeps its
/// lessons.
#[must_use]
pub fn running_guide(id: &str) -> Option<pleochroma_editor::guide::Guide> {
    crate::gui::harness_running_guide(id)
}

/// Adds `guide` to the app's lessons, so a scenario can start one with a recipe of its own.
/// Call it on the UI thread.
///
/// # Errors
///
/// The catalogue refused the guide as unfit to run.
pub fn register_guide(guide: pleochroma_editor::guide::Guide) -> Result<(), String> {
    crate::gui::harness_register_guide(guide)
}

/// The palette title of the command `id`, from the app's own command table.
#[must_use]
pub fn command_title(id: &str) -> Option<&'static str> {
    crate::gui::harness_command_title(id)
}

/// The name of the plan [`seed_rough_color_plan`] stores, as the Saved Plans list shows it.
pub const ROUGH_COLOR_SEED_PLAN_NAME: &str = crate::gui::HARNESS_SEED_PLAN_NAME;

/// Stores a saved Rough Planner plan with a stored rough color; returns the plan's name.
///
/// The plan has a mesh rough, two layouts, a fixed two-zone fit and two small synthetic photos. It
/// goes in the design library database ([`database_path`]), for the Rough Color tutorial videos.
///
/// The rows are the ones the planner's Save and the wizard's Accept write (see
/// `gui::rough_plan::saved::harness_seed::seed_rough_color_plan`); the designs are the first
/// library designs with measured extents. Call it while the app is shut down, after the library is
/// in place. `poses` are the color wizard's poses of the stones of the first layout.
///
/// # Errors
///
/// The database cannot be opened, the library has no design, or a write fails.
pub fn seed_rough_color_plan(poses: &[u8]) -> Result<String, String> {
    let path = database_path();
    crate::gui::harness_seed_rough_color_plan(&path.to_string_lossy(), poses)
}

/// The sentence the planner hand-off shows when its color setup is forced to fail
/// ([`force_color_setup_failure`]).
pub const FORCED_COLOR_FAILURE: &str = crate::gui::rough_colour::adopt_link::FORCED_FAILURE;

/// Whether the color setup of a planned stone is forced to fail.
static COLOR_SETUP_FORCED_TO_FAIL: Switch = Switch::new();

/// Whether the physics color recipe section is held shown through view pushes.
static PHYSICS_SECTION_HELD: Switch = Switch::new();

/// Keeps the physics color recipe section and its mode toggle shown across view pushes until the
/// guard is dropped.
pub fn hold_physics_section() -> SwitchHold {
    PHYSICS_SECTION_HELD.hold()
}

/// Whether [`hold_physics_section`] is on (read by the physics view push).
#[must_use]
pub fn physics_section_held() -> bool {
    PHYSICS_SECTION_HELD.is_on()
}

/// Makes the color setup of a planned stone fail until the guard is dropped.
pub fn force_color_setup_failure() -> SwitchHold {
    COLOR_SETUP_FORCED_TO_FAIL.hold()
}

/// Whether [`force_color_setup_failure`] is on (read by `adopt_link::prepare_render`).
pub(crate) fn color_setup_forced_to_fail() -> bool {
    COLOR_SETUP_FORCED_TO_FAIL.is_on()
}

/// The editor design's girdle width (mm) and material name, read-only; `None` without a live
/// design.
#[must_use]
pub fn editor_stone_state() -> Option<(Option<f64>, Option<String>)> {
    crate::gui::harness_stone_state()
}

/// Sends the library list's remote search to the coordinator at `address`, as the window does
/// while it browses a remote library; the harness has no library that answers the probe.
pub fn search_remote_library(ui: &crate::MainWindow, address: &str) {
    crate::gui::harness_search_remote_library(ui, address);
}

/// Drops the worker of the library list, so that the next search starts a thread again and the
/// start can be refused.
pub fn retire_library_search_worker() {
    crate::gui::harness_retire_library_search_worker();
}

/// Hands the open Angle Sweep dialog a finished One Tier sweep; `false` without a dialog.
#[must_use]
pub fn publish_sweep(outcome: pleochroma_editor::sweep::SweepOutcome) -> bool {
    crate::gui::harness_publish_sweep(outcome)
}

/// Hands the open Angle Sweep dialog a finished Two Tiers sweep; `false` without a dialog.
#[must_use]
pub fn publish_sweep_2d(outcome: pleochroma_editor::sweep::Sweep2dOutcome) -> bool {
    crate::gui::harness_publish_sweep_2d(outcome)
}

/// A copy of the editor's live design, read-only; `None` without one.
#[must_use]
pub fn editor_design() -> Option<pleochroma_cut_core::Design> {
    crate::gui::harness_design()
}

pub use crate::gui::harness_source_entry_id as editor_source_entry_id;
pub use crate::gui::window_thread::take_blocking as take_window_thread_work;
pub use crate::gui::optics::color_variant_store::saved_variant_reads;

/// How often the Color Zoning card was presented since the process began.
static STONE_CARD_REFRESHES: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// How often the Color Zoning card was presented; a scenario compares two readings.
#[must_use]
pub fn stone_card_refreshes() -> usize {
    STONE_CARD_REFRESHES.load(std::sync::atomic::Ordering::SeqCst)
}

/// Counts one presentation of the Color Zoning card.
pub(crate) fn note_stone_card_refresh() {
    STONE_CARD_REFRESHES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

/// One flat tier of the editor's live design as stored; see [`editor_tiers`].
pub use crate::gui::HarnessDesignTier as EditorDesignTier;

/// The editor's live design gear tooth count and flat tiers, in stored order, with the signed
/// angles and raw index positions; `None` without a live design.
///
/// Unlike the tier rows' display texts (`angle_full` is unsigned), this is the geometry the
/// editor holds and solves: a negative zero culet differs from a positive zero table, and a
/// pavilion angle stays negative.
#[must_use]
pub fn editor_tiers() -> Option<(u32, Vec<EditorDesignTier>)> {
    crate::gui::harness_design_tiers()
}

/// Every field of the editor's live design as one text (two dumps are equal only when the
/// designs are); `None` without a live design.
#[must_use]
pub fn editor_design_dump() -> Option<String> {
    crate::gui::harness_design_dump()
}

/// Whether no preview is shown on the stone.
#[must_use]
pub fn stone_preview_is_off(ui: &crate::MainWindow) -> bool {
    crate::gui::harness_stone_preview_is_off(ui)
}

/// The plane counts of the solid frame on screen and of the traced stone.
#[must_use]
pub fn harness_plane_counts() -> Option<(usize, usize)> {
    crate::gui::harness_plane_counts()
}

/// Who holds the stone with a preview, in words, and what it shows; `None` without one.
#[must_use]
pub fn harness_stone_status(
    ui: &crate::MainWindow,
) -> Option<(String, crate::gui::PreviewStatus)> {
    crate::gui::harness_stone_status(ui)
}

/// The editor design's current generation (the number every replan job is stamped with); `None`
/// without a live design. See [`preview_job_generation`].
#[must_use]
pub fn editor_generation() -> Option<u64> {
    crate::gui::harness_design_generation()
}

/// The generation of the masts in the shared last-solved cache, if any.
#[must_use]
pub fn solved_masts_generation() -> Option<u64> {
    crate::gui::harness_solved_masts_generation()
}

/// Whether the shared last-solved cache holds masts stamped with the live design's generation;
/// a depth handle drag needs exactly these masts.
#[must_use]
pub fn solved_masts_match_design() -> bool {
    solved_masts_generation()
        .zip(editor_generation())
        .is_some_and(|(solved, live)| solved == live)
}

/// The editor's design revision `(design epoch, generation)`; `None` without a live design.
///
/// The epoch is the one the editor keeps for the open document
/// (`EditorState::design_epoch`, also the base of the color tickets): it is bumped when a different
/// design replaces the open one, so a wait for "this design is loaded" compares it with the value
/// read before the action. The generation moves with every edit of the same design.
#[must_use]
pub fn design_revision() -> Option<(u64, u64)> {
    crate::gui::harness_design_revision()
}

/// File name suffix of an exported Rough Planner plan (`gui::rough_plan::saved::naming`).
pub const ROUGH_PLAN_EXPORT_SUFFIX: &str = crate::gui::ROUGH_PLAN_EXPORT_SUFFIX;

pub mod notice;
mod popup_place;
pub use popup_place::{Placement, open_popup};
pub mod popups;
mod windows;
#[cfg(test)]
pub(crate) use windows::seed_pattern_variant_readback_fixture;
pub(crate) use windows::{
    note_ignored_library_opening, register_render_context, register_solid_preview,
    small_cpu_viewport_trace_held, stop_registered_viewport,
};
pub use windows::{allow_small_cpu_viewport_trace, ignored_library_openings};
pub use windows::{
    CompareSurface, PatternSide, SecondaryWindow, SettledCompareView, ShownWindow, WINDOW_TYPES,
    WindowReading, capture_checked, settled_compare_view,
    color_pattern_renders, color_pattern_window, compare_window, comparison_unsettled, export_queue_held, held_stone, help_window, is_window_open,
    land_beauty_frame, live_view_holds, live_view_traced, locate_window,
    material_reference_materials_changed, material_reference_window, material_reference_work,
    open_color_pattern_window, picture_scenes, privacy_verdict,
    render_context_address,
    render_material,
    rig_window, rough_color_window, rough_planner_window, save_checked, scan_shown_windows,
    screen_guard, seed_optical_map,
    shown_windows, swap_viewport_planes, traced_picture_current, traced_refractive_index,
    view_texts, window_name,
};

/// Why the Rough Planner's 3D view does not show its final picture yet, or `None` when it does.
///
/// It does when the newest frame is on screen at full size, no result scene is still being built,
/// and every small picture of the layouts is drawn or has failed.
#[must_use]
pub fn rough_planner_view_unsettled() -> Option<String> {
    crate::gui::harness_planner_view_unsettled()
}

/// The Rough Planner's 3D view state in one line (scene, frames, image area, picture size), for
/// a screenshot report.
#[must_use]
pub fn rough_planner_view_report() -> String {
    crate::gui::harness_planner_view_report()
}

/// Where the handle of the rough's crystal axis is in the view area, in logical pixels.
#[must_use]
pub fn rough_axis_tip() -> Option<(f32, f32)> {
    crate::gui::harness_planner_axis_tip()
}

/// Where the point `mm` of the rough frame is drawn in the planner's view area.
#[must_use]
pub fn rough_point_on_screen(mm: [f64; 3]) -> Option<(f32, f32)> {
    crate::gui::harness_planner_point_at(mm)
}

/// Yaw, pitch and distance of the camera of the Rough Planner's 3D view.
#[must_use]
pub fn rough_planner_camera() -> Option<[f32; 3]> {
    crate::gui::harness_planner_view_camera()
}

/// Lets go of the handles the application's thread-locals still hold after its main window
/// was dropped.
///
/// Those are the database, editor state, settings writer and kept secondary windows;
/// releasing them closes the window's database file so the profile can be wiped. Call it
/// after dropping the `MainWindowHandle`; building the next window does the same first.
pub fn release_window_state() {
    seams::end_held_jobs();
    crate::gui::release_window_state();
}

/// The entry of the Tilt Average Range combo for `degrees`.
///
/// A range that the combo does not offer gives the entry of the default range.
#[must_use]
pub fn tilt_range_index(degrees: u8) -> i32 {
    crate::gui::preferences::tilt_range_index_for(degrees)
}

mod camera;
pub use camera::{camera_frame_shift, camera_pan, camera_pose, fit_distance_now, light_pose};

/// One live dispatch of an `edge` x `edge` lane whose notes reach `ui`.
///
/// It dispatches the way the live view does: whether a chunk went out, `None` when the lane
/// could not be set up. The resolution settings stop at 4K, so a frame too large to travel is
/// reached only here.
#[must_use]
pub fn probe_live_dispatch(ui: &crate::MainWindow, edge: u32) -> Option<bool> {
    crate::gui::probe_live_dispatch(&ui.as_weak(), edge)
}

