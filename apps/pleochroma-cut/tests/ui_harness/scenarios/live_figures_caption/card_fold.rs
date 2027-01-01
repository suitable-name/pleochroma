//! Folding and opening the figures card by its own button.

use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    ViewportModel, harness_effects::judges::cards::fold_problem, harness_routes::control::Control,
};
use slint::ComponentHandle;

/// Folds or opens the figures card by its own button and returns whether it is so.
///
/// A card that is already so is not pressed.
pub(in super::super) fn set_card_folded(ctx: &mut Ctx<'_>, folded: bool) -> bool {
    if fold_problem(&ctx.app.main_view().labels(), folded).is_none() {
        return true;
    }
    let present = if folded {
        "Fold Figures"
    } else {
        "Show Figures"
    };
    let credit = ctx.press_or_drive(Control::named(present), |app| {
        app.ui()
            .global::<ViewportModel>()
            .set_figures_folded(folded);
    });
    pump(200);
    let problem = fold_problem(&ctx.app.main_view().labels(), folded);
    if let Some(credit) = credit {
        credit.judge(problem.is_none());
    }
    problem.is_none_or(|why| ctx.expect(false, "fold-button", why))
}

/// Opens a folded card.
pub(in super::super) fn unfold(ctx: &mut Ctx<'_>) {
    set_card_folded(ctx, false);
}
