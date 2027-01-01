//! Putting the RI range into `RiRangeModel`: the geometric hint first, then the traced chip.
//!
//! The texts are the editor crate's (`view_model::ri_traced` and `view_model::ri_hint`), so every
//! front end shows the same ones.

use crate::{MainWindow, RiRangeModel};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, optics_hints::geometric_ri_hint};
use pleochroma_editor::{
    ri_range::{HIGH_BOUND_CALIBRATED, RiRange},
    view_model::{
        ri_hint::hint_texts,
        ri_traced::{built_in_indices, traced_texts},
    },
};
use slint::ComponentHandle;

/// Shows the geometric hint (chip state 1), or hides the chip when the design has none.
pub(super) fn show_hint(ui: &MainWindow, design: &Design, solved: &[SolvedTier]) {
    let Some(hint) = geometric_ri_hint(design, solved) else {
        hide(ui);
        return;
    };
    let (text, hover) = hint_texts(&hint);
    let model = ui.global::<RiRangeModel>();
    model.set_chip_state(1);
    model.set_chip_text(text.into());
    model.set_chip_hover(hover.into());
}

/// Shows the traced range (chip state 2). A range with no low bound leaves the chip as it is.
pub(super) fn show_traced(ui: &MainWindow, range: &RiRange) {
    let Some((text, hover)) = traced_texts(range, built_in_indices(), HIGH_BOUND_CALIBRATED) else {
        return;
    };
    let model = ui.global::<RiRangeModel>();
    model.set_chip_state(2);
    model.set_chip_text(text.into());
    model.set_chip_hover(hover.into());
}

/// Hides the chip.
pub(super) fn hide(ui: &MainWindow) {
    let model = ui.global::<RiRangeModel>();
    model.set_chip_state(0);
    model.set_chip_text("".into());
    model.set_chip_hover("".into());
}

