//! Loads the exact queued job, checks its update, and exercises load races.

use super::{HOLD_LIMIT, SOON, back_to_my_view, open_design};
use crate::{
    scenarios::coverage::overlay_states::jobs_with_row_ids,
    support::{self, Ctx, app::pump},
};
use pleochroma_cut::{
    EditorModel, MainWindow, RenderJobsModel, TemplateGalleryModel, harness_support,
};
use slint::{ComponentHandle as _, Model as _};
use std::time::Duration;

/// Opens the first of exactly the two jobs added for this scenario.
pub(super) fn load_first_job(ctx: &mut Ctx<'_>) -> bool {
    open_first_job_and_its_pair(ctx).is_some()
}

fn open_first_job_and_its_pair(ctx: &mut Ctx<'_>) -> Option<[i32; 2]> {
    if !open_design(ctx) {
        return None;
    }
    let ids = queue_job_views(ctx)?;
    let ui = ctx.app.ui().clone_strong();
    load_job(ctx, &ui.global::<RenderJobsModel>(), ids[0]).then_some(ids)
}

/// Captures the IDs returned by the real Add to Queue flow.
pub(super) fn queue_job_views(ctx: &mut Ctx<'_>) -> Option<[i32; 2]> {
    match jobs_with_row_ids(ctx.app) {
        Ok(ids) => Some(ids),
        Err(why) => {
            ctx.expect(false, "jobs-queued", why);
            None
        }
    }
}

/// Loads the specified fresh job and proves that the same queued job owns the view.
pub(super) fn load_job(ctx: &mut Ctx<'_>, jobs: &RenderJobsModel<'_>, id: i32) -> bool {
    jobs.invoke_load_job_view(id);
    let shown = support::reach("the exact new job's view shows", SOON, || {
        jobs.get_job_view_id() == id
    });
    let row = jobs.get_rows().iter().find(|row| row.id == id);
    let state = row.as_ref().map(|row| row.state_word.as_str());
    ctx.expect(
        shown.is_ok() && !jobs.get_queue_running() && state == Some("queued"),
        "job-view-loaded",
        format!(
            "job {id}: {shown:?}, shown {}, state {state:?}, queue running {}, reason {:?}",
            jobs.get_job_view_id(), jobs.get_queue_running(), jobs.get_job_view_update_reason(),
        ),
    )
}

/// The same queued job still owns the view when Update is offered.
pub(super) fn wait_for_queued_update(ctx: &mut Ctx<'_>, jobs: &RenderJobsModel<'_>, id: i32) -> bool {
    let offered = support::reach("the exact queued job offers Update", SOON, || {
        jobs.get_job_view_id() == id && !jobs.get_queue_running() && jobs.get_job_view_can_update()
            && jobs.get_rows().iter().any(|row| row.id == id && row.state_word == "queued")
    });
    ctx.expect(
        offered.is_ok(),
        "job-update-offered",
        format!(
            "job {id}: {offered:?}, shown {}, queue running {}, reason {:?}",
            jobs.get_job_view_id(), jobs.get_queue_running(), jobs.get_job_view_update_reason(),
        ),
    )
}

/// Requires a real saved update of the requested job and reports a refusal with its queue state.
pub(super) fn expect_saved_update(ctx: &mut Ctx<'_>, jobs: &RenderJobsModel<'_>, id: i32, mark: usize) -> bool {
    let saved = format!("Job {id} now shows this view.");
    let finished = support::reach("the queued job's update ends", SOON, || {
        harness_support::messages_since(mark).iter().any(|message| {
            (message.kind == "info" && message.text == saved)
                || matches!(message.kind.as_str(), "warning" | "error")
        })
    });
    let messages = harness_support::messages_since(mark);
    let wrote = messages.iter().any(|message| message.kind == "info" && message.text == saved);
    let row = jobs.get_rows().iter().find(|row| row.id == id);
    let state = row.as_ref().map(|row| row.state_word.as_str());
    ctx.expect(
        finished.is_ok() && wrote && jobs.get_job_view_id() == id
            && !jobs.get_queue_running() && state == Some("queued"),
        "job-saved",
        format!(
            "job {id}: {finished:?}, shown {}, state {state:?}, queue running {}, reason {:?}, messages {messages:?}",
            jobs.get_job_view_id(), jobs.get_queue_running(), jobs.get_job_view_update_reason(),
        ),
    )
}


/// The view appears while the library is held, and the window thread does no library work.
pub(super) fn a_job_view_loads_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    let Some([id, _]) = open_first_job_and_its_pair(ctx) else {
        return;
    };
    if !back_to_my_view(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let _ = harness_support::take_window_thread_work();
    let library = harness_support::hold_design_library(HOLD_LIMIT);
    jobs.invoke_load_job_view(id);
    let shown = ctx.wait_for("the job's view shows while the library is held", SOON, || {
        jobs.get_job_view_id() == id
    });
    let held = library
        .as_ref()
        .is_some_and(harness_support::DesignLibraryHold::still_held);
    let work = harness_support::take_window_thread_work();
    drop(library);
    ctx.expect(shown && held, "job-view-while-held", "the load waited for the library");
    ctx.expect(
        work.is_empty(),
        "job-view-no-window-thread-work",
        format!("the window thread did blocking work: {work:?}"),
    );
}

/// A second Load wins over the first, and a design opened after a Load gives the Load up.
pub(super) fn the_last_of_two_loads_shows(ctx: &mut Ctx<'_>) {
    let Some([first, second]) = open_first_job_and_its_pair(ctx) else {
        return;
    };
    if !back_to_my_view(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    jobs.invoke_load_job_view(first);
    jobs.invoke_load_job_view(second);
    if !ctx.wait_for("the second job's view shows", SOON, || {
        jobs.get_job_view_id() == second
    }) {
        return;
    }
    let kept = support::stays("the second job's view", Duration::from_millis(300), || {
        jobs.get_job_view_id() == second
    });
    ctx.expect(kept.is_ok(), "job-view-last-load", format!("{kept:?}"));

    if !back_to_my_view(ctx) {
        return;
    }
    // The New Design dialog is filled first: the Load and the Create happen in one turn, so
    // Create is the button's callback and not a press, which would run the event loop between.
    let editor = ui.global::<EditorModel>();
    editor.set_new_template_index(1);
    editor.set_new_dialog_open(true);
    pump(200);
    let gallery = ui.global::<TemplateGalleryModel>();
    gallery.invoke_template_chosen(1);
    pump(100);
    jobs.invoke_load_job_view(first);
    gallery.invoke_create(
        editor.get_new_template_index(),
        gallery.get_gear_index(),
        gallery.get_material_index(),
        gallery.get_width_text(),
    );
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    let none = support::stays("no job view appears", Duration::from_secs(1), || {
        jobs.get_job_view_id() == -1
    });
    ctx.expect(none.is_ok(), "job-view-given-up", format!("{none:?}"));
}
