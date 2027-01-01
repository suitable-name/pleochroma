//! A refused start of the Copy to Materials run.

use super::{CAUSE, Row, run_row};
use crate::{
    scenarios::{
        Scenario,
        coverage::overlay_states::jobs_with_rows,
        editor::{Card, template_design},
        existing_install,
    },
    support::{Ctx, app::pump},
};
use pleochroma_cut::{JobCopyModel, MainWindow, RenderJobsModel};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_refused_copy_run_leaves_the_dialog_usable",
        seed: existing_install,
        run: a_refused_copy_run_leaves_the_dialog_usable,
    }]
}

fn a_refused_copy_run_leaves_the_dialog_usable(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    if let Err(why) = jobs_with_rows(ctx.app) {
        ctx.expect(false, "jobs-queued", why);
        return;
    }
    let jobs = ui.global::<RenderJobsModel>();
    let copy = ui.global::<JobCopyModel>();
    let Some(id) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        ctx.expect(false, "copies-job-queued", "no still job could be queued");
        return;
    };
    jobs.invoke_open_copy_dialog(id);
    if !ctx.wait_for("the copy dialog opens", super::STEP_BOUND, || copy.get_open()) {
        return;
    }
    pump(300);
    let source = copy.get_source_material();
    let Some(target) = copy
        .get_choices()
        .iter()
        .map(|row| row.name)
        .find(|name| *name != source)
    else {
        ctx.expect(false, "copies-target", "the dialog offers no other material");
        return;
    };
    let one = || ModelRc::new(VecModel::from(vec![SharedString::from(target.as_str())]));
    let rows = jobs.get_rows().row_count();
    run_row(ctx, &Row {
        thread: "job-copies",
        start: &|| copy.invoke_copy(one()),
        told: &|| {
            let message = copy.get_message();
            message.starts_with("The copies could not start: ") && message.contains(CAUSE)
        },
        free: &|| copy.get_open() && !copy.get_busy() && jobs.get_rows().row_count() == rows,
        again: &|| !copy.get_open() && jobs.get_rows().row_count() == rows + 1,
    });
    jobs.set_panel_open(false);
    pump(200);
}
