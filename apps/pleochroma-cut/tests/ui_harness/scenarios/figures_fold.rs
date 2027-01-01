//! Scenario: the fold button of the face-up figures card writes the preference, and the card
//! follows it.

use super::{
    Scenario,
    aset_figures::{feed_open, open_live_card},
    existing_install,
    live_figures_caption::set_card_folded,
};
use crate::support::{
    Ctx,
    app::{pump, settle},
};
use pleochroma_cut::ViewportModel;
use slint::ComponentHandle;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "figures_fold_follows_the_preference",
        seed: existing_install,
        run: figures_fold_follows_the_preference,
    }]
}

/// The face-up card's fold button writes the preference through `figures_folded_set`, and the
/// card follows the preference afterwards: a later change of the preference (a reset, another
/// window) shows in the card.
fn figures_fold_follows_the_preference(ctx: &mut Ctx<'_>) {
    // A wide window: a narrow card folds on its own state, not on the preference.
    ctx.app.set_size(2560, 1440);
    if !open_live_card(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    viewport.set_figures_folded(false);
    feed_open(
        ctx,
        &ui,
        Some((
            27.3,
            &[44.0, 19.0, 16.0, 21.0],
            "Dark = Leak 9 % + Lost 12 %",
        )),
    );
    if !ctx.expect(
        ctx.app.main_view().has("Fold Figures"),
        "figures-fold-shown",
        "the open card of a wide window has no Fold Figures button",
    ) {
        return;
    }
    let folded = set_card_folded(ctx, true);
    ctx.expect(
        folded && viewport.get_figures_folded() && ctx.app.main_view().has("Show Figures"),
        "figures-fold-writes",
        "Fold Figures did not write the preference and fold the card",
    );
    viewport.set_figures_folded(false);
    settle(100);
    pump(200);
    ctx.expect(
        ctx.app.main_view().has("Fold Figures"),
        "figures-fold-follows",
        "the card did not follow a change of the preference after it was folded by its button",
    );
}
