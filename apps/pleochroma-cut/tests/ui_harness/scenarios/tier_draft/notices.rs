//! Scenarios: the draft notice ends with its draft, every start of a new tier opens the form it
//! names, and the concave form draws the tool.

use super::super::{
    editor::{tier_angle, tier_count},
    existing_install,
};
use super::{
    super::design_helpers::{
        ANGLE_FIELD, click_tier_row, open_tier_form, text_field, type_into,
    },
    Scenario, press_for, read_error, tile_on,
};
use pleochroma_cut::harness_support;
use crate::support::{Ctx, HarnessApp, app::pump, driving};
use pleochroma_cut::{
    CommandModel, ConcaveFormData, EditorModel, MainWindow, TierDraft,
    harness_routes::control::Control,
};
use slint::{ComponentHandle, Model, platform::Key};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_saved_draft_takes_its_notice_down_in_the_app",
            seed: existing_install,
            run: a_saved_draft_takes_its_notice_down,
        },
        Scenario {
            name: "an_added_tier_takes_the_notice_of_its_draft_down_in_the_app",
            seed: existing_install,
            run: an_added_tier_takes_the_notice_of_its_draft_down,
        },
        Scenario {
            name: "keep_draft_still_keeps_the_draft",
            seed: existing_install,
            run: keep_draft_still_keeps_the_draft,
        },
        Scenario {
            name: "add_tier_after_a_concave_tier_opens_the_flat_form",
            seed: existing_install,
            run: add_tier_after_a_concave_tier_opens_the_flat_form,
        },
        Scenario {
            name: "add_tier_replaces_a_blank_concave_form",
            seed: existing_install,
            run: add_tier_replaces_a_blank_concave_form,
        },
        Scenario {
            name: "a_started_concave_draft_is_asked_about",
            seed: existing_install,
            run: a_started_concave_draft_is_asked_about,
        },
        Scenario {
            name: "the_picture_follows_the_form",
            seed: existing_install,
            run: the_picture_follows_the_form,
        },
    ]
}

/// Whether something labelled `label` is on screen.
fn on_screen(app: &HarnessApp, label: &str) -> bool {
    !app.main_view().by_label(label).is_empty()
}

/// Gives the Angle field the keyboard. Returns whether the field was found.
fn focus_angle(app: &HarnessApp) -> bool {
    let field = app
        .main_view()
        .by_label("Angle in Degrees")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    field.is_some_and(|field| {
        field.invoke_accessible_default_action();
        pump(150);
        true
    })
}

/// Types the refused angle and clicks row 2, which raises the notice; the error toast is
/// read.
fn refuse_a_move(ctx: &mut Ctx<'_>) -> bool {
    let mark = harness_support::message_mark();
    let refused = type_into(ctx, ANGLE_FIELD, "95") && click_tier_row(ctx.app, 2);
    let up = refused && on_screen(ctx.app, "Keep Draft");
    let told = read_error(ctx, mark, "exceeds 90");
    ctx.expect(told, "notice-error", "the refused move did not say why");
    ctx.expect(up, "notice-up", "the refused move raised no notice")
}

/// A saved draft takes its notice with it, and the selection goes back to the saved tier.
fn a_saved_draft_takes_its_notice_down(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    if !refuse_a_move(ctx) {
        return;
    }
    let entered = focus_angle(ctx.app) && type_into(ctx, ANGLE_FIELD, "45");
    driving::stroke(ui.window(), Key::Return);
    pump(300);
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        entered
            && !on_screen(ctx.app, "Keep Draft")
            && editor.get_selected_tier_index() == 0
            && tier_angle(&ui, 0).starts_with("45"),
        "save-ends-notice",
        format!(
            "after Enter: notice {}, row {}, angle {:?}",
            on_screen(ctx.app, "Keep Draft"),
            editor.get_selected_tier_index(),
            tier_angle(&ui, 0)
        ),
    );
    let clicked = click_tier_row(ctx.app, 2);
    let second = editor
        .get_tiers()
        .row_data(1)
        .map(|row| row.angle_full.to_string());
    let shown = driving::field_text(ctx.app, ANGLE_FIELD);
    ctx.expect(
        clicked && !on_screen(ctx.app, "Keep Draft") && shown == second,
        "next-row-loads",
        format!("the form shows {shown:?}, expected {second:?}"),
    );
    ctx.check_health("saved draft ends its notice");
}

