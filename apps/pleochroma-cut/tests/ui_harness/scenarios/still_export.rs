//! Scenarios: the still export from the click on. The dialog is held while the export is
//! prepared, the values are those of the click, Cancel ends the preparation, the window stays
//! usable while the HDR map files are looked at, and the Simple interface says which hidden
//! setting is in use.
//!
//! The preparation is held at the look at the map files (`harness_support::EXPORT_MAP_CHECKS`),
//! so the order is fixed, not timed.

mod settle;

pub(super) use settle::{expect_small_pngs, observation as still_export_observation, pictures_written};
use settle::{Completion, await_state, jobs_added};
use super::{
    Scenario,
    dialogs::edit_design,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    files::save_as,
    hdr_lighting::{expect_shown, load, load_and_wait, save_preset, template, traces, write_map},
};
use crate::support::{Ctx, SettingsSeed, app::pump, library_designs};
use pleochroma_cut::{
    EditorModel, ExportModel, ExportRunModel, LibraryModel, MainWindow, PreferencesModel,
    RenderJobsModel, SettingsModel, TiltVideoExportModel, ViewportModel, harness_support,
};
use slint::{ComponentHandle, Model, ModelRc};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How long an export is waited for.
const EXPORT_BOUND: Duration = Duration::from_secs(120);
/// How long "nothing late happens" is watched.
const QUIET: Duration = Duration::from_millis(500);
/// The saved lighting with a map, as `save_preset` names it.
const PRESET: &str = "Harness Map";
/// The note of the Simple interface.
const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";
const PREPARING_SENTENCE: &str = "An export is being prepared. Wait for it or cancel it.";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_second_start_while_the_first_is_prepared_is_refused",
            seed: small_still_cpu_seed,
            run: a_second_start_is_refused,
        },
        Scenario {
            name: "the_dialog_as_it_was_at_the_click_is_exported",
            seed: small_still_cpu_seed,
            run: the_dialog_as_it_was_at_the_click,
        },
        Scenario {
            name: "cancel_while_preparing_starts_nothing_and_unlocks_the_dialog",
            seed: small_still_cpu_seed,
            run: cancel_while_preparing,
        },
        Scenario {
            name: "the_window_answers_while_the_map_files_are_checked",
            seed: small_still_cpu_seed,
            run: the_window_answers,
        },
        Scenario {
            name: "an_export_does_not_wait_for_the_maps_of_the_lighting_tab",
            seed: small_still_cpu_seed,
            run: no_wait_for_the_lighting_tab,
        },
        Scenario {
            name: "a_cancelled_export_is_forgotten",
            seed: existing_install,
            run: a_cancelled_export_is_forgotten,
        },
        Scenario {
            name: "a_remembered_bounce_cap_is_announced_in_the_simple_dialog",
            seed: four_bounces,
            run: |ctx| announced(ctx, 1),
        },
        Scenario {
            name: "the_default_bounce_cap_is_not_announced_in_the_simple_dialog",
            seed: twelve_bounces,
            run: |ctx| announced(ctx, 0),
        },
        Scenario {
            name: "an_invalid_size_is_refused_before_the_folder_is_asked",
            seed: existing_install,
            run: an_invalid_size_is_refused_before_the_folder,
        },
        Scenario {
            name: "an_export_of_the_open_design_carries_its_name",
            seed: small_still_cpu_seed,
            run: an_export_of_the_open_design_carries_its_name,
        },
        Scenario {
            name: "an_export_of_a_product_shot_builds_no_solid_on_the_window_thread",
            seed: small_still_cpu_seed,
            run: an_export_of_a_product_shot_builds_no_solid_on_the_window_thread,
        },
    ]
}

/// An existing install using the CPU for real small renders under parallel harness load.
pub(super) fn small_still_cpu_seed() -> SettingsSeed {
    SettingsSeed::Raw(
        "[settings]\nlocal_compute_target = \"Cpu\"\n\n[settings.update_check]\nenabled = false\n"
            .into(),
    )
}

/// What a scenario of this file exports.
pub(super) struct Setup {
    /// The export folder, chosen at the first start.
    pub(super) folder: PathBuf,
    /// The row of the ticked lighting in the dialog's list.
    row: i32,
}

