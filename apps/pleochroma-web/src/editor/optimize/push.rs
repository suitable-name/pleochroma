//! Pushes the Optimize tab's availability: whether the search may turn a tier (with Vary
//! Anchored Tiers as ticked), the hint that says why not, and whether a held result has gone
//! stale.

use super::{RUNTIME, VaryTick, configured_budget};
use crate::{AppWindow, OptimizeModel, editor::inspector::PushCtx};
use pleochroma_cut_core::{Design, OptimizeOptions};
use pleochroma_editor::optimize_view::{
    default_vary_anchored, optimize_availability, prepare_anchor_hinges, selected_scope,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::collections::BTreeSet;

/// What the availability answer reads besides the design: the tiers "Only Selected Tiers"
/// limits a run to and the budget the hint quotes. The panels push again when it changes.
pub fn availability_inputs(
    ui: &AppWindow,
    selected: Option<&BTreeSet<usize>>,
) -> (Option<BTreeSet<usize>>, usize) {
    let model = ui.global::<OptimizeModel>();
    let none = BTreeSet::new();
    (
        selected_scope(model.get_only_selected(), selected.unwrap_or(&none)),
        configured_budget(&model),
    )
}

/// The Optimize button's availability and hint for `design` with the tab's fields as they
/// are and `selected` as the tier selection.
pub(super) fn show_availability(
    model: &OptimizeModel<'_>,
    design: &Design,
    selected: &BTreeSet<usize>,
) {
    let mut options = OptimizeOptions {
        only_tiers: selected_scope(model.get_only_selected(), selected),
        vary_anchored: model.get_vary_anchored(),
        ..OptimizeOptions::default()
    };
    // A pinned tier turns about its measured hinge, and the availability answer reads the
    // hinges from the options, so prepare them as the run does before asking.
    if let Err(message) = prepare_anchor_hinges(design, &mut options, None) {
        model.set_available(false);
        model.set_hint(message.into());
        return;
    }
    let (available, hint) = optimize_availability(design, configured_budget(model), &options);
    model.set_available(available);
    model.set_hint(hint.into());
}

/// One refresh: availability and hint, and the staleness of a held result.
pub fn push(pcx: &PushCtx<'_>) {
    let model = pcx.ui.global::<OptimizeModel>();
    // A new, opened or template design starts the tick from its default again; until the
    // cutter touches it, it follows the design. `design_epoch` counts every wholesale
    // replacement, unlike `PushCtx::replaced`, which a new unsaved design is not.
    let new_design = RUNTIME.with(|rt| rt.borrow_mut().vary.enter(pcx.app.design_epoch));
    if new_design {
        model.set_vary_touched(false);
    }
    if !model.get_vary_touched() {
        model.set_vary_anchored(default_vary_anchored(pcx.design));
    }
    model.set_vary_default(default_vary_anchored(pcx.design));
    show_availability(&model, pcx.design, &pcx.design_state.session.multi_selected);

    // A held result goes stale the moment the design moves on: Apply is withdrawn and the
    // status line says why (once).
    let generation = pcx.design_state.session.current_generation();
    let (stale_note, result_stale) = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        let stale = rt
            .pending
            .as_ref()
            .is_some_and(|pending| pending.generation != generation);
        let note = if stale {
            rt.pending.take().map(|p| p.status)
        } else {
            None
        };
        // The badge covers any result on screen, appliable or not.
        (note, rt.shown.is_some_and(|shown| shown != generation))
    });
    model.set_result_stale(result_stale && !model.get_running());
    if result_stale {
        // The design moved past the result on screen: an inline comparison of it closes.
        crate::editor::compare::invalidate_inline(pcx.ctx);
    }
    if let Some(status) = stale_note {
        model.set_can_apply(false);
        model.set_status(
            format!("{status} -- the design changed since; re-run Optimize to apply.").into(),
        );
    }
}

/// Blank: no design is loaded.
pub fn clear(ui: &AppWindow) {
    let model = ui.global::<OptimizeModel>();
    model.set_vary_touched(false);
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.pending = None;
        rt.shown = None;
        rt.vary = VaryTick::default();
    });
    model.set_result_stale(false);
    model.set_available(false);
    model.set_hint(SharedString::new());
    model.set_can_apply(false);
    if !model.get_running() {
        model.set_status(SharedString::new());
        model.set_look_note(SharedString::new());
        model.set_result_rows(ModelRc::new(VecModel::default()));
        model.set_change_rows(ModelRc::new(VecModel::default()));
        model.set_change_note(SharedString::new());
    }
}
