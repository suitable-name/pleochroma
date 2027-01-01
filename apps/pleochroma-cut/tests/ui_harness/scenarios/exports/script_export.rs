//! Scenarios of the Export Script section.
//!
//! - `the_script_choices_fit_and_name_the_coordinator`: at the smallest window no pill of
//!   "Render On" cuts its label, and the coordinator's address stands on a line of its own.
//! - `a_script_export_shows_that_it_runs_and_takes_no_second_press`: while the worker is held
//!   the section says so, the button is off and a second call asks for no folder.
//! - `a_job_deleted_while_the_script_waits_is_not_in_it`: the queue is read by the worker, so
//!   the script holds it as it is at the moment of writing.

use super::super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    remote_tick_settings::offline_coordinator,
};
use crate::support::{
    Ctx,
    app::{DEFAULT_SIZE, MINIMUM_SIZE, pump},
    driving,
};
use pleochroma_cut::{MainWindow, RenderJobsModel, ScriptExportPhase, harness_support};
use slint::{ComponentHandle, Model};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use uiprobe::AccessibleRole;

const EXPORT: &str = "Choose Folder and Export";
const WRITING: &str = "Writing the script folder...";
const SOON: Duration = Duration::from_secs(60);

slint::slint! {
    #[edition = "1.19"]
    // The width a pill's label wants, in the face and size a pill draws it.
    export component PillTextProbe inherits Window {
        in property <string> text;
        out property <length> wanted: label.preferred-width;
        default-font-family: "Segoe UI";
        label := Text { text: root.text; font-size: 11px; font-weight: 600; }
    }
}

const PILLS: [&str; 3] = [
    "This Computer",
    "This Computer + Coordinator",
    "Coordinator Only",
];

const COORDINATOR: &str = "127.0.0.1:1";
const LINE: &str = "Coordinator: 127.0.0.1:1";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_script_choices_fit_and_name_the_coordinator",
            seed: offline_coordinator,
            run: script_choices_fit_and_name_the_coordinator,
        },
        Scenario {
            name: "a_script_export_shows_that_it_runs_and_takes_no_second_press",
            seed: existing_install,
            run: a_script_export_shows_that_it_runs_and_takes_no_second_press,
        },
        Scenario {
            name: "a_job_deleted_while_the_script_waits_is_not_in_it",
            seed: existing_install,
            run: a_job_deleted_while_the_script_waits_is_not_in_it,
        },
    ]
}

/// Two queued stills with the Export Script section open, and an empty folder for the script.
fn two_queued_stills(ctx: &mut Ctx<'_>) -> Option<(MainWindow, PathBuf)> {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let output = ctx.scratch_file("script-stills");
    let base = ctx.scratch_file("script-export");
    let made = std::fs::create_dir_all(&output).and_then(|()| std::fs::create_dir_all(&base));
    if !ctx.expect(
        made.is_ok(),
        "script-fixture",
        "the folders could not be made",
    ) {
        return None;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    harness_support::queue_picker_path(output.clone());
    harness_support::queue_picker_path(output);
    let jobs = ui.global::<RenderJobsModel>();
    for wanted in 1..=2 {
        jobs.invoke_add_still_jobs(16, 16, 1, 0, 0, 4);
        if !ctx.wait_for("a still job is queued", SOON, || {
            jobs.get_rows().row_count() >= wanted
        }) {
            return None;
        }
    }
    harness_support::clear_picker_answers();
    jobs.set_panel_open(true);
    jobs.set_script_open(true);
    pump(300);
    Some((ui, base))
}

/// Whether the export button is on, after pressing it; `None` when it is not on screen.
fn press_export(ctx: &Ctx<'_>) -> Option<bool> {
    let button = ctx
        .app
        .main_view()
        .by_label(EXPORT)
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button))?;
    let enabled = button.accessible_enabled() != Some(false);
    button.invoke_accessible_default_action();
    Some(enabled)
}

/// The script folders written into `base`.
fn script_folders(base: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(base)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("render-jobs-"))
        })
        .collect()
}

fn a_script_export_shows_that_it_runs_and_takes_no_second_press(ctx: &mut Ctx<'_>) {
    let Some((ui, base)) = two_queued_stills(ctx) else {
        return;
    };
    let jobs = ui.global::<RenderJobsModel>();
    let hold = harness_support::SCRIPT_WRITES.block();
    harness_support::queue_picker_path(base.clone());
    let pressed = press_export(ctx);
    if !ctx.expect(pressed == Some(true), "script-press", "the export button cannot be pressed")
        || !ctx.wait_for("the script worker waits", SOON, || hold.waiting() == 1)
    {
        return;
    }
    pump(200);
    ctx.expect(
        !ctx.app.main_view().by_label(WRITING).is_empty(),
        "script-running-line",
        "nothing says that the export runs",
    );
    harness_support::queue_picker_path(base.clone());
    let second = press_export(ctx);
    ctx.expect(
        second == Some(false),
        "script-button-off",
        "the button stays on while the export runs",
    );
    jobs.invoke_export_script();
    pump(200);
    ctx.expect(
        harness_support::pending_picker_answers() == 1 && hold.waiting() == 1,
        "script-second-export",
        "a second export was started",
    );
    hold.release();
    if !ctx.wait_for("the export ends", SOON, || {
        jobs.get_script_phase() == ScriptExportPhase::Idle
    }) {
        return;
    }
    pump(200);
    ctx.expect(
        ctx.app.main_view().by_label(WRITING).is_empty(),
        "script-running-line-gone",
        "the line stays after the export",
    );
    let folders = script_folders(&base);
    ctx.expect(folders.len() == 1, "script-one-folder", format!("{folders:?}"));
    harness_support::clear_picker_answers();
}

