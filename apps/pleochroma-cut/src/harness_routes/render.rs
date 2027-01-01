//! The render export and the render jobs: the picture's export dialog, Add to Queue, the Render
//! Jobs window, its queue buttons and the script export.

use super::{
    control::Control,
    operator::{Operator, Pause},
    scroll::{self, Area},
    table::{Route, Step, event},
};
use crate::{ExportModel, RenderJobsModel, harness_support};
use pleochroma_editor::guide::viewing_events::{
    RENDER_EXPORT_OPENED, RENDER_JOB_ADDED, RENDER_JOB_RESUMED, RENDER_JOBS_OPENED,
    RENDER_QUEUE_PAUSED, RENDER_QUEUE_STARTED, RENDER_SCRIPT_EXPORTED,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The lesson whose Queue a Picture step also closes the export dialog.
const QUEUE_LESSON: &str = "output-render-jobs-queue";

/// The component of the Render Jobs window.
const JOBS_PANEL: &str = "RenderJobsPanel";

/// How long a stopped job may take to reach Paused: the render stops at its next sample batch.
const PAUSE_SETTLE: Duration = Duration::from_secs(90);

/// The routes of this group.
pub const ROUTES: &[Route] = &[
    event(RENDER_EXPORT_OPENED, open_export),
    event(RENDER_JOB_ADDED, add_job),
    event(RENDER_JOBS_OPENED, open_jobs),
    event(RENDER_QUEUE_STARTED, start_queue),
    event(RENDER_QUEUE_PAUSED, pause_queue),
    event(RENDER_JOB_RESUMED, resume_job),
    event(RENDER_SCRIPT_EXPORTED, export_script),
];

/// A button of the component `component`.
const fn button<'a>(label: &'a str, component: &'a str) -> Control<'a> {
    Control::named(label)
        .role(AccessibleRole::Button)
        .inside_component(component)
}

/// The Export button of the picture's toolbar, then Picture in its menu.
fn open_dialog(op: &mut dyn Operator) -> Result<(), String> {
    op.design_place()?;
    op.press(button("Export", "GemViewportToolbarActions"))?;
    op.pause(Pause::Menu)?;
    op.press(
        Control::named("Picture...")
            .role(AccessibleRole::Button)
            .inside_labelled("Export Menu"),
    )?;
    let ui = op.ui();
    let export = ui.global::<ExportModel>();
    let limit = op.timeout();
    if op.wait(limit, &mut || export.get_is_open()) {
        Ok(())
    } else {
        Err("Export, Picture did not open the export dialog".into())
    }
}

fn open_export(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    if op.ui().global::<ExportModel>().get_is_open() {
        return Err("the export dialog is open before the lesson opens it".into());
    }
    open_dialog(op)
}

/// Presses the export dialog's Close button, when the dialog is open.
fn close_dialog(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let export = ui.global::<ExportModel>();
    if !export.get_is_open() {
        return Ok(());
    }
    op.press(button("Close", "ExportDialog"))?;
    let limit = op.timeout();
    if op.wait(limit, &mut || !export.get_is_open()) {
        Ok(())
    } else {
        Err("Close did not close the export dialog".into())
    }
}

/// Add to Queue in the export dialog, which is opened first where the step finds it closed. A
/// folder of this run answers the folder picker, in case no export folder is set yet.
fn add_job(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    if !op.ui().global::<ExportModel>().get_is_open() {
        open_dialog(op)?;
    }
    let folder = op.output_file("renders")?;
    std::fs::create_dir_all(&folder)
        .map_err(|error| format!("cannot create the renders folder: {error}"))?;
    let ui = op.ui();
    let jobs = ui.global::<RenderJobsModel>();
    let before = jobs.get_rows().row_count();
    op.answer_picker(&folder);
    let pressed = op.press(button("Add to Queue", "ExportDialog"));
    let limit = op.timeout();
    let added = pressed.is_ok() && op.wait(limit, &mut || jobs.get_rows().row_count() > before);
    // An answer the app did not need must not wait for some later picker.
    harness_support::clear_picker_answers();
    pressed?;
    if !added {
        let status = ui.global::<ExportModel>().get_status_message();
        return Err(format!(
            "Add to Queue stored no job: {}",
            op.redact(&status, "the export status")
        ));
    }
    op.credit("RenderJobsModel.add_still_jobs");
    if step.lesson == QUEUE_LESSON {
        close_dialog(op)?;
    }
    Ok(())
}

/// The header's Jobs button, with the export dialog closed first.
fn open_jobs(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    close_dialog(op)?;
    let ui = op.ui();
    let jobs = ui.global::<RenderJobsModel>();
    if jobs.get_panel_open() {
        return Err("the Render Jobs window is open before the lesson opens it".into());
    }
    // The chip is named by its own text, which changes with the queue.
    op.press(
        Control::starting("")
            .role(AccessibleRole::Button)
            .inside_component("JobsChip"),
    )?;
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        jobs.get_panel_open() && jobs.get_rows().row_count() > 0
    }) {
        op.credit("RenderJobsModel.refresh");
        Ok(())
    } else {
        Err("the Jobs button did not open a window with a job".into())
    }
}

