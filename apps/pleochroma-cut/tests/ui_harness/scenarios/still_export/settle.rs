//! Observe real still-export completion and report the last state when it cannot succeed.

use super::{EXPORT_BOUND, png_names};
use crate::support::{Ctx, reach};
use pleochroma_cut::{ExportModel, ExportRunModel, MainWindow, RenderJobsModel, SettingsModel, harness_support};
use slint::{ComponentHandle, Model};
use std::{fs::File, io::BufReader, path::Path};

/// A completed render cannot subsequently start or produce a different set of files. A queued
/// job's success notice may land before the job list refreshes.
#[derive(Clone, Copy)]
pub(super) enum Completion {
    Render,
    Queue,
}

fn observed_terminal(ui: &MainWindow, completion: Completion) -> bool {
    let model = ui.global::<ExportModel>();
    if model.get_preparing() != 0 || model.get_is_exporting() {
        return false;
    }
    let status = model.get_status_message();
    model.get_has_error()
        || matches!(status.as_str(), "Export cancelled." | "Nothing was added.")
        || (matches!(completion, Completion::Render) && status.starts_with("Exported "))
}

/// Waits the usual bound unless the real model says that the operation already ended.
pub(super) fn await_state(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    label: &str,
    completion: Completion,
    mut reached: impl FnMut() -> bool,
    detail: impl FnOnce() -> String,
) -> bool {
    let mut matched = false;
    let waited = reach(label, EXPORT_BOUND, || {
        matched = reached();
        matched || observed_terminal(ui, completion)
    });
    if matched {
        return true;
    }
    let observed = observation(ui);
    let additional = detail();
    match waited {
        Ok(()) => ctx.expect(
            false,
            "still-export-outcome",
            format!("{label}: the export ended; {observed}; {additional}"),
        ),
        Err(why) => ctx.expect(
            false,
            "timeout",
            format!("{why}; {observed}; {additional}"),
        ),
    }
}

pub(in super::super) fn observation(ui: &MainWindow) -> String {
    let model = ui.global::<ExportModel>();
    format!(
        "status {:?}; preparing {}; exporting {}; error {}; running {}; live view paused {}; \
         queue held {}; picker answers {}; local compute row {}; preset {:?} ({}/{}); \
         stage {:?}; progress {}; trace samples {}/{}; note {:?}",
        model.get_status_message(),
        model.get_preparing(),
        model.get_is_exporting(),
        model.get_has_error(),
        ui.global::<ExportRunModel>().get_running(),
        ui.global::<ExportRunModel>().get_live_view_paused(),
        harness_support::export_queue_held(),
        harness_support::pending_picker_answers(),
        ui.global::<SettingsModel>().get_local_compute_target_index(),
        model.get_current_preset_label(),
        model.get_preset_index(),
        model.get_preset_total(),
        model.get_stage_text(),
        model.get_progress(),
        model.get_preview_samples_done(),
        model.get_preview_samples_total(),
        model.get_progress_note(),
    )
}

pub(in super::super) fn pictures_written(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    folder: &Path,
    label: &str,
    count: usize,
) -> bool {
    let model = ui.global::<ExportModel>();
    let status_prefix = if count == 1 {
        "Exported to ".to_owned()
    } else {
        format!("Exported {count} files to ")
    };
    await_state(
        ctx,
        ui,
        label,
        Completion::Render,
        || {
            model.get_preparing() == 0
                && !model.get_is_exporting()
                && !model.get_has_error()
                && model.get_status_message().starts_with(status_prefix.as_str())
                && png_names(folder).len() == count
        },
        || {
            let mut names = png_names(folder);
            names.sort_unstable();
            let chosen = model.get_directory();
            let correct_folder = chosen.as_str() == folder.to_string_lossy().as_ref();
            format!("expected {count} PNGs, chosen folder matches {correct_folder}, PNGs {names:?}")
        },
    ) && expect_small_pngs(ctx, folder, count)
}

/// Decodes every completed output as a genuine 32 x 32 PNG.
pub(in super::super) fn expect_small_pngs(ctx: &mut Ctx<'_>, folder: &Path, count: usize) -> bool {
    let mut names = png_names(folder);
    names.sort_unstable();
    if !ctx.expect(
        names.len() == count,
        "still-export-count",
        format!("expected {count} PNGs, found {names:?}"),
    ) {
        return false;
    }
    let mut valid = true;
    for name in names {
        let dimensions = File::open(folder.join(&name))
            .map_err(|error| error.to_string())
            .and_then(|file| {
                image::ImageReader::with_format(BufReader::new(file), image::ImageFormat::Png)
                    .decode()
                    .map(|picture| (picture.width(), picture.height()))
                    .map_err(|error| error.to_string())
            });
        valid &= ctx.expect(
            dimensions == Ok((32, 32)),
            "still-export-png",
            format!("{name}: expected a decoded 32 x 32 PNG, found {dimensions:?}"),
        );
    }
    valid
}

pub(super) fn jobs_added(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    label: &str,
    count: usize,
) -> bool {
    let jobs = ui.global::<RenderJobsModel>();
    let model = ui.global::<ExportModel>();
    await_state(
        ctx,
        ui,
        label,
        Completion::Queue,
        || {
            model.get_preparing() == 0
                && !model.get_has_error()
                && jobs.get_rows().row_count() == count
        },
        || format!("expected {count} queue rows, got {}", jobs.get_rows().row_count()),
    )
}