fn a_job_deleted_while_the_script_waits_is_not_in_it(ctx: &mut Ctx<'_>) {
    let Some((ui, base)) = two_queued_stills(ctx) else {
        return;
    };
    let jobs = ui.global::<RenderJobsModel>();
    let Some(first) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        ctx.expect(false, "script-row", "no job is listed");
        return;
    };
    let hold = harness_support::SCRIPT_WRITES.block();
    harness_support::queue_picker_path(base.clone());
    let _ = harness_support::take_window_thread_work();
    let pressed = press_export(ctx);
    if !ctx.expect(pressed == Some(true), "script-press", "the export button cannot be pressed")
        || !ctx.wait_for("the script worker waits", SOON, || hold.waiting() == 1)
    {
        return;
    }
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        !work.contains(&"a library read"),
        "script-window-thread",
        format!("the export read the library on the window thread: {work:?}"),
    );
    jobs.invoke_delete_job(first);
    if !ctx.wait_for("the first job is deleted", SOON, || {
        jobs.get_rows().row_count() == 1
    }) {
        return;
    }
    hold.release();
    if !ctx.wait_for("the export ends", SOON, || {
        jobs.get_script_phase() == ScriptExportPhase::Idle
    }) {
        return;
    }
    let folders = script_folders(&base);
    let files = folders
        .first()
        .and_then(|folder| std::fs::read_dir(folder.join("jobs")).ok())
        .map(Iterator::count);
    ctx.expect(
        folders.len() == 1 && files == Some(1),
        "script-deleted-job",
        format!("{folders:?} holds {files:?} job files"),
    );
    harness_support::clear_picker_answers();
}

fn script_choices_fit_and_name_the_coordinator(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let (min_width, min_height) = MINIMUM_SIZE;
    ctx.app.set_size(min_width, min_height);
    let (width, height) = ctx.app.main_view().size;
    let minimum = slint::LogicalSize::new(min_width as f32, min_height as f32);
    ctx.expect(
        (width.to_bits(), height.to_bits()) == (minimum.width.to_bits(), minimum.height.to_bits()),
        "script-window-size",
        format!("expected a {min_width} × {min_height} window, found {width} × {height}"),
    );
    // Opening the window reads the queue and restores the coordinator from real settings.
    jobs.set_script_remote_label("not read yet".into());
    jobs.set_panel_open(true);
    jobs.set_script_open(true);
    if !ctx.wait_for("the queue names the configured coordinator", SOON, || {
        jobs.get_script_remote_label() == COORDINATOR
    }) {
        return;
    }
    jobs.set_script_target_index(1);
    pump(30);
    ctx.expect(
        jobs.get_script_target_index() == 1,
        "script-target-keeps-the-coordinator",
        format!("the script target is {}", jobs.get_script_target_index()),
    );

    let probe = match PillTextProbe::new() {
        Ok(probe) => probe,
        Err(error) => {
            ctx.expect(false, "text-probe", format!("no probe window: {error}"));
            return;
        }
    };
    for label in PILLS {
        probe.set_text(label.into());
        let wanted = probe.get_wanted();
        let pill = ctx
            .app
            .main_view()
            .by_label(label)
            .into_iter()
            .find(|element| element.accessible_role() == Some(AccessibleRole::RadioButton))
            .map(|element| element.size().width);
        ctx.expect(
            pill.is_some_and(|width| wanted <= width),
            "script-pill-fits",
            format!("{label:?} wants {wanted} px, its pill is {pill:?} px"),
        );
    }
    // At this height the section scrolls. A line outside its clip is not readable.
    let scroll = if coordinator_line_is_visible(ctx) {
        Ok(())
    } else {
        driving::wheel_in(ctx.app, "RenderJobsPanel", -48.0)
    };
    ctx.expect(
        scroll.is_ok() && coordinator_line_is_visible(ctx),
        "coordinator-line-shown",
        format!(
            "{LINE:?} is not fully on screen, scroll {scroll:?}, target {}, address {:?}",
            jobs.get_script_target_index(),
            jobs.get_script_remote_label(),
        ),
    );
    jobs.set_script_target_index(0);
    pump(30);
    ctx.expect(
        ctx.app.main_view().by_label(LINE).is_empty(),
        "coordinator-line-gone",
        "the address line stays for This Computer",
    );

    jobs.set_script_open(false);
    jobs.set_panel_open(false);
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    pump(200);
}

/// The exact address must fit wholly inside the script section's visible area.
fn coordinator_line_is_visible(ctx: &Ctx<'_>) -> bool {
    let view = ctx.app.main_view();
    let Some(scroll) = view
        .root
        .query_descendants()
        .match_id("RenderJobsPanel::script-scroll")
        .find_first()
    else {
        return false;
    };
    let clip = scroll.absolute_position();
    let bounds = scroll.size();
    view.by_label(LINE).iter().any(|line| {
        let at = line.absolute_position();
        let size = line.size();
        line.accessible_role() == Some(AccessibleRole::Text)
            && size.width > 0.0
            && size.height > 0.0
            && at.x >= clip.x
            && at.x + size.width <= clip.x + bounds.width
            && at.y >= clip.y
            && at.y + size.height <= clip.y + bounds.height
    })
}