/// An export folder to be picked and one saved lighting with a map, offered for export and
/// ticked. A design must be open.
pub(super) fn ticked_map_lighting(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    label: &str,
) -> Option<Setup> {
    let setup = map_lighting(ctx, ui, label)?;
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(setup.folder.clone());
    Some(setup)
}

/// Offers and ticks the lighting, leaving the export folder answer to the caller.
fn map_lighting(ctx: &mut Ctx<'_>, ui: &MainWindow, label: &str) -> Option<Setup> {
    let map = write_map(ctx, &format!("{label}.hdr"), 0x40)?;
    if !(load_and_wait(ctx, ui, &map) && save_preset(ctx, ui)) {
        return None;
    }
    let viewport = ui.global::<ViewportModel>();
    let id = viewport
        .get_lighting_presets()
        .iter()
        .find(|preset| preset.name.as_str() == PRESET)
        .map(|preset| preset.id);
    let Some(id) = id else {
        ctx.expect(false, "preset-listed", "the saved lighting is not listed");
        return None;
    };
    viewport.invoke_toggle_preset_export_usable(id, true);
    let export = ui.global::<ExportModel>();
    export.invoke_populate_fanout_presets();
    let row = export
        .get_fanout_presets()
        .iter()
        .position(|preset| preset.name.as_str() == PRESET)
        .and_then(|row| i32::try_from(row).ok());
    let Some(row) = row else {
        ctx.expect(
            false,
            "preset-offered",
            "the lighting is not offered for export",
        );
        return None;
    };
    export.invoke_toggle_preset_selected(row);
    let folder = ctx.scratch_file(label);
    let made = fs::create_dir_all(&folder).is_ok();
    ctx.expect(
        made,
        "export-folder",
        "the export folder could not be created",
    )
    .then_some(Setup { folder, row })
}

/// An export folder to be picked and the lightings `names`, offered for export and ticked. A
/// design must be open.
pub(super) fn ticked_lightings(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    label: &str,
    names: &[&str],
) -> Option<PathBuf> {
    let viewport = ui.global::<ViewportModel>();
    let export = ui.global::<ExportModel>();
    for name in names {
        let id = viewport
            .get_lighting_presets()
            .iter()
            .find(|preset| preset.name.as_str() == *name)
            .map(|preset| preset.id);
        let Some(id) = id else {
            ctx.expect(false, "preset-listed", format!("{name} is not listed"));
            return None;
        };
        viewport.invoke_toggle_preset_export_usable(id, true);
    }
    export.invoke_populate_fanout_presets();
    for name in names {
        let row = export
            .get_fanout_presets()
            .iter()
            .position(|preset| preset.name.as_str() == *name)
            .and_then(|row| i32::try_from(row).ok());
        let Some(row) = row else {
            ctx.expect(false, "preset-offered", format!("{name} is not offered"));
            return None;
        };
        export.invoke_toggle_preset_selected(row);
    }
    let folder = ctx.scratch_file(label);
    let made = fs::create_dir_all(&folder).is_ok();
    ctx.expect(
        made,
        "export-folder",
        "the export folder could not be created",
    )
    .then(|| {
        harness_support::clear_picker_answers();
        harness_support::queue_picker_path(folder.clone());
        folder
    })
}

/// "Presentation" and the Grading tray are measured off the window thread, by Start Export and
/// by Add to Queue.
fn an_export_of_a_product_shot_builds_no_solid_on_the_window_thread(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let names = ["Presentation", "Grading tray"];
    let Some(folder) = ticked_lightings(ctx, &ui, "measured", &names) else {
        return;
    };
    let _ = harness_support::take_window_thread_work();
    press_start(&ui);
    if !pictures_written(ctx, &ui, &folder, "three pictures are written", 3) {
        return;
    }
    let jobs = ui.global::<RenderJobsModel>();
    let rows = jobs.get_rows().row_count();
    jobs.invoke_add_still_jobs(32, 32, 1, 0, 0, 4);
    if !jobs_added(ctx, &ui, "three jobs are added", rows + 3) {
        return;
    }
    let work = format!("{:?}", harness_support::take_window_thread_work());
    ctx.expect(
        !work.contains("the solid of the stone"),
        "solid-off-the-window-thread",
        work,
    );
    harness_support::clear_picker_answers();
}

fn prepared(ctx: &mut Ctx<'_>, label: &str) -> Option<(MainWindow, Setup)> {
    if !template(ctx) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let setup = ticked_map_lighting(ctx, &ui, label)?;
    Some((ui, setup))
}

