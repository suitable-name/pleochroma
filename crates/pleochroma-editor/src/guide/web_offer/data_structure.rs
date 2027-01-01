//! Web overlays for the Play-of-Color and Schiller lessons of the materials section of the
//! learning path.
//!
//! Every `from` text and `find` fragment below is word for word from the catalogue's lesson; a
//! test applies each overlay to the catalogue and fails when one no longer matches. The
//! browser's Stone tab draws the Play-of-Color (Schiller) card (`stone_structure_card.slint` in
//! the browser's `ui/editor`), so both lessons keep the desktop's lines for the card and mark
//! the controls the browser draws there; the shared Path-Traced step names the Render tab's
//! QUALITY pills instead of the desktop's view buttons. The opal lesson's closing figures
//! sentence names the stone effects and Play-of-Color instead of the desktop's Inclusions,
//! Surface Finish and Play-of-Color, since the browser's Stone tab holds them under the stone
//! effects and its Surface Finish names a view pill and the Tier tab's polish list.

use super::{
    data_viewing::web_path_traced_step,
    overlay::{GuideOverlay, StepOverlay},
};

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    vec![play_of_color(), schiller()]
}

/// Play-of-Color on the browser: the Stone tab's Play-of-Color card mirrors the desktop's, so
/// the lesson keeps the desktop's lines and marks the controls the card draws: the card's
/// title and switch, the Pattern pills, Coverage and the Seed's Reseed button. The closing
/// figures sentence is reworded to name the stone effects and Play-of-Color.
fn play_of_color() -> GuideOverlay {
    GuideOverlay::new("materials-opal-play-of-color")
        .step(web_path_traced_step())
        .step(
            StepOverlay::of("The flashes are on")
                .line(
                    "In the Stone tab, open the Play-of-Color card: Show Play-of-Color is on.",
                    "In the Stone tab, open the [[Play-of-Color]] card: [[Show Play-of-Color]] is on.",
                )
                .line(
                    "Under the switch are Pattern, Color Range, Purity, Coverage and a Seed number.",
                    "Under the switch are [[Pattern]], Color Range, Purity, Coverage and a Seed number.",
                ),
        )
        .step(StepOverlay::of("Choose Pinfire").line(
            "Under Pattern, click Pinfire.",
            "Under [[Pattern]], click [[Pinfire]].",
        ))
        .step(StepOverlay::of("Move the color range").line(
            "Drag Color Range, Low End to the right.",
            "Drag [[Color Range, Low End]] to the right.",
        ))
        .step(
            StepOverlay::of("Try a black opal")
                .line(
                    "If the flashes are off, switch Show Play-of-Color on again.",
                    "If the flashes are off, switch [[Show Play-of-Color]] on again.",
                )
                .sub(
                    "Figures ignore Inclusions, Surface Finish and Play-of-Color",
                    "Figures ignore the stone effects and Play-of-Color",
                ),
        )
}

/// Schiller on the browser: the Stone tab's card is titled Schiller for a labradorite and has
/// the same controls as the opal's card.
fn schiller() -> GuideOverlay {
    GuideOverlay::new("materials-labradorite-schiller")
        .step(web_path_traced_step())
        .step(
            StepOverlay::of("The Schiller is on")
                .line(
                    "In the Stone tab, open the Schiller card: Show Schiller is on.",
                    "In the Stone tab, open the [[Schiller]] card: [[Show Schiller]] is on.",
                )
                .line(
                    "Under the switch are Pattern, Color Range, Purity, Coverage and a Seed number.",
                    "Under the switch are [[Pattern]], Color Range, Purity, Coverage and a Seed number.",
                ),
        )
        .step(StepOverlay::of("Change the coverage").line(
            "Drag Coverage to the left.",
            "Drag [[Coverage]] to the left.",
        ))
}
