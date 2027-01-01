//! The thread-locals outside the window registry and the app's shared statics.

use std::path::Path;

use pleochroma_rules::{ThreadLocalRow, assert_shared_statics_listed, assert_thread_locals_listed};

const MIN_FILES: usize = 1_400;
const STILL_UNREGISTERED: usize = 0;
const MIN_THREAD_LOCALS: usize = ALLOWED.len() + WINDOW_HOLDERS.len();
const MIN_SHARED_STATICS: usize = SHARED_STATICS.len();

const COUNTER: &str =
    "A request number; it keeps counting over the windows, so a late answer never matches.";
const MECHANISM: &str = "The registry of the window holders itself.";
const HARNESS: &str = "Read only by the test harness.";
const CONSTANT: &str = "Decoded from data compiled into the program.";
const WEAK: &str = "A weak handle on the settings writer; it keeps nothing alive.";
const PREFERENCE: &str = "The high-contrast choice of the program; every window starts in it.";
const SETTING: &str = "A setting of the program, the same for every window.";
const PROCESS: &str =
    "Shared by the whole process: a table, a pool, a gate or a start that happens once. It holds nothing of a window.";
const TEST: &str = "Used by unit tests only.";
const UNREGISTERED: &str = "State of a window that is not registered yet.";

const ALLOWED: &[ThreadLocalRow] = &[
    (
        "src/bridge/render_thread/benchmark/tests.rs",
        "LINES",
        HARNESS,
    ),
    ("src/gui/background/guard.rs", "PANIC_IN", TEST),
    (
        "src/gui/background/reply.rs",
        "CAPTURED",
        "Unit tests capture reply posting on their calling thread for a scope. A guard restores the previous poster when the scope ends, including on panic.",
    ),
    ("src/gui/batch/stored_materials.rs", "RECIPES_READ", TEST),
    ("src/gui/editor/auto_solve/dispatch.rs", "LAST_KNOWN_MASTS", TEST),
    ("src/gui/editor/body_color_combo/tests/allocations.rs", "ALLOCATED", HARNESS),
    ("src/gui/editor/callbacks/retarget_actions/snapshot.rs", "ORIGINAL_EPOCH", COUNTER),
    ("src/gui/editor/callbacks/retarget_actions/snapshot.rs", "SNAPSHOT_EPOCH", COUNTER),
    ("src/gui/editor/guide/perform.rs", "SERIAL", COUNTER),
    ("src/gui/editor/native_io/save/writing.rs", "NEXT_NATIVE_SAVE_KEY", COUNTER),
    ("src/gui/editor/native_io/solve.rs", "NEXT_SOLVE_KEY", COUNTER),
    ("src/gui/editor/optimize_panel/space.rs", "SPACE_BUILDS", TEST),
    ("src/gui/editor/optimize_panel/pattern_job.rs", "NEXT_RUN", COUNTER),
    ("src/gui/editor/state/rows.rs", "CHECKS_RUN_HERE", TEST),
    ("src/gui/editor/verdict/mod.rs", "NUMBERS", COUNTER),
    ("src/gui/editor/view/solved_fields.rs", "BUILT", TEST),
    ("src/gui/help/figures.rs", "DECODED", CONSTANT),
    ("src/gui/library/local/import/file_read.rs", "CHUNKS", TEST),
    ("src/gui/library/local/import/file_read.rs", "OPENED", TEST),
    ("src/gui/library/local/import/importer.rs", "PANIC_NEXT_LOOK", TEST),
    ("src/gui/library/local/import/listing.rs", "READS", TEST),
    ("src/gui/library/local/import/pipeline.rs", "PANIC_ON", TEST),
    ("src/gui/library/local/import/report.rs", "LOOKS", TEST),
    ("src/gui/library/row_write.rs", "BINDS", TEST),
    ("src/gui/library/search/dispatch.rs", "STARTED", TEST),
    ("src/gui/light_rows.rs", "BUILT", TEST),
    ("src/gui/main_window/state/view_card.rs", "READOUTS", TEST),
    ("src/gui/pickers.rs", "TEST_PICK_ANSWER", HARNESS),
    ("src/gui/preferences.rs", "HIGH_CONTRAST", PREFERENCE),
    ("src/gui/render/design_lighting/numbers.rs", "NUMBERS", COUNTER),
    ("src/gui/render_jobs/view/session.rs", "GENERATION", COUNTER),
    ("src/gui/render_jobs/view/session.rs", "MAP_CHOICES", COUNTER),
    ("src/gui/render_jobs/view/update.rs", "REQUEST", COUNTER),
    ("src/gui/tilt/extras.rs", "STROKES", TEST),
    (
        "src/gui/tilt/video_export/frames/tray.rs",
        "RADII_MEASURED",
        TEST,
    ),
    ("src/gui/tilt/video_export/params.rs", "POSE_LISTS", TEST),
    (
        "src/gui/tilt/video_export/ownership/records.rs",
        "HASHED",
        TEST,
    ),
    ("src/gui/rough_colour/preview.rs", "PREDICTORS", TEST),
    ("src/gui/window_front.rs", "RAISED", HARNESS),
    ("src/gui/window_local.rs", "HELD", MECHANISM),
    ("src/gui/window_local.rs", "SLOT", MECHANISM),
    ("src/gui/window_thread.rs", "BLOCKING", HARNESS),
    ("src/gui/window_thread.rs", "IS_WINDOW", MECHANISM),
    ("src/harness_kit/effects.rs", "SCENARIO", HARNESS),
    ("src/harness_kit/part.rs", "PART", HARNESS),
    ("src/harness_support.rs", "STARTUP_PREVIEW_SCAN", HARNESS),
    (
        "src/harness_support/captures.rs",
        "CURRENT",
        "A capture guard attributes clipboard and opener results to the active harness scope, including on dispatched workers. Dropping the guard restores the previous scope.",
    ),
    ("src/harness_support/library_source.rs", "SOURCE", HARNESS),
    (
        "src/harness_support/optimize_seams.rs",
        "WATCHED_FINISH",
        "A weak observation of one held harness Optimize request on the UI thread. Only the matching request reports its result, and dropping its observer ends the watch.",
    ),
    ("src/harness_support/seams.rs", "KEPT", HARNESS),
    (
        "src/harness_support/solid_view.rs",
        "IMAGES",
        "The UI harness records delivered Solid image generations through a weak log. The observation owns the log and dropping it ends recording.",
    ),
    ("src/harness_support/survivors.rs", "REGISTERED", HARNESS),
    ("src/harness_support/thread_fault.rs", "REFUSED", HARNESS),
    (
        "src/harness_support/view_workers.rs",
        "CURRENT",
        "The harness tracks a launch's workers to drain them at shutdown. Retirement clears the UI thread's registration, while workers inherit their owner's tracker until they exit.",
    ),
    ("src/harness_support/window_fault.rs", "REFUSED", HARNESS),
    (
        "src/harness_support/windows.rs",
        "IGNORED_LIBRARY_OPENINGS",
        "A harness counter of late first-open replies rejected after a window closes. Comparing the count before and after releasing a held reply proves it was ignored without keeping the window alive.",
    ),
    ("src/local_time.rs", "TEST_OFFSET", TEST),
    ("src/settings/persist.rs", "INSTALLED", WEAK),
];

