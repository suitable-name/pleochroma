//! A refused start of the worker that finds and opens a folder.

use super::{Row, run_row, toast_says};
use crate::{
    scenarios::{Scenario, existing_install},
    support::Ctx,
};
use pleochroma_cut::{ExportModel, harness_support};
use slint::ComponentHandle;

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_refused_folder_worker_is_told_and_the_next_press_opens",
        seed: existing_install,
        run: a_refused_folder_worker_is_told_and_the_next_press_opens,
    }]
}

/// "Open Exports Folder" whose thread is refused says so, opens nothing, and works next time.
fn a_refused_folder_worker_is_told_and_the_next_press_opens(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let export = ui.global::<ExportModel>();
    let folder = ctx.scratch_file("refused-folder");
    if let Err(error) = std::fs::create_dir_all(&folder) {
        ctx.expect(false, "fixtures", format!("cannot make the folder: {error}"));
        return;
    }
    let text = folder.to_string_lossy().into_owned();
    drop(harness_support::take_opened());
    run_row(ctx, &Row {
        thread: "open-folder",
        start: &|| export.invoke_open_exports_folder(text.as_str().into()),
        told: &|| toast_says(&ui, "The folder could not be opened"),
        free: &|| harness_support::take_opened().is_empty(),
        again: &|| !harness_support::take_opened().is_empty(),
    });
}