fn png_names(folder: &Path) -> Vec<String> {
    fs::read_dir(folder).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| Path::new(name).extension().is_some_and(|ext| ext == "png"))
                .collect()
        },
    )
}

/// Presses Start Export: 32 x 32, 1 sample, sRGB, Local, 4 bounces.
pub(super) fn press_start(ui: &MainWindow) {
    ui.global::<ExportModel>()
        .invoke_start_export(32, 32, 1, 0, 0, 4);
}

fn two_pictures_written(ctx: &mut Ctx<'_>, ui: &MainWindow, folder: &Path) -> bool {
    pictures_written(ctx, ui, folder, "two pictures are written", 2)
}

fn a_second_start_is_refused(ctx: &mut Ctx<'_>) {
    let Some((ui, setup)) = prepared(ctx, "second-start") else {
        return;
    };
    let export = ui.global::<ExportModel>();
    let hold = harness_support::EXPORT_MAP_CHECKS.block();
    press_start(&ui);
    ctx.expect(
        export.get_preparing() == 1 && ui.global::<ExportRunModel>().get_running(),
        "first-press-holds",
        format!("preparing {}", export.get_preparing()),
    );
    let mark = harness_support::message_mark();
    press_start(&ui);
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.iter()
            .any(|message| message.text == PREPARING_SENTENCE),
        "second-press-refused",
        format!("the second press said {said:?}"),
    );
    drop(hold);
    if !two_pictures_written(ctx, &ui, &setup.folder) {
        return;
    }
    let stayed = crate::support::stays("no further picture", QUIET, || {
        png_names(&setup.folder).len() == 2
    });
    ctx.expect(stayed.is_ok(), "one-export", format!("{stayed:?}"));
    harness_support::clear_picker_answers();
}

fn the_dialog_as_it_was_at_the_click(ctx: &mut Ctx<'_>) {
    let Some((ui, setup)) = prepared(ctx, "at-the-click") else {
        return;
    };
    let export = ui.global::<ExportModel>();
    let hold = harness_support::EXPORT_MAP_CHECKS.block();
    press_start(&ui);
    export.invoke_filename_template_changed("later".into());
    export.invoke_toggle_preset_selected(setup.row);
    export.invoke_populate_fanout_presets();
    drop(hold);
    if !two_pictures_written(ctx, &ui, &setup.folder) {
        return;
    }
    let names = png_names(&setup.folder);
    ctx.expect(
        names.iter().all(|name| !name.starts_with("later")),
        "old-template",
        format!("the files are {names:?}"),
    );
    harness_support::clear_picker_answers();
}

fn cancel_while_preparing(ctx: &mut Ctx<'_>) {
    let Some((ui, setup)) = prepared(ctx, "cancelled") else {
        return;
    };
    let export = ui.global::<ExportModel>();
    let hold = harness_support::EXPORT_MAP_CHECKS.block();
    press_start(&ui);
    if !await_state(
        ctx, &ui, "the look is held", Completion::Render,
        || hold.waiting() == 1,
        || format!("HDR map check waiters {}", hold.waiting()),
    ) {
        return;
    }
    export.invoke_cancel_export();
    drop(hold);
    let status = export.get_status_message().to_string();
    ctx.expect(
        status == "Export cancelled." && export.get_preparing() == 0,
        "start-cancelled",
        format!("status {status:?}, preparing {}", export.get_preparing()),
    );
    let stayed = crate::support::stays("nothing is written", QUIET, || {
        png_names(&setup.folder).is_empty()
    });
    ctx.expect(stayed.is_ok(), "no-file", format!("{stayed:?}"));
    ctx.expect(
        harness_support::live_view_holds() == Some(0),
        "nothing-held",
        "the live view is held after the cancel",
    );
    press_start(&ui);
    if !two_pictures_written(ctx, &ui, &setup.folder) {
        return;
    }

    let jobs = ui.global::<RenderJobsModel>();
    let rows = jobs.get_rows().row_count();
    let hold = harness_support::EXPORT_MAP_CHECKS.block();
    jobs.invoke_add_still_jobs(32, 32, 1, 0, 0, 4);
    if !await_state(
        ctx, &ui, "the look is held again", Completion::Queue,
        || hold.waiting() == 1,
        || format!("queue HDR map check waiters {}", hold.waiting()),
    ) {
        return;
    }
    export.invoke_cancel_export();
    drop(hold);
    pump(500);
    let status = export.get_status_message().to_string();
    ctx.expect(
        status == "Nothing was added."
            && export.get_preparing() == 0
            && jobs.get_rows().row_count() == rows,
        "add-cancelled",
        format!("status {status:?}, {} rows", jobs.get_rows().row_count()),
    );
    harness_support::clear_picker_answers();
}

