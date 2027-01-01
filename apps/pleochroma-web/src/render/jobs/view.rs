//! The queue's list in the Jobs window, the header's chip and the job view's banner.

use std::rc::Rc;

use pleochroma_render_jobs::{
    edit::EditRefusal,
    job_view::{EndReason, title_text},
    rows::{RowFlag, RowView},
    state::JobState,
};
use pleochroma_web_core::still_queue::record::StillMeta;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::Jobs;
use crate::{JobViewModel, StillJobRow, StillJobsModel, app::Ctx, render::job_view};

/// One row as the window draws it.
pub(super) fn row_of(row: &RowView) -> StillJobRow {
    StillJobRow {
        id: row.id,
        label: row.label.as_str().into(),
        kind: row.kind_text.as_str().into(),
        state: row.state_text.as_str().into(),
        summary: row.summary.as_str().into(),
        progress: row.progress,
        progress_text: row.progress_text.as_str().into(),
        error: row.error_text.as_str().into(),
        primary: row.primary_action,
        show_cancel: row.has(RowFlag::ShowCancel),
        can_run_next: row.has(RowFlag::CanRunNext),
        can_move_up: row.has(RowFlag::CanMoveUp),
        can_move_down: row.has(RowFlag::CanMoveDown),
        can_restart: row.has(RowFlag::CanRestart),
        can_cancel: row.has(RowFlag::CanCancel),
        can_delete: row.has(RowFlag::CanDelete),
        can_duplicate: row.has(RowFlag::CanDuplicate),
        can_copy: row.has(RowFlag::CanCopy),
        can_edit: row.has(RowFlag::CanEdit),
        can_load_view: row.has(RowFlag::CanLoadView),
    }
}

/// Shows whose view the picture shows, named by the job's number (its id), and ends the view
/// of a job that left the list.
fn banner(ctx: &Ctx, jobs: &Jobs, rows: &[RowView]) {
    let shown = ctx
        .state
        .borrow()
        .job_view
        .as_ref()
        .map(|view| (view.id, view.subtitle.clone(), view.notes.clone()));
    let Some((id, subtitle, notes)) = shown else {
        return;
    };
    let state = jobs.borrow().queue.row(id).map(StillMeta::job_state);
    let row = rows.iter().find(|row| i64::from(row.id) == id);
    let (Some(state), Some(row), Some(ui)) = (state, row, ctx.ui.upgrade()) else {
        if state.is_none() {
            job_view::end(ctx, EndReason::JobDeleted);
        }
        return;
    };
    let reason = if state == JobState::Running {
        EditRefusal::RUNNING_SENTENCE
    } else {
        ""
    };
    let model = ui.global::<JobViewModel>();
    let notes: Vec<SharedString> = notes.iter().map(Into::into).collect();
    model.set_title(title_text(row.id).into());
    model.set_subtitle(subtitle.into());
    model.set_notes(ModelRc::from(Rc::new(VecModel::from(notes))));
    model.set_can_update(reason.is_empty());
    model.set_update_reason(reason.into());
    model.set_job_id(row.id);
}

/// Shows the committed queue. Rows are changed in place while their number stays, so a
/// progress report does not rebuild the list under the pointer.
pub(super) fn publish(ctx: &Ctx, jobs: &Jobs) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<StillJobsModel>();
    let (view, can_clear, job_running, stop_after, notice) = {
        let state = jobs.borrow();
        let view = state
            .queue
            .view(state.live.as_ref(), state.other_tab.renders);
        let can_clear = state
            .queue
            .rows()
            .iter()
            .any(|row| row.job_state().is_terminal());
        let notice = state
            .load_error
            .clone()
            .or_else(|| view.notice.map(str::to_owned))
            .unwrap_or_default();
        (
            view,
            can_clear,
            state.active.is_some(),
            state.queue.stop_after_current(),
            notice,
        )
    };
    let list = view.list;
    banner(ctx, jobs, &list.rows);
    let rows: Vec<StillJobRow> = list.rows.iter().map(row_of).collect();
    let shown = model.get_rows();
    if shown.row_count() == rows.len() {
        for (index, row) in rows.into_iter().enumerate() {
            if shown.row_data(index).as_ref() != Some(&row) {
                shown.set_row_data(index, row);
            }
        }
    } else {
        model.set_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
    }
    model.set_queue_status(list.queue_status.as_str().into());
    model.set_queue_running(list.queue_running);
    model.set_can_start(list.can_start_queue);
    model.set_chip_visible(list.chip_visible);
    model.set_chip_text(list.chip_text.as_str().into());
    model.set_chip_progress(list.chip_progress);
    model.set_can_clear(can_clear);
    model.set_job_running(job_running);
    model.set_stop_after(stop_after);
    model.set_notice(notice.as_str().into());
}