/// The state word of the first row of the Render Jobs window.
fn first_state(jobs: &RenderJobsModel<'_>) -> Option<String> {
    jobs.get_rows()
        .row_data(0)
        .map(|row| row.state_word.to_string())
}

/// Start Queue. The job then waits after its first progress (`hold_render_jobs`), so that a
/// fast computer cannot finish it before the next step presses Pause Queue: it is still Running
/// until Pause Queue or the end of the scenario.
fn start_queue(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    harness_support::hold_render_jobs().for_scenario();
    let started = press_start(op);
    if started.is_err() {
        harness_support::let_render_jobs_go();
    }
    started
}

fn press_start(op: &mut dyn Operator) -> Result<(), String> {
    op.press(button("Start Queue", JOBS_PANEL))?;
    let ui = op.ui();
    let jobs = ui.global::<RenderJobsModel>();
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        jobs.get_queue_running() && first_state(&jobs).as_deref() == Some("running")
    }) {
        op.credit("RenderJobsModel.start_queue");
        Ok(())
    } else {
        Err(format!(
            "Start Queue did not start the job (queue running={}, first job {:?})",
            jobs.get_queue_running(),
            first_state(&jobs)
        ))
    }
}

/// Pause Queue, and a wait until the job reads Paused. The hold on the job ends here.
fn pause_queue(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let pressed = op.press(button("Pause Queue", JOBS_PANEL));
    harness_support::let_render_jobs_go();
    pressed?;
    let ui = op.ui();
    let jobs = ui.global::<RenderJobsModel>();
    let limit = op.timeout().max(PAUSE_SETTLE);
    if op.wait(limit, &mut || {
        !jobs.get_queue_running() && first_state(&jobs).as_deref() == Some("paused")
    }) {
        op.credit("RenderJobsModel.pause_queue");
        Ok(())
    } else {
        Err(format!(
            "Pause Queue did not leave the job Paused (first job {:?})",
            first_state(&jobs)
        ))
    }
}

/// The Resume button of the paused row.
fn resume_job(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    op.press(button("Resume", JOBS_PANEL))?;
    let ui = op.ui();
    let jobs = ui.global::<RenderJobsModel>();
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        first_state(&jobs).as_deref() == Some("queued")
    }) {
        op.credit("RenderJobsModel.resume_job");
        Ok(())
    } else {
        Err(format!(
            "Resume did not put the job back in line (first job {:?})",
            first_state(&jobs)
        ))
    }
}

/// Export Script, then Choose Folder and Export with a folder of this run; the new
/// `render-jobs-` folder has to be there afterwards.
fn export_script(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    let jobs = ui.global::<RenderJobsModel>();
    op.press(button("Export Script...", JOBS_PANEL))?;
    let limit = op.timeout();
    if !op.wait(limit, &mut || jobs.get_script_open()) {
        return Err("Export Script... did not open its section".into());
    }
    op.pause(Pause::Result)?;
    let folder = op.output_file("scripts")?;
    std::fs::create_dir_all(&folder)
        .map_err(|error| format!("cannot create the scripts folder: {error}"))?;
    let export = button("Choose Folder and Export", JOBS_PANEL);
    // The section scrolls on its own, under the list of jobs.
    scroll::reveal(op, export, Area::LastIn(JOBS_PANEL))?;
    op.answer_picker(&folder);
    let pressed = op.press(export);
    let written = pressed.is_ok() && op.wait(limit, &mut || !jobs.get_script_open());
    harness_support::clear_picker_answers();
    pressed?;
    if !written {
        return Err("Choose Folder and Export did not finish".into());
    }
    let made = std::fs::read_dir(&folder)
        .map_err(|error| format!("cannot read the scripts folder: {error}"))?
        .flatten()
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("render-jobs-")
        });
    if made {
        op.credit("RenderJobsModel.export_script");
        Ok(())
    } else {
        Err("no render-jobs- folder was written".into())
    }
}