fn the_window_answers(ctx: &mut Ctx<'_>) {
    let Some((ui, setup)) = prepared(ctx, "answers") else {
        return;
    };
    let export = ui.global::<ExportModel>();
    let _ = harness_support::take_window_thread_work();
    let hold = harness_support::EXPORT_MAP_CHECKS.block();
    press_start(&ui);
    let ran = Arc::new(AtomicBool::new(false));
    let marker = Arc::clone(&ran);
    let posted = slint::invoke_from_event_loop(move || marker.store(true, Ordering::SeqCst));
    ctx.expect(posted.is_ok(), "marker-posted", format!("{posted:?}"));
    if !await_state(
        ctx, &ui, "the window answers while the look is held", Completion::Render,
        || ran.load(Ordering::SeqCst) && hold.waiting() == 1,
        || format!("UI marker ran {}; HDR map check waiters {}", ran.load(Ordering::SeqCst), hold.waiting()),
    ) {
        return;
    }
    let status = export.get_status_message().to_string();
    ctx.expect(
        status == "Checking the HDR maps..." && !export.get_is_exporting(),
        "look-is-shown",
        format!("status {status:?}"),
    );
    drop(hold);
    if !two_pictures_written(ctx, &ui, &setup.folder) {
        return;
    }
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "no-disk-on-the-window-thread",
        format!("{work:?}"),
    );
    harness_support::clear_picker_answers();
}

/// A Load of the Lighting tab is held on the shared HDR worker while an export and Add to
/// Queue run. Fails when a picture waits behind it.
fn no_wait_for_the_lighting_tab(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(setup) = map_lighting(ctx, &ui, "lanes") else {
        return;
    };
    let Some(other) = write_map(ctx, "lanes-other.hdr", 0x80) else {
        return;
    };
    let jobs = ui.global::<RenderJobsModel>();
    let rows = jobs.get_rows().row_count();
    let hold = harness_support::HDR_WORK.block();
    load(&ui, &other);
    if !ctx.wait_for("the worker holds the Load", EXPORT_BOUND, || {
        hold.waiting() == 1
    }) {
        return;
    }
    if !ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "hdr-picker-answered",
        "the held Load did not consume its file answer",
    ) {
        return;
    }
    // The HDR file picker has answered. Only now stage the separate export folder picker.
    let export = ui.global::<ExportModel>();
    let directory = setup.folder.to_string_lossy();
    let completed = format!("Exported 2 files to {}", setup.folder.display());
    harness_support::queue_picker_path(setup.folder.clone());
    press_start(&ui);
    if !pictures_written(ctx, &ui, &setup.folder, "two pictures while Load is held", 2) {
        return;
    }
    let files = png_names(&setup.folder);
    if !ctx.expect(
        export.get_status_message() == completed.as_str()
            && export.get_directory().as_str() == &*directory
            && harness_support::pending_picker_answers() == 0
            && files.len() == 2,
        "two-pictures-while-load-is-held",
        format!(
            "status {:?}, directory {:?}, picker answers {}, files {files:?}",
            export.get_status_message(),
            export.get_directory(),
            harness_support::pending_picker_answers(),
        ),
    ) {
        return;
    }
    jobs.invoke_add_still_jobs(32, 32, 1, 0, 0, 4);
    if !jobs_added(ctx, &ui, "two jobs are added", rows + 2) {
        return;
    }
    ctx.expect(
        hold.waiting() == 1,
        "hdr-still-held-after-both-actions",
        "the Lighting tab's Load left the gate before both exports and queue additions finished",
    );
    hold.release();
    if !ctx.wait_for("the held Load lands", EXPORT_BOUND, || traces(&other)) {
        return;
    }
    expect_shown(ctx, &ui, Some(&other), "held-load-shown");
    harness_support::clear_picker_answers();
}

