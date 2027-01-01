//! The material facts of the Stone tab's identity card: the four facts of Topaz, the
//! `Material Details...` button and the two states without material data.

use super::{
    super::{
        editor::{Card, show_edit_tab, template_design},
        main_window::{select_render_view, select_top_tab_model, wait_for_editor_picture},
    },
    close_with_escape, open_window, row_count,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    EditorModel, MainWindow, MaterialReferenceModel, ParametersModel, ViewportModel,
    harness_effects::judges::stone_facts::{StoneFacts, TOPAZ},
    harness_routes::control::Control,
};
use slint::ComponentHandle;
use std::time::Duration;

/// The name a fold card of these facts would have; they stand on the identity card.
const CARD_LABEL: &str = "Gem Data";
/// The identity card button that opens the window.
const DETAILS_BUTTON: &str = "Material Details...";
/// The line of a custom material without gem data (its first part; the link follows).
const EMPTY_LINE: &str = "No gem data yet";
/// The text of the link that opens the Material Editor from that line.
const EDIT_LINK: &str = "add it in the Material Editor";
/// The material put on the design; all four of its facts are recorded.
const MATERIAL: &str = "Topaz";

/// Whether some accessible label of the main window contains `part`.
fn any_label_contains(labels: &[String], part: &str) -> bool {
    labels.iter().any(|label| label.contains(part))
}

/// A template design with the side panel open on the Stone tab, every fold card closed. The
/// tab reads `ParametersModel.stone_folds` when it mounts, so the bits are set first and the tab is
/// mounted again through another one.
fn open_stone_tab(ctx: &mut Ctx<'_>) -> bool {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return false;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 0);
    let dock = ui.global::<ParametersModel>();
    dock.set_stone_folds(0);
    dock.set_open(true);
    dock.invoke_show_tab(1);
    pump(300);
    dock.invoke_show_tab(0);
    pump(600);
    true
}

/// Puts [`MATERIAL`] on the design. The picture must be the editor's own, so that the apply
/// takes the design and not a library view.
fn put_material_on_design(ctx: &mut Ctx<'_>) -> bool {
    let picture = wait_for_editor_picture(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let applied = picture
        && ui.global::<ViewportModel>().get_shows_editor_design()
        && ui
            .global::<EditorModel>()
            .invoke_apply_named_material(MATERIAL.into(), 0.0)
            == 0;
    ctx.expect(
        applied,
        "stone-material",
        format!("{MATERIAL} could not be put on the design"),
    )
}

/// Every fact of Topaz is in the model and drawn on the tab.
fn check_facts(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let sg = editor.get_gem_sg();
    let mohs = editor.get_gem_mohs();
    let toughness = editor.get_gem_toughness();
    let cleavage = editor.get_gem_cleavage();
    let shown = StoneFacts {
        sg: &sg,
        mohs: &mohs,
        toughness: &toughness,
        cleavage: &cleavage,
    };
    for (check, why) in TOPAZ.problems(&shown, &ctx.app.main_view().labels()) {
        ctx.expect(false, check, why);
    }
    ctx.expect(
        editor.get_gem_cleavage_warns(),
        "gem-cleavage-warns",
        "the cleavage of Topaz is not marked as a cutting risk",
    );
    ctx.expect(
        !editor.get_gem_empty(),
        "gem-not-empty",
        "EditorModel.gem_empty is set for a built-in material",
    );
}

/// The material facts of the identity card: the chips, the button, the empty and hidden states.
pub(super) fn run(ctx: &mut Ctx<'_>) {
    if !open_stone_tab(ctx) || !put_material_on_design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();

    let pushed = ctx.wait_for(
        "the material facts of Topaz are pushed",
        Duration::from_secs(10),
        || editor.get_gem_card_shown() && editor.get_gem_name().as_str() == MATERIAL,
    );
    if !pushed {
        return;
    }
    pump(300);
    ctx.expect(
        !ctx.app.main_view().has(CARD_LABEL),
        "gem-card-removed",
        format!("the Stone tab still has a {CARD_LABEL:?} fold card"),
    );
    check_facts(ctx, &ui);
    ctx.check_health("Stone tab, material facts");
    ctx.sweep_main_at_sizes("Stone tab, material facts");
    details_button_opens_window(ctx, &ui);
}

/// The identity card's `Material Details...` button opens the Material Reference window with a
/// material selected on the table page, then the custom-material states are checked.
fn details_button_opens_window(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    // Material Details... opens the window with a material selected.
    let has_button = ctx.app.main_view().has(DETAILS_BUTTON);
    ctx.expect(
        has_button,
        "gem-card-button",
        format!("the identity card has no {DETAILS_BUTTON:?} button"),
    );
    let credit = ctx.press_or_drive(Control::named(DETAILS_BUTTON), |app| {
        app.ui()
            .global::<EditorModel>()
            .invoke_open_material_reference("".into());
    });
    let opened = ctx.wait_for(
        "Material Details... opens the window",
        Duration::from_secs(10),
        || open_window().is_some(),
    );
    if let Some(credit) = credit {
        credit
            .drives("EditorModel.open_material_reference")
            .judge(opened);
    }
    ctx.expect(
        opened,
        "gem-card-opens-window",
        "Material Details... did not open the Material Reference window",
    );
    if let Some(window) = open_window().filter(|_| opened) {
        pump(300);
        let model = window.global::<MaterialReferenceModel>();
        ctx.expect(
            row_count(&model) > 0 && model.get_selected() >= 0,
            "gem-card-selects",
            format!(
                "the window holds {} row(s) with row {} selected",
                row_count(&model),
                model.get_selected()
            ),
        );
        ctx.expect(
            model.get_page() == 0,
            "gem-card-table-page",
            "the window opens on the details page instead of the table",
        );
        ctx.check_health("Material Reference opened from the card");
        close_with_escape(ctx, &window, "gem-card-window-escape");
    }

    custom_empty_and_hidden(ctx, ui);
}

/// The identity card of a custom material without gem data, and with no material.
///
/// A custom material without gem data needs the Material Editor save flow; the fields are
/// written the way the push does for it (`gem_empty`, no chip values), and the rendering of
/// them is what is checked.
fn custom_empty_and_hidden(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_gem_card_shown(true);
    editor.set_gem_empty(true);
    editor.set_gem_sg("".into());
    editor.set_gem_mohs("".into());
    editor.set_gem_toughness("".into());
    editor.set_gem_cleavage("".into());
    editor.set_gem_cleavage_warns(false);
    pump(400);
    let view = ctx.app.main_view();
    let labels = view.labels();
    ctx.expect(
        any_label_contains(&labels, EMPTY_LINE),
        "gem-card-empty-line",
        format!("the card of a custom material without gem data shows no {EMPTY_LINE:?} line"),
    );
    ctx.expect(
        view.has(EDIT_LINK),
        "gem-card-empty-link",
        format!("the empty line has no {EDIT_LINK:?} link"),
    );
    ctx.expect(
        !any_label_contains(&labels, "Mohs hardness"),
        "gem-card-empty-no-chips",
        "a custom material without gem data still shows a Mohs chip",
    );
    ctx.check_health("Stone tab, custom material without gem data");
    ctx.sweep_main_at_sizes("Stone tab, custom material without data");

    editor.set_gem_empty(false);
    editor.set_gem_card_shown(false);
    pump(400);
    let view = ctx.app.main_view();
    ctx.expect(
        !view.has(DETAILS_BUTTON) && !any_label_contains(&view.labels(), EMPTY_LINE),
        "gem-card-hidden",
        "the material facts show although the design has no material",
    );
    ctx.check_health("Stone tab, no material facts");
}