/// A new tier's notice ends when the tier is added, and the added row stays selected.
fn an_added_tier_takes_the_notice_of_its_draft_down(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let before = tier_count(&ui);
    editor.invoke_begin_new_tier(false);
    pump(300);
    let typed = type_into(ctx, text_field("Facet Name"), "P9") && type_into(ctx, ANGLE_FIELD, "41");
    let clicked = click_tier_row(ctx.app, 1);
    ctx.expect(
        typed && clicked && on_screen(ctx.app, "Keep Draft"),
        "new-draft-notice",
        "a click over a new draft raised no notice",
    );
    let completed = if type_into(ctx, text_field("Index Positions"), "0, 24") {
        let add = Control::named("Add This Tier");
        press_for(ctx, add, 400, || tier_count(&ui) == before + 1)
    } else {
        Err("the index positions were not typed".to_owned())
    };
    // The new tier goes in right after the row the table marks, so it is found by its name.
    let selected = usize::try_from(editor.get_selected_tier_index())
        .ok()
        .and_then(|row| editor.get_tiers().row_data(row))
        .map(|row| row.name.to_string());
    ctx.expect(
        completed.is_ok()
            && tier_count(&ui) == before + 1
            && !on_screen(ctx.app, "Keep Draft")
            && selected.as_deref() == Some("P9"),
        "add-ends-notice",
        format!(
            "press {completed:?}, tiers {} of {before}, row {} named {selected:?}, notice {}",
            tier_count(&ui),
            editor.get_selected_tier_index(),
            on_screen(ctx.app, "Keep Draft")
        ),
    );
    ctx.check_health("added tier ends its notice");
}

/// "Keep Draft" hides the notice and leaves the form and the selection as they are.
fn keep_draft_still_keeps_the_draft(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    if !refuse_a_move(ctx) {
        return;
    }
    let keep = Control::named("Keep Draft");
    let kept = press_for(ctx, keep, 200, || !on_screen(ctx.app, "Keep Draft"));
    let shown = driving::field_text(ctx.app, ANGLE_FIELD);
    ctx.expect(
        kept.is_ok()
            && shown.as_deref() == Some("95")
            && ui.global::<EditorModel>().get_selected_tier_index() == 1,
        "keep-draft",
        format!(
            "press {kept:?}, field {shown:?}, row {}",
            ui.global::<EditorModel>().get_selected_tier_index()
        ),
    );
}

/// Fills and adds a concave tier from the blank concave form.
fn add_a_concave_tier(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let before = tier_count(ui);
    ui.global::<EditorModel>().invoke_add_concave_tier();
    pump(300);
    let filled = type_into(ctx, ANGLE_FIELD, "-42")
        && type_into(ctx, text_field("Index Positions"), "0, 24")
        && type_into(ctx, text_field("D/W, Tool Diameter over Girdle Width"), "0.25");
    let added = if filled {
        let add = Control::named("Add Concave Tier");
        press_for(ctx, add, 400, || tier_count(ui) == before + 1)
    } else {
        Err("the concave form was not filled".to_owned())
    };
    ctx.expect(
        added.is_ok(),
        "concave-tier-added",
        format!("the concave tier was not added: {added:?}"),
    )
}

/// "+ Add Tier" opens the flat form after a concave tier.
fn add_tier_after_a_concave_tier_opens_the_flat_form(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    if !add_a_concave_tier(ctx, &ui) {
        return;
    }
    let add = Control::named("+ Add Tier");
    let pressed = press_for(ctx, add, 300, || {
        driving::field_text(ctx.app, ANGLE_FIELD).is_some()
            && !on_screen(ctx.app, "Tool Shape")
            && !ui.global::<EditorModel>().get_inspector_concave_mode()
    });
    ctx.expect(
        pressed.is_ok(),
        "flat-form",
        format!("Add Tier did not open the flat form: {pressed:?}"),
    );
    ctx.check_health("add tier after concave");
}