/// Cancel during a render leaves no export held. Fails when the wiring keeps the queue.
fn a_cancelled_export_is_forgotten(ctx: &mut Ctx<'_>) {
    let Some((ui, setup)) = prepared(ctx, "forgotten") else {
        return;
    };
    let compute = ui.global::<SettingsModel>().get_local_compute_target_index();
    if !ctx.expect(compute == 1, "hybrid-default", format!("Local Compute row {compute}, expected 1")) {
        return;
    }
    let export = ui.global::<ExportModel>();
    export.invoke_start_export(64, 64, 4096, 0, 0, 4);
    if !await_state(
        ctx, &ui, "the export runs", Completion::Render,
        || export.get_is_exporting(),
        || "waiting before issuing Cancel".to_owned(),
    ) {
        return;
    }
    export.invoke_cancel_export();
    if !await_state(
        ctx, &ui, "the export is cancelled", Completion::Render,
        || !export.get_is_exporting() && export.get_status_message() == "Export cancelled.",
        || "Cancel was issued while the export was running".to_owned(),
    ) {
        return;
    }
    export.invoke_cancel_export();
    ctx.expect(
        !harness_support::export_queue_held(),
        "queue-forgotten",
        "the window still holds the export",
    );
    ctx.expect(
        harness_support::live_view_holds() == Some(0),
        "nothing-held",
        "the live view is held after the cancel",
    );
    let status = export.get_status_message().to_string();
    ctx.expect(
        status == "Export cancelled.",
        "status-unchanged",
        format!("status {status:?}"),
    );
    harness_support::clear_picker_answers();

    let folder = ctx.scratch_file("hybrid-export-retry");
    if let Err(error) = fs::create_dir(&folder) {
        ctx.expect(false, "hybrid-output-folder", error.to_string());
        return;
    }
    export.invoke_toggle_preset_selected(setup.row);
    harness_support::queue_picker_path(folder.clone());
    export.invoke_change_directory();
    let chosen = folder.to_string_lossy();
    if !ctx.wait_for("the hybrid retry's folder is chosen", EXPORT_BOUND, || {
        export.get_directory().as_str() == chosen.as_ref()
    }) {
        return;
    }
    press_start(&ui);
    if pictures_written(ctx, &ui, &folder, "the default hybrid retry writes one picture", 1) {
        let run = ui.global::<ExportRunModel>();
        ctx.expect(
            !run.get_running() && !run.get_live_view_paused()
                && !harness_support::export_queue_held() && harness_support::live_view_holds() == Some(0),
            "hybrid-releases-live-view",
            "the successful hybrid retry left the live view paused or its export held",
        );
    }
    harness_support::clear_picker_answers();
}

fn four_bounces() -> SettingsSeed {
    SettingsSeed::Raw(
        "[settings]\n\n[settings.update_check]\nenabled = false\n\n\
         [settings.output.still]\nbounces = 4\n"
            .into(),
    )
}

fn twelve_bounces() -> SettingsSeed {
    SettingsSeed::Raw(
        "[settings]\n\n[settings.update_check]\nenabled = false\n\n\
         [settings.output.still]\nbounces = 12\n"
            .into(),
    )
}

/// A template design saved as `my-oval.psdd` beside a seeded library.
fn saved_oval(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    // The naming check needs another design to show before returning to the editor.
    // The library fixtures supply that row even without the published designs.
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    save_as(ctx, "my-oval.psdd")?;
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the design is solved", EXPORT_BOUND, || {
        !ui.global::<EditorModel>().get_solve_running()
    })
    .then_some(ui)
}

/// The preview line, the written file and the queued job of the open design.
fn oval_stills_are_named(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let export = ui.global::<ExportModel>();
    let template = "{design}_{ri}";
    export.set_filename_template(template.into());
    export.invoke_filename_template_changed(template.into());
    let preview =
        export.invoke_preview_filename_template(template.into(), 32, 32, 1, 4, 0, "".into());
    ctx.expect(
        preview.starts_with("my-oval_"),
        "preview-named",
        format!("the preview is {preview:?}"),
    );
    let folder = ctx.scratch_file("oval-export");
    let made = fs::create_dir_all(&folder).is_ok();
    if !ctx.expect(
        made,
        "export-folder",
        "the export folder could not be created",
    ) {
        return false;
    }
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(folder.clone());
    press_start(ui);
    if !pictures_written(ctx, ui, &folder, "the picture is written", 1) {
        return false;
    }
    let names = png_names(&folder);
    ctx.expect(
        names.iter().all(|name| name.starts_with("my-oval_")),
        "file-named",
        format!("the files are {names:?}"),
    );
    let jobs = ui.global::<RenderJobsModel>();
    let rows = jobs.get_rows().row_count();
    jobs.invoke_add_still_jobs(32, 32, 1, 0, 0, 4);
    if !jobs_added(ctx, ui, "a job is added", rows + 1) {
        return false;
    }
    let labels: Vec<String> = jobs
        .get_rows()
        .iter()
        .map(|row| row.label.to_string())
        .collect();
    ctx.expect(
        labels.iter().any(|label| label.starts_with("my-oval")),
        "job-named",
        format!("the jobs are {labels:?}"),
    );
    harness_support::clear_picker_answers();
    true
}