const WINDOW_HOLDERS: &[ThreadLocalRow] = &[];

const SHARED_STATICS: &[ThreadLocalRow] = &[
    ("src/gui/background/reply.rs", "NEXT_REPLY", COUNTER),
    ("src/bridge/export_thread/remote/dispatch/run_batch.rs", "NEXT_REQUEST_ID", COUNTER),
    ("src/bridge/export_thread/remote/final_image.rs", "FINAL_PICTURE_HISTORY", PROCESS),
    ("src/bridge/preview_render.rs", "THUMBNAIL_BACKDROP", SETTING),
    ("src/bridge/preview_render/cpu_permits.rs", "CPU_PERMITS", PROCESS),
    ("src/bridge/preview_render/fingerprint.rs", "TABLE", PROCESS),
    (
        "src/bridge/remote/enroll/folders.rs",
        "UNPROTECTED",
        "A process-wide count of in-flight or failed certificate lease acquisitions per bundle root. It prevents cleanup by another window in the process until the last guard for that root drops.",
    ),
    ("src/bridge/remote/hdr_asset.rs", "REGISTRY", PROCESS),
    ("src/bridge/remote/live_lane/tests.rs", "ORIGIN", TEST),
    ("src/bridge/remote/rediscover.rs", "HANDLER", PROCESS),
    ("src/bridge/remote/remote_render/connection/handshake.rs", "CACHE", PROCESS),
    ("src/bridge/remote/remote_render/connection/payload_setting.rs", "CHOICE", SETTING),
    ("src/bridge/remote/remote_render/connection/pool.rs", "POOL", PROCESS),
    ("src/bridge/remote/route.rs", "ROUTES", PROCESS),
    ("src/bridge/render_thread/trace_state.rs", "NEXT_STAMP", COUNTER),
    ("src/bridge/shader_cache.rs", "CANCEL", PROCESS),
    ("src/bridge/shader_cache.rs", "HANDOFF", PROCESS),
    ("src/bridge/shader_cache.rs", "STARTED", PROCESS),
    ("src/gui/color_pattern/session.rs", "NEXT_SESSION", COUNTER),
    ("src/gui/color_pattern/session.rs", "NEXT_SHOWN", COUNTER),
    ("src/gui/editor/auto_solve/runtime.rs", "LAST_SOLVE", COUNTER),
    ("src/gui/editor/callbacks/retarget_actions/check_run.rs", "CHECK_SERIAL", COUNTER),
    ("src/gui/editor/callbacks/retarget_actions/mod.rs", "SEARCH_RUNS", COUNTER),
    ("src/gui/editor/callbacks/retarget_actions/optimize_run.rs", "PROBE_SERIAL", COUNTER),
    ("src/gui/editor/callbacks/tier_actions/explore_commands/window.rs", "PROBE_SERIAL", COUNTER),
    ("src/gui/editor/callbacks/tier_actions/explore_commands/window.rs", "SERIAL", COUNTER),
    ("src/gui/editor/compare/host.rs", "LAST_SESSION_ID", COUNTER),
    ("src/gui/editor/compare/render/tests.rs", "POSTED", TEST),
    ("src/gui/editor/explore/pictures.rs", "NEXT_PICTURES", COUNTER),
    ("src/gui/editor/ri_chart/layout.rs", "BUILT_IN", PROCESS),
    ("src/gui/editor/explore/state.rs", "NEXT_RUN", COUNTER),
    ("src/gui/editor/explore/state.rs", "NEXT_RUN_ID", COUNTER),
    ("src/gui/editor/landing.rs", "NEXT_ACTION_TOKEN", COUNTER),
    ("src/gui/editor/optimize_panel/pattern_job.rs", "GATE", PROCESS),
    ("src/gui/editor/ri_range/worker.rs", "CACHE", PROCESS),
    ("src/gui/editor/state/core.rs", "NEXT_LOAD_REQUEST", COUNTER),
    ("src/gui/editor/state/design_identity.rs", "COUNTER", COUNTER),
    ("src/gui/editor/state/history.rs", "ORIGIN", PROCESS),
    ("src/gui/editor/stone_pattern/typical.rs", "LANDING_NUMBER", COUNTER),
    ("src/gui/long_jobs.rs", "NEXT_JOB", COUNTER),
    ("src/gui/main_window.rs", "LIBRARY_PATH", PROCESS),
    ("src/gui/messages.rs", "NEXT_WINDOW", COUNTER),
    ("src/gui/main_window/state/harness_view.rs", "HAND_RESULT_SHOWN", HARNESS),
    ("src/gui/optics/color_variant_store.rs", "WRITES", COUNTER),
    (
        "src/gui/optics/color_variant_store/saved_lists.rs",
        "READS",
        HARNESS,
    ),
    ("src/gui/preferences.rs", "HIGH_CONTRAST_SHARED", SETTING),
    ("src/gui/preferences.rs", "TILT_RANGE_SHARED", SETTING),
    ("src/gui/radv_workaround.rs", "DISPATCHING", PROCESS),
    ("src/gui/radv_workaround.rs", "RESTART", PROCESS),
    ("src/gui/render_jobs/controller/ownership.rs", "MEMORY_CLAIMS", PROCESS),
    ("src/gui/render_jobs/edit/seed.rs", "NEXT_DIALOG_GENERATION", COUNTER),
    ("src/gui/render_jobs/tests.rs", "NEXT", TEST),
    ("src/gui/rough_colour/wizard/host.rs", "NEXT_TICKET", COUNTER),
    ("src/gui/rough_plan/locate/rig_window/calibration.rs", "NEXT_TICKET", COUNTER),
    ("src/gui/rough_plan/locate/window/flow.rs", "NEXT_TICKET", COUNTER),
    ("src/gui/rough_plan/mesh_task.rs", "NEXT_TICKET", COUNTER),
    ("src/gui/startup_file.rs", "REQUESTED", PROCESS),
    ("src/gui/window_close.rs", "NEXT_CLOSE_REQUEST", COUNTER),
    ("src/local_time.rs", "CLOCK", PROCESS),
    ("src/publish.rs", "SWEPT", PROCESS),
    ("src/publish/write_queue.rs", "REGISTRY", PROCESS),
    ("src/settings/preset_identity.rs", "SEQUENCE", COUNTER),
    ("src/settings/store.rs", "COUNTER", COUNTER),
];

fn rows() -> Vec<ThreadLocalRow> {
    ALLOWED.iter().chain(WINDOW_HOLDERS).copied().collect()
}

#[test]
fn every_thread_local_of_this_app_is_listed_with_its_reason() {
    assert_thread_locals_listed(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &["src"],
        &rows(),
        MIN_FILES,
        MIN_THREAD_LOCALS,
    );
}

#[test]
fn every_shared_static_of_this_app_is_listed_with_its_reason() {
    assert_shared_statics_listed(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &["src"],
        &["src/harness_"],
        SHARED_STATICS,
        1_300,
        MIN_SHARED_STATICS,
    );
}

#[test]
fn the_unregistered_holders_only_get_fewer() {
    let count = rows()
        .into_iter()
        .chain(SHARED_STATICS.iter().copied())
        .filter(|&(_, _, reason)| reason == UNREGISTERED)
        .count();
    assert_eq!(count, STILL_UNREGISTERED);
}
