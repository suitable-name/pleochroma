//! Scenario: the figures card of the design in the editor shows the Axis and the Doubling of a
//! stone that has a crystal axis, with the real workers behind the readouts.

use super::{
    Scenario, editor::solved_template, existing_install, live_figures_caption::set_card_folded,
};
use crate::support::{Ctx, WindowView, app::pump};
use pleochroma_cut::{
    CrystalAxisModel, EditorModel, MainWindow, SettingsModel, SolidPreviewModel,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long the material, the picture or the first Doubling may take.
const WAIT: Duration = Duration::from_secs(60);
/// A window tall enough for the figures card and the card under it.
const TALL: (u32, u32) = (2560, 1440);
/// The path-traced view of `SolidPreviewModel`.
const PATH_TRACED: i32 = 1;
/// The geometry preset Through the Table.
const THROUGH_THE_TABLE: i32 = 0;
/// The fold button of a folded figures card.
const UNFOLD_LABEL: &str = "Show Figures";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_open_design_shows_its_axis_and_doubling",
        seed: existing_install,
        run: axis_and_doubling,
    }]
}

/// Picks the material named `name` from the Material list.
fn pick_material(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    let row = editor
        .get_material_combo_options()
        .iter()
        .position(|option| option.as_str() == name)
        .and_then(|row| i32::try_from(row).ok());
    let Some(row) = row else {
        ctx.expect(false, "axis-figures-material", format!("no {name} in the list"));
        return false;
    };
    editor.invoke_material_picked(row);
    true
}

/// The labels inside the editor's figures card; empty while there is no card.
fn card_labels(ctx: &Ctx<'_>) -> Vec<String> {
    let view = ctx.app.main_view();
    let card = view
        .root
        .query_descendants()
        .match_inherits("EditFigures")
        .find_first();
    card.map_or_default(|card| WindowView::subtree("EditFigures", card, view.size).labels())
}

fn axis_and_doubling(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    ctx.app.set_size(TALL.0, TALL.1);
    pump(300);
    if !pick_material(ctx, &ui, "Sapphire") {
        return;
    }
    let settings = ui.global::<SettingsModel>();
    let axis = ui.global::<CrystalAxisModel>();
    // The override switch is offered before any material is read, so the angle tells that the
    // picture traces the sapphire.
    if !ctx.wait_for("sapphire has a crystal axis", WAIT, || {
        !axis.get_axis_angle_text().is_empty()
    }) {
        return;
    }
    let preview = ui.global::<SolidPreviewModel>();
    preview.set_view_mode(PATH_TRACED);
    preview.invoke_view_mode_changed(PATH_TRACED);
    settings.set_c_axis_override_enabled(true);
    settings.invoke_c_axis_override_changed(true);
    axis.invoke_geometry_preset_chosen(THROUGH_THE_TABLE);
    if !ctx.wait_for("the Doubling of the picture is measured", WAIT, || {
        axis.get_axis_angle_text() == "0\u{b0}" && !axis.get_doubling_text().is_empty()
    }) {
        return;
    }
    // An open card offers no unfold button and is not pressed.
    if ctx.app.main_view().has(UNFOLD_LABEL) {
        set_card_folded(ctx, false);
    }
    let labels = card_labels(ctx);
    ctx.expect(
        labels.iter().any(|label| label == "Axis 0\u{b0}"),
        "axis-figures-axis",
        format!("the card shows no Axis of 0 degrees: {labels:?}"),
    );
    ctx.expect(
        labels
            .iter()
            .any(|label| label.starts_with("Doubling ") && label.ends_with(" arcmin")),
        "axis-figures-doubling",
        format!("the card shows no Doubling: {labels:?}"),
    );

    if !pick_material(ctx, &ui, "Diamond") {
        return;
    }
    if !ctx.wait_for("diamond has no crystal axis", WAIT, || {
        axis.get_axis_angle_text().is_empty()
    }) {
        return;
    }
    pump(300);
    let labels = card_labels(ctx);
    ctx.expect(
        !labels.is_empty()
            && !labels
                .iter()
                .any(|label| label.starts_with("Axis ") || label.starts_with("Doubling")),
        "axis-figures-isotropic",
        format!("an isotropic stone still has the figures of an axis: {labels:?}"),
    );
}