/// An invalid width is refused before the export opens a folder picker.
fn an_invalid_size_is_refused_before_the_folder(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let folder = ctx.scratch_file("invalid-size");
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(folder);
    let export = ui.global::<ExportModel>();
    let expected = "Width, height, sample count, and max bounces must all be positive.";
    let mark = harness_support::message_mark();
    export.invoke_start_export(0, 32, 1, 0, 0, 4);
    let status = export.get_status_message().to_string();
    let directory = export.get_directory().to_string();
    ctx.expect(
        status == expected
            && directory.is_empty()
            && export.get_preparing() == 0
            && harness_support::pending_picker_answers() == 1,
        "refused-before-the-folder",
        format!(
            "status {status:?}, folder {directory:?}, preparing {}, picker answers {}",
            export.get_preparing(),
            harness_support::pending_picker_answers()
        ),
    );
    let messages = harness_support::messages_since(mark);
    let problems: Vec<_> = messages
        .iter()
        .filter(|message| matches!(message.kind.as_str(), "warning" | "error"))
        .collect();
    if ctx.expect(
        matches!(problems.as_slice(), [message] if message.kind == "error" && message.text == expected),
        "invalid-size-says-why-once",
        format!("messages from the refused press: {messages:?}"),
    ) {
        ctx.expect_message(mark, "error", expected);
    }
    harness_support::clear_picker_answers();
}

fn an_export_of_the_open_design_carries_its_name(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_oval(ctx) else {
        return;
    };
    if !oval_stills_are_named(ctx, &ui) {
        return;
    }
    // A clean design gives way to a library row the selection rests on, one with unsaved
    // changes stays open behind it.
    if !edit_design(ctx) {
        return;
    }
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    let other = || {
        library
            .get_diagram_list()
            .iter()
            .find(|row| row.title != "my-oval")
    };
    if !ctx.wait_for(
        "a fixture other than my-oval is listed",
        EXPORT_BOUND,
        || other().is_some(),
    ) {
        return;
    }
    let Some(first) = other() else {
        ctx.expect(
            false,
            "other-design-listed",
            "the other design disappeared before selection",
        );
        return;
    };
    library.invoke_select_diagram(first.id);
    if !ctx.wait_for(
        "the library design is on the viewport",
        EXPORT_BOUND,
        || {
            library.get_selected_entry_id() == first.id
                && library.get_current_detail().id == first.id
                && library.get_current_detail().title == first.title
                && !viewport.get_shows_editor_design()
        },
    ) {
        return;
    }
    ui.invoke_edit_view_entered();
    if !ctx.wait_for("the open design is back", EXPORT_BOUND, || {
        viewport.get_shows_editor_design()
    }) {
        return;
    }
    let video = ui
        .global::<TiltVideoExportModel>()
        .invoke_preview_video_folder_name("{design}".into(), 0, ModelRc::default(), "".into());
    ctx.expect(
        video == "my-oval",
        "video-named",
        format!("the video folder is {video:?}"),
    );
}

/// The note is counted against what the window shows before the dialog opens, because other
/// panels carry the same sentence.
fn announced(ctx: &mut Ctx<'_>, added: usize) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<PreferencesModel>().set_simple_mode(true);
    pump(300);
    let before = ctx.app.main_view().by_label(NOTE).len();
    ui.global::<ExportModel>().set_is_open(true);
    pump(500);
    let shown = ctx.app.main_view().by_label(NOTE).len();
    ctx.expect(
        shown == before + added,
        "advanced-note",
        format!("{shown} notes, {before} before the dialog opened"),
    );
    ui.global::<ExportModel>().set_is_open(false);
}
