//! Compare to Baseline: the tier-by-tier comparison of the held Baseline with the design now.
//!
//! [`open_compare`] diffs the Baseline against the design now with
//! `pleochroma_editor::snapshot`'s `compare_rows`, `compare_label` and `compare_summary`, fills
//! `BaselineCompareModel` and opens the Compare to Baseline panel. It reports the open
//! comparison to a running lesson (`COMPARE_OPENED`). With no Baseline it shows the menu's
//! own sentence ("Press Set as Baseline first.") and opens nothing.

use crate::{
    BaselineCompareModel, BaselineDiffStatus, DiffRow,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        solve::with_solved,
    },
    editor::baseline::{current, marker},
};
use pleochroma_editor::{
    guide::solving_events::COMPARE_OPENED,
    snapshot::{DiffStatus, NO_BASELINE, compare_label, compare_rows, compare_summary},
    view_model::yield_report::design_label_text,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// The panel's state for a comparison status.
const fn status_item(status: DiffStatus) -> BaselineDiffStatus {
    match status {
        DiffStatus::Same => BaselineDiffStatus::Same,
        DiffStatus::Changed => BaselineDiffStatus::Changed,
        DiffStatus::Moved => BaselineDiffStatus::Moved,
        DiffStatus::Added => BaselineDiffStatus::Added,
        DiffStatus::Removed => BaselineDiffStatus::Removed,
    }
}

/// The current design's label, as the compare header names it.
fn current_label(ctx: &Ctx) -> String {
    design_label_text(
        ctx.state
            .borrow()
            .design
            .as_ref()
            .and_then(|design| design.asc_filename.as_deref()),
    )
}

/// Compare to Baseline: diffs the Baseline against the design now and shows the rows. A text
/// typed and not entered is applied first. With no Baseline it shows "Press Set as Baseline
/// first." and opens nothing.
pub fn open_compare(ctx: &Ctx) {
    if !crate::editor::settle_typed(ctx) {
        return;
    }
    if !marker().1 {
        show_message(ctx, MessageKind::Info, NO_BASELINE);
        return;
    }
    with_solved(ctx, |ctx, solved| {
        let Some((_, snapshot)) = current() else {
            return;
        };
        let rows = {
            let app = ctx.state.borrow();
            let Some(design_state) = app.design.as_ref() else {
                return;
            };
            compare_rows(
                &snapshot,
                &design_state.session.design,
                solved.ok().as_deref(),
            )
        };
        let Some(ui) = ctx.ui.upgrade() else {
            return;
        };
        let model = ui.global::<BaselineCompareModel>();
        model.set_compare_label(compare_label(&snapshot.label, &current_label(ctx)).into());
        model.set_summary(compare_summary(&rows).into());
        model.set_rows(ModelRc::new(VecModel::from(
            rows.iter()
                .map(|row| DiffRow {
                    place: row.place_text().as_str().into(),
                    name: row.name.as_str().into(),
                    old_angle: row.old_angle.as_str().into(),
                    new_angle: row.new_angle.as_str().into(),
                    mast_delta: row.mast_delta.as_str().into(),
                    status_label: row.status.label().into(),
                    status: status_item(row.status),
                })
                .collect::<Vec<_>>(),
        )));
        model.set_compare_open(true);
        // Reports the open comparison to a running lesson; the panel is on screen now.
        crate::editor::guide::raise(ctx, COMPARE_OPENED);
    });
}
