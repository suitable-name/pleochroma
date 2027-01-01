//! Scenario: a text field keeps the design's shortcuts to itself while the cutter types, and
//! gives them back when it goes away.

use super::{Scenario, design_helpers::open_tier_form, editor::tier_angle, existing_install};
use crate::support::{Ctx, app::pump, driving};
use pleochroma_cut::{
    CommandPaletteModel, EditorModel, KeyboardHolder, ParametersModel,
    harness_routes::control::Control, harness_support,
};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "text_focus_keeps_the_design_keys",
        seed: existing_install,
        run: a_field_keeps_the_design_keys_to_itself,
    }]
}

/// Presses Ctrl+Z while `field` holds the keyboard and expects the design to stay as it was.
fn design_kept(ctx: &mut Ctx<'_>, field: &str) {
    let before = harness_support::design_revision();
    ctx.press("Ctrl+Z");
    pump(200);
    let after = harness_support::design_revision();
    ctx.expect(
        before.is_some() && after == before,
        "undo-stays-in-the-field",
        format!("Ctrl+Z typed in {field:?} moved the design from {before:?} to {after:?}"),
    );
}

/// A text field keeps the design's keys to itself: Ctrl+Z typed there leaves the design alone
/// and works again as soon as the field is gone. The command palette's search box holds the
/// keyboard while the palette is open.
fn a_field_keeps_the_design_keys_to_itself(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(2560, 1440);
    // A template design with tier 0 selected, so the Tier form (with its Facet Name field) is
    // mounted.
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let first = tier_angle(&ui, 0);
    ui.global::<EditorModel>().invoke_nudge_angle(0, 0.5);
    pump(400);
    if !ctx.expect(
        tier_angle(&ui, 0) != first,
        "text-focus-edit",
        "the angle step before the fields are tried changed nothing",
    ) {
        return;
    }
    let panel = ui.global::<ParametersModel>();
    panel.invoke_show_panel(0);
    pump(200);
    let name = Control::named("Facet Name").role(AccessibleRole::TextInput);
    if let Err(why) = driving::focus_field(ctx.app, name) {
        ctx.expect(false, "text-focus-facet-name", why);
        return;
    }
    design_kept(ctx, "Facet Name");

    panel.invoke_show_panel(2);
    pump(200);
    ctx.expect(
        harness_support::keyboard_holder(ui.window()) != KeyboardHolder::Nothing,
        "text-focus-tab-change",
        "nothing holds the keyboard after the tab of the field was left",
    );
    let azimuth = Control::named("Light Azimuth in Degrees").role(AccessibleRole::TextInput);
    if let Err(why) = driving::focus_field(ctx.app, azimuth) {
        ctx.expect(false, "text-focus-light-azimuth", why);
        return;
    }
    design_kept(ctx, "Light Azimuth in Degrees");

    // Folding takes the field away, and the design's keys work again.
    panel.invoke_collapse();
    pump(200);
    ctx.expect(
        harness_support::keyboard_holder(ui.window()) == KeyboardHolder::Control,
        "text-focus-fold-returns",
        "folding the panel did not give the keyboard back to a control",
    );
    ctx.press("Ctrl+Z");
    ctx.wait_for("Undo takes the step back", Duration::from_secs(30), || {
        tier_angle(&ui, 0) == first
    });
    ctx.expect(
        tier_angle(&ui, 0) == first,
        "undo-works-again",
        format!("tier 0 reads {:?}, was {first:?}", tier_angle(&ui, 0)),
    );

    ctx.press("Ctrl+K");
    pump(200);
    let path = harness_support::focus_path(ui.window());
    ctx.expect(
        harness_support::keyboard_holder(ui.window()) == KeyboardHolder::Line
            && path.iter().any(|element| element.contains("CommandPalette")),
        "text-focus-palette-box",
        format!("the palette's search box does not hold the keyboard: {path:?}"),
    );
    type_in_the_palette_and_leave(ctx, &ui);
    ctx.check_health("a text field keeps the design keys to itself");
}

/// The open palette takes the typed text, and Escape closes it and leaves the keyboard with
/// the window.
fn type_in_the_palette_and_leave(ctx: &mut Ctx<'_>, ui: &pleochroma_cut::MainWindow) {
    let palette = ui.global::<CommandPaletteModel>();
    driving::type_text(ui.window(), "undo");
    pump(100);
    let search = Control::named("Search Commands").role(AccessibleRole::TextInput);
    let typed = driving::field_text(ctx.app, search);
    ctx.expect(
        typed.as_deref() == Some("undo"),
        "text-focus-palette-typed",
        format!("the search box reads {typed:?}, wanted \"undo\""),
    );
    ctx.press("Escape");
    pump(200);
    ctx.expect(
        !palette.get_open()
            && harness_support::keyboard_holder(ui.window()) != KeyboardHolder::Nothing,
        "text-focus-palette-close",
        "Escape left the palette open or the keyboard with nothing",
    );
}
