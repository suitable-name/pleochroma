//! The compare surfaces' entry points and their Keep After, Discard and clear handlers:
//! opening the inline Optimize comparison and the embedded Retarget comparison, the
//! "Compare Against" change, and closing a comparison when its result goes away.
//!
//! "Keep After" never applies an edit itself: after [`guard_still_matches`](super::origins::guard_still_matches)
//! confirms the originating feature would still commit exactly what was compared, it hands
//! over to that feature's own Apply handler (`editor::optimize::apply` or
//! `editor::retarget::apply`).

use pleochroma_editor::compare_view::{origins::Reference, session::CompareOrigin};
use slint::ComponentHandle;

use super::{
    close, open_request,
    origins::{self, KeepGuard},
    with_session,
};
use crate::{
    CompareModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
};

/// "Keep After": re-checks that the originating feature would still commit what was
/// compared (`guard_still_matches`), closes the comparison, then runs that feature's own
/// Apply handler, so undo, dirty and generation bookkeeping are exactly the Apply button's.
/// A stale candidate is refused with the desktop sentence and the comparison stays open.
pub(super) fn keep(ctx: &Ctx) {
    let Some(guard) = with_session(|s| s.guard.clone()) else {
        return;
    };
    if !origins::guard_still_matches(ctx, &guard) {
        show_message(
            ctx,
            MessageKind::Warning,
            "The change you compared is no longer the pending one -- open Compare again to \
             see the current one.",
        );
        return;
    }
    close(ctx);
    match guard {
        KeepGuard::Optimize { .. } => crate::editor::optimize::apply(ctx),
        KeepGuard::Retarget(_) => crate::editor::retarget::apply(ctx),
        KeepGuard::ViewOnly => {}
    }
}

/// "Discard": closes the comparison and ends the originating feature's preview. An Optimize
/// Discard bumps `optimize-preview-reset-serial`, so a host that ticks a Preview box can
/// untick it. The pending Optimize result or Retarget proposal itself stays, so the cutter
/// can adjust it and compare again.
pub(super) fn discard(ctx: &Ctx) {
    let origin = with_session(|s| s.origin);
    close(ctx);
    if origin == Some(CompareOrigin::Optimize)
        && let Some(ui) = ctx.ui.upgrade()
    {
        let model = ui.global::<CompareModel>();
        model.set_optimize_preview_reset_serial(
            model.get_optimize_preview_reset_serial().wrapping_add(1),
        );
    }
}

/// Closes an open inline Optimize comparison (`optimizer-inline-open`) because its result
/// was replaced, applied or went stale, bumping `optimize-preview-reset-serial`. Does
/// nothing when no inline comparison is open.
pub fn invalidate_inline(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if !ui.global::<CompareModel>().get_optimizer_inline_open() {
        return;
    }
    close(ctx);
    let model = ui.global::<CompareModel>();
    model.set_optimize_preview_reset_serial(
        model.get_optimize_preview_reset_serial().wrapping_add(1),
    );
}

/// Drops a Retarget dialog's embedded comparison session when one is open: its proposal was
/// dropped, rebuilt or applied.
pub fn close_embedded(ctx: &Ctx) {
    if with_session(|s| s.origin) == Some(CompareOrigin::Retarget) {
        close(ctx);
    }
}

/// "Compare..." on the Optimize tab: opens the Optimize comparison inline in the main view
/// area on the held result. Reopening while already inline keeps the chosen "Compare
/// Against" reference; a fresh open starts at the current design.
pub fn open_optimize(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let wanted = {
        let model = ui.global::<CompareModel>();
        if model.get_optimizer_inline_open() {
            Reference::from_index(model.get_reference_index())
        } else {
            Reference::Current
        }
    };
    match origins::optimize_request(ctx, wanted) {
        Ok(request) => open_request(ctx, request),
        Err(reason) => show_message(ctx, MessageKind::Info, &reason),
    }
}

/// (Re)opens the Retarget dialog's embedded comparison on the held proposal: the live
/// design before, the candidate Apply would commit after. Called after the dialog holds a
/// checked proposal.
pub fn open_retarget_embedded(ctx: &Ctx) {
    match origins::retarget_request(ctx) {
        Ok(request) => open_request(ctx, request),
        Err(reason) => show_message(ctx, MessageKind::Info, &reason),
    }
}

/// "Compare Against" changed on the Optimize comparison: re-opens it on the picked
/// reference (the live design or the held "Original"), carrying the camera over. A refused
/// pick puts the picker back to what the frames on screen were built for.
fn change_reference(ctx: &Ctx, index: i32) {
    if with_session(|s| s.origin) != Some(CompareOrigin::Optimize) {
        return;
    }
    match origins::optimize_request(ctx, Reference::from_index(index)) {
        Ok(request) => open_request(ctx, request),
        Err(reason) => {
            show_message(ctx, MessageKind::Info, &reason);
            if let (Some(shown), Some(ui)) = (with_session(|s| s.reference_index), ctx.ui.upgrade())
            {
                ui.global::<CompareModel>().set_reference_index(shown);
            }
        }
    }
}

/// Wires the callback entry points this module owns.
pub(super) fn wire(ui: &crate::AppWindow, ctx: &Ctx) {
    let model = ui.global::<CompareModel>();
    let c = ctx.clone();
    model.on_open_optimize(move || {
        if crate::editor::settle_typed(&c) {
            open_optimize(&c);
        }
    });
    let c = ctx.clone();
    model.on_open_retarget_embedded(move || open_retarget_embedded(&c));
    let c = ctx.clone();
    model.on_close_embedded(move || close_embedded(&c));
    let c = ctx.clone();
    model.on_keep(move || {
        if crate::editor::settle_typed(&c) {
            keep(&c);
        }
    });
    let c = ctx.clone();
    model.on_discard(move || discard(&c));
    let c = ctx.clone();
    model.on_reference_changed(move |index| change_reference(&c, index));
}
