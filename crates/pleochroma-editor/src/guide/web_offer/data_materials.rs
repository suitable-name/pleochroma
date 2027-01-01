//! Web overlays for the Materials lessons on the browser's Stone tab.
//!
//! The crystal-axis lessons of the Materials section share two steps whose desktop wording names
//! desktop-only places: the shared Path-Traced step, whose click names the view buttons and
//! whose look-for line and explanation name the Solid layer, and "Show the Crystal Axis", whose
//! action names the narrow-view Show menu. The browser's Render tab chooses the tracer under
//! QUALITY, and the Crystal Axis button sits in the toolbar over the picture with no Show menu.
//! The sapphire lesson's "Read the Doubling" step names the desktop's figures card; the browser
//! reads the same figures in the metrics over the Render tab's picture. The set-axis lesson's
//! reading, Pick, Escape, Undo and closing steps hold as the desktop writes them on the
//! browser's Stone tab (the Stone tab place rule rewrites the Pick's way to the inspector's
//! tab); its "Drag the handle" look-for line drops the desktop's Axis angle readout, which the
//! browser shows only in the Render tab's metrics while the handle can be dragged on any tab.
//! The tourmaline, tanzanite and silk lessons share the Path-Traced step only: their Pick and
//! preset steps, the tanzanite's Second Axis step and the silk lesson's Clarity and Crystal Axis
//! steps hold as the desktop words them on the browser's Stone tab (which draws the Material
//! list, the Crystal Axis card's Set for This Stone, presets and Second Axis, and the Clarity
//! card's Inclusions) and keep their Stone tab outline. The shared steps' desktop texts are
//! referenced as constants, so their `from` lines are the catalogue's own word for word; the
//! overlay tests check every `from` line of this file against the catalogue.

use super::{
    data_viewing::WEB_PATH_TRACED,
    overlay::{GuideOverlay, StepOverlay},
};
use crate::guide::tutorials::viewing::{
    CLICK_PATH_TRACED, PATH_TRACED_CHECK, PATH_TRACED_WHY, crystal_axis::SHOW_AXIS_ACTION,
};

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    vec![
        orient_sapphire(),
        tourmaline_axis(),
        best_blue_tanzanite(),
        set_crystal_axis(),
        silk_sapphire(),
    ]
}

/// Orient a Sapphire: the shared Path-Traced and Crystal Axis steps, and the Doubling step
/// reworded for the Render tab's metrics. The Pick, Set for This Stone and Through the Table
/// steps hold as the desktop writes them; the Stone tab place rule rewrites the Pick's way to
/// the inspector's tab.
fn orient_sapphire() -> GuideOverlay {
    GuideOverlay::new("materials-orient-sapphire")
        .step(path_traced_step())
        .step(show_axis_step())
        .step(
            StepOverlay::of("Read the Doubling")
                .line(
                    "Two more numbers stand under the figures card over the picture once a stone has an axis.",
                    "Two more figures join the metrics over the picture on the [[Render]] tab once a stone has an axis.",
                )
                .line(
                    "If the figures card over the picture shows only one short line, click its arrow to open it. Axis and [[Doubling]] show only while the card is open.",
                    "The metrics sit at the bottom left of the [[Render]] tab. In a narrow window, Axis and Doubling share the last row.",
                )
                .line(
                    "Axis is the angle between the crystal axis and the table normal. It reads 0 degrees here.",
                    "After Extinction, Axis is the angle between the crystal axis and the table normal. It reads 0\u{b0} here.",
                ),
        )
}

/// Orient a Tourmaline with the axis in the table: the shared Path-Traced step reworded for
/// the Render tab's QUALITY pills only. The Pick and the preset steps hold as the desktop
/// writes them, since the browser's Stone tab draws the Crystal Axis section and raises its
/// preset events; the Stone tab place rule rewrites the Pick's way to the inspector's tab.
fn tourmaline_axis() -> GuideOverlay {
    GuideOverlay::new("materials-tourmaline-axis-in-table").step(path_traced_step())
}

