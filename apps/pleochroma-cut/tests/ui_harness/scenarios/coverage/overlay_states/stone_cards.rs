//! The scenario that opens the folding cards of the Stone tab by their bits.

use super::{
    super::{Piece, existing_install},
    routes::{folded_stone_card, parameters, parameters_stone_open},
};
use crate::{scenarios::editor::solved_template, support::Ctx};
use pleochroma_cut::ParametersModel;
use slint::ComponentHandle;

/// The real mask opens every card, and a mask with a card left out names the folded one.
fn the_stone_cards_open_by_their_bits(ctx: &mut Ctx<'_>) {
    if solved_template(ctx).is_none() {
        return;
    }
    if let Err(why) = parameters_stone_open(ctx.app) {
        ctx.expect(false, "stone-cards-open", why);
        return;
    }
    for (mask, title) in [
        (0, "Crystal Axis"),
        (1, "Girdle & Edges"),
        (14, "Crystal Axis"),
        (16, "Crystal Axis"),
    ] {
        ctx.app
            .ui()
            .global::<ParametersModel>()
            .set_stone_folds(mask);
        parameters(ctx.app, 2);
        parameters(ctx.app, 0);
        let folded = folded_stone_card(ctx.app);
        ctx.expect(
            folded.as_deref() == Some(title),
            "stone-card-folded",
            format!("mask {mask}: {folded:?}, expected {title:?}"),
        );
    }
}

/// The scenarios of the overlay states that are not click-through passes.
pub(in crate::scenarios::coverage) fn pieces() -> Vec<Piece> {
    vec![Piece::new(
        "coverage_stone_cards",
        existing_install,
        the_stone_cards_open_by_their_bits,
    )]
}
