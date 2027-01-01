//! Keeping the provisional slice: the one `Edit::AddTier` that turns the session into a
//! committed tier, and the cleanup after it.

use crate::gui::messages::MessageKind;
use super::{
    Shared, expire_if_stale, handles, resting_hint, set_hint, tear_down, with_provisional_ref,
};
use crate::{
    EditorModel, MainWindow, ManipulateModel,
    gui::{
        editor::view::{refresh_editor_panel_stale, submit_preview_replan},
        show_toast,
    },
};
use pleochroma_cut_core::{ConstraintTier, Edit};
use pleochroma_editor::manipulate::{gesture::tier_label, text};
use slint::ComponentHandle as _;
use std::collections::BTreeSet;

/// `ManipulateModel.slice_keep`: commits the provisional tier as ONE `Edit::AddTier`.
pub(in super::super) fn keep(ui: &MainWindow, ctx: &Shared) {
    if ui.global::<ManipulateModel>().get_dragging() {
        return;
    }
    // Before the staleness check, which then ends a slice of the design before the typed change.
    if !crate::gui::editor::drain_pending_edits(ui) || expire_if_stale(ui, ctx) {
        return;
    }
    let Some((tier, facet_count, refusal)) = with_provisional_ref(|p| {
        p.tier()
            .map(|tier| (tier.clone(), p.facet_count(), p.keep_refusal()))
    })
    .flatten() else {
        return;
    };
    // A tier sliced at the tangency mast has a facet with no area and would cut
    // nothing, and a picture that is still awaited (or older than the last edit) proves
    // nothing. Enter and the button both reach this check.
    if let Some(hint) = refusal {
        set_hint(ui, hint);
        show_toast(ui, hint, MessageKind::Info);
        return;
    }
    let Ok(mut st) = ctx.state.try_borrow_mut() else {
        return;
    };
    let index = st.design.tiers.len();
    st.end_coalesce_run();
    match st.apply(Edit::AddTier {
        index,
        tier: tier.clone(),
    }) {
        Ok(()) => {
            let dirty = BTreeSet::from([index]);
            refresh_editor_panel_stale(ui, &ctx.render_ctx, &st, &dirty);
            drop(tear_down(ui, ctx));
            submit_preview_replan(
                ui,
                &ctx.render_ctx,
                &ctx.preview_state,
                &ctx.solid_last_solved,
                &st,
                dirty,
                false,
            );
            drop(st);
            finish_keep(ui, ctx, index, &tier, facet_count);
        }
        Err(error) => {
            drop(st);
            show_toast(ui, &error.to_string(), MessageKind::Error);
        }
    }
}

/// After the slice session ends, selects the kept row, leaves Slice mode and confirms the edit.
fn finish_keep(ui: &MainWindow, ctx: &Shared, index: usize, tier: &ConstraintTier, count: usize) {
    let model = ui.global::<ManipulateModel>();
    model.set_slice_mode(false);
    ui.global::<EditorModel>()
        .set_selected_tier_index(i32::try_from(index).unwrap_or(-1));
    handles::refresh_handles(ui, ctx);
    resting_hint(ui);
    let toast = text::slice_kept_toast(&tier_label(tier, index), count, tier.angle_deg);
    show_toast(ui, &toast, MessageKind::Info);
}