/// Best Blue Tanzanite: the shared Path-Traced step reworded for the Render tab's QUALITY pills
/// only. The Pick, Second Axis and color-preset steps hold as the desktop writes them, since
/// the browser's Stone tab draws the Crystal Axis card with its Second Axis pills and Turn
/// slider and its color-named presets and raises their events; the Stone tab place rule
/// rewrites the Pick's way to the inspector's tab.
fn best_blue_tanzanite() -> GuideOverlay {
    GuideOverlay::new("materials-best-blue-tanzanite").step(path_traced_step())
}

/// Silk in a Sapphire: the shared Path-Traced step reworded for the Render tab's QUALITY pills
/// only. Every other step holds as the desktop writes it, since the browser's Stone tab draws
/// the Material list, the Crystal Axis card with Set for This Stone, Through the Table and the
/// Second Axis, and the Clarity card's Inclusions presets with Set Silk Turn, Silk Turn and
/// Show Silk Directions; the Stone tab place rule rewrites the Pick's way to the inspector's
/// tab, and the lesson keeps its Stone tab outline.
fn silk_sapphire() -> GuideOverlay {
    GuideOverlay::new("materials-silk-sapphire").step(path_traced_step())
}

/// The look-for line of the "Drag the handle" step on the browser: the Stone tab shows the
/// turned angles. The desktop's Axis angle readout is left out, because the browser shows
/// Axis only in the Render tab's metrics while the handle can be dragged on any tab.
pub(super) const WEB_DRAG_CHECK: &str = "The line leans to where you let go, and the [[Stone]] tab shows [[Set for This Stone]] with a new [[Tilt]] and [[Azimuth]].";

/// Set a Stone's Crystal Axis: the shared Crystal Axis step and the Drag the handle step
/// reworded for the browser. The reading, Pick, Escape, Undo and closing steps hold as the
/// desktop writes them; the Stone tab place rule rewrites the Pick's way to the inspector's
/// tab.
fn set_crystal_axis() -> GuideOverlay {
    GuideOverlay::new("materials-set-crystal-axis")
        .step(show_axis_step())
        .step(
            StepOverlay::of("Drag the handle").line(
                "The line leans to where you let go, the Stone tab shows Set for This Stone with a new Tilt and Azimuth, and the Axis angle over the picture has changed.",
                WEB_DRAG_CHECK,
            ),
        )
}

/// The way the browser shows the Crystal Axis line: its button in the toolbar over the picture,
/// with no narrow-view Show menu; a line already showing is clicked twice.
pub(super) const WEB_SHOW_AXIS: &str = "Click [[Crystal Axis]] in the toolbar over the picture. If the line is already showing, click it twice.";

/// The look-for line of the shared Path-Traced step on the browser: the Render tab's QUALITY
/// pills choose the tracer.
pub(super) const WEB_PATH_TRACED_CHECK: &str = "The picture shows the stone lit with traced light, and [[Path-Traced]] is chosen under QUALITY.";

/// The explanation of the shared Path-Traced step on the browser: the Solid tab is flat-shaded
/// and shows neither the color of the material nor its effects.
pub(super) const WEB_PATH_TRACED_WHY: &str =
    "The [[Solid]] tab is flat-shaded and shows neither the color of the material nor its effects.";

/// The shared Path-Traced step reworded for the browser: the Render tab's QUALITY pills choose
/// the tracer and the Solid tab is flat-shaded.
pub(super) fn path_traced_step() -> StepOverlay {
    StepOverlay::of("Look at it in Path-Traced")
        .line(CLICK_PATH_TRACED, WEB_PATH_TRACED)
        .line(PATH_TRACED_CHECK, WEB_PATH_TRACED_CHECK)
        .line(PATH_TRACED_WHY, WEB_PATH_TRACED_WHY)
}

/// The Show the Crystal Axis step reworded for the browser: the Crystal Axis button is in the
/// toolbar over the picture, with no narrow-view Show menu.
pub(super) fn show_axis_step() -> StepOverlay {
    StepOverlay::of("Show the Crystal Axis").line(SHOW_AXIS_ACTION, WEB_SHOW_AXIS)
}
