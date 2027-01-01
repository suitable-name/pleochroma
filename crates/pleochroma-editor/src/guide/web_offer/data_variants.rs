//! Web overlay for the Zone Colors From Variants lesson of the materials section of the
//! learning path.
//!
//! Every `from` text and `find` fragment below is word for word from the catalogue's lesson; a
//! test applies the overlay to the catalogue and fails when one no longer matches. The browser's
//! Stone tab draws the Color Pattern card (`stone_pattern_card.slint` in the browser's
//! `ui/editor`) and its Color Pattern dialog lays the layers panel beside the stage, so the
//! lesson keeps the desktop's lines for the card and the dialog and rewords the one place
//! line; the shared Path-Traced step names the Render tab's QUALITY pills instead of the
//! desktop's view buttons.

use super::{
    data_viewing::web_path_traced_step,
    overlay::{GuideOverlay, StepOverlay},
};

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    vec![zone_colors()]
}

/// The Zone Colors From Variants lesson on the browser: its window is the Color Pattern dialog
/// that opens from the Stone tab's Color Pattern card, with the layers panel beside the stage,
/// and the shared Path-Traced step names the Render tab's QUALITY pills.
fn zone_colors() -> GuideOverlay {
    GuideOverlay::new("materials-zone-colors-from-variants")
        .step(StepOverlay::of("Open the Color Pattern window").sub(
            "a Layers panel at the right",
            "a Layers panel beside the stage",
        ))
        .step(web_path_traced_step())
}