/// The palette command opens the flat form over a blank concave one, and "Concave Tier"
/// brings the concave form back.
fn add_tier_replaces_a_blank_concave_form(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_selected_tier_index(-1);
    pump(300);
    editor.invoke_add_concave_tier();
    pump(300);
    ctx.expect(
        on_screen(ctx.app, "Tool Shape"),
        "concave-form",
        "no concave form",
    );
    ui.global::<CommandModel>().invoke_run("tiers.add".into());
    pump(300);
    ctx.expect(
        !on_screen(ctx.app, "Tool Shape")
            && driving::field_text(ctx.app, ANGLE_FIELD).is_some(),
        "command-opens-flat",
        "the Add Tier command left the concave form",
    );
    editor.invoke_add_concave_tier();
    pump(300);
    ctx.expect(
        on_screen(ctx.app, "Tool Shape"),
        "concave-again",
        "Concave Tier did not open the concave form",
    );
}

/// A half-typed concave tier is asked about before a flat one is started.
fn a_started_concave_draft_is_asked_about(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_selected_tier_index(-1);
    pump(300);
    editor.invoke_add_concave_tier();
    pump(300);
    let asked = if type_into(ctx, text_field("Facet Name"), "Groove") {
        let add = Control::named("+ Add Tier");
        press_for(ctx, add, 300, || {
            on_screen(ctx.app, "You have unsaved changes to the new tier draft.")
        })
    } else {
        Err("the facet name was not typed".to_owned())
    };
    ctx.expect(
        asked.is_ok() && on_screen(ctx.app, "Tool Shape"),
        "concave-draft-asked",
        format!("no notice over the concave draft: {asked:?}"),
    );
    let discard = Control::named("Discard Draft, Start New");
    let discarded = press_for(ctx, discard, 300, || !on_screen(ctx.app, "Tool Shape"));
    let shown = driving::field_text(ctx.app, ANGLE_FIELD);
    ctx.expect(
        discarded.is_ok() && shown.as_deref() == Some("0.0"),
        "flat-blank",
        format!("after Discard ({discarded:?}) the field reads {shown:?}"),
    );
}

/// The commands of the picture for the draft the concave form holds.
fn drawn_tool(ui: &MainWindow) -> String {
    let draft = ui.global::<TierDraft>();
    let data = ConcaveFormData {
        angle_deg: draft.get_c_angle(),
        diameter_ratio: draft.get_c_diameter(),
        tool: if draft.get_c_tool() == 4 { "SPH" } else { "CYL" }.into(),
        ..ConcaveFormData::default()
    };
    let gear = ui.global::<EditorModel>().get_gear_teeth();
    let teeth = f32::from(u16::try_from(gear).unwrap_or_default());
    draft
        .invoke_concave_tool_picture(data, teeth)
        .side_tool
        .to_string()
}

/// The picture of the concave form follows the tool that is picked.
fn the_picture_follows_the_form(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    ui.global::<EditorModel>().invoke_add_concave_tier();
    pump(300);
    let typed = type_into(ctx, ANGLE_FIELD, "-42")
        && type_into(ctx, text_field("D/W, Tool Diameter over Girdle Width"), "0.3");
    let picked = if typed {
        let tile = Control::named("Sphere (SPH)");
        press_for(ctx, tile, 0, || tile_on(ctx.app, "Sphere (SPH)"))
    } else {
        Err("the concave form was not filled".to_owned())
    };
    let sphere = drawn_tool(&ui);
    let tile = Control::named("Cylinder (CYL)");
    let repicked = press_for(ctx, tile, 0, || tile_on(ctx.app, "Cylinder (CYL)"));
    let cylinder = drawn_tool(&ui);
    ctx.expect(
        picked.is_ok() && repicked.is_ok() && on_screen(ctx.app, "Tool on the Stone"),
        "picture-shown",
        format!("the picture of the tool is not on screen: {picked:?}, {repicked:?}"),
    );
    ctx.expect(
        !sphere.is_empty() && sphere != cylinder,
        "picture-follows",
        format!("sphere {sphere:?}, cylinder {cylinder:?}"),
    );
    ctx.check_health("tool picture");
}
