//! Typed text that still waits is part of the design an action works on.

mod annotations;
mod material_lists;
mod ri_index;

pub(super) use material_lists::{editor_element, pick_coefficients, pick_in_editor, sellmeier_fields};

use super::{
    Scenario,
    color_intent::{reveal_in_sidebar, stone_tab},
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    main_window::select_top_tab_model,
    design_helpers::{
        ANGLE_FIELD, TALL_INSPECTOR, advanced_mode, free_tier, open_tier_form, raise_inspector,
        text_field, type_into,
    },
    dialogs::nudge_first_tier,
    files::save_as,
    tier_draft::open_inline_editor,
};
use crate::support::{Ctx, HarnessApp, app::pump, driving};
use pleochroma_cut::{
    EditorModel, MainWindow, OptimizeModel,
    ParametersModel, harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, Model,
    platform::{Key, PointerEventButton},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

const FIELD: &str = "Angle in Degrees";
const STONE_WIDTH: &str = "Girdle Width in Millimeters";
const PREFORM_WIDTH: &str = "Girdle Width (mm)";
const GRAVITY: &str = "Specific Gravity Override";

/// The journeys of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "an_effect_that_still_waits_is_part_of_the_optimized_design",
            seed: existing_install,
            run: an_effect_that_still_waits_is_part_of_the_optimized_design,
        },
        Scenario {
            name: "an_action_applies_typed_text_first_and_stops_at_a_bad_one",
            seed: existing_install,
            run: an_action_applies_typed_text_first_and_stops_at_a_bad_one,
        },
        Scenario {
            name: "typed_text_is_applied_when_its_field_goes_away_but_not_by_the_autosave",
            seed: existing_install,
            run: typed_text_is_applied_when_its_field_goes_away_but_not_by_the_autosave,
        },
        Scenario {
            name: "a_filled_form_is_asked_about_without_a_save",
            seed: existing_install,
            run: a_filled_form_is_asked_about_without_a_save,
        },
        Scenario {
            name: "a_typed_field_follows_applies_once_and_marks_a_refusal",
            seed: existing_install,
            run: a_typed_field_follows_applies_once_and_marks_a_refusal,
        },
        Scenario {
            name: "a_typed_width_survives_folding_the_panel",
            seed: existing_install,
            run: a_typed_width_survives_folding_the_panel,
        },
        Scenario {
            name: "a_typed_width_survives_a_change_of_place",
            seed: existing_install,
            run: a_typed_width_survives_a_change_of_place,
        },
        Scenario {
            name: "a_draft_belongs_to_the_tier_it_was_typed_for",
            seed: existing_install,
            run: a_draft_belongs_to_the_tier_it_was_typed_for,
        },
        Scenario {
            name: "a_follow_combo_shows_the_model_after_a_refusal_and_a_new_list",
            seed: existing_install,
            run: material_lists::a_follow_combo_shows_the_model_after_a_refusal_and_a_new_list,
        },
    ]
    .into_iter()
    .chain(annotations::scenarios())
    .chain(ri_index::scenarios())
    .collect()
}

/// Gives the text field labelled `label` the keyboard. Returns whether it was found.
fn focus_field(app: &HarnessApp, label: &str) -> bool {
    let field = app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    field.is_some_and(|field| {
        field.invoke_accessible_default_action();
        pump(150);
        true
    })
}

/// The text and the description of the text field labelled `label`.
fn field_reads(app: &HarnessApp, label: &str) -> Option<(String, String)> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .map(|field| {
            let text = |value: Option<slint::SharedString>| {
                value.map_or_default(|value| value.to_string())
            };
            (
                text(field.accessible_value()),
                text(field.accessible_description()),
            )
        })
}

fn design_width() -> Option<f64> {
    harness_support::editor_design().and_then(|design| design.girdle_diameter_mm)
}

/// The girdle width of the Stone tab, from the keystroke to the undo step.
fn a_typed_field_follows_applies_once_and_marks_a_refusal(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if !ctx.expect(
        reveal_in_sidebar(ctx.app, STONE_WIDTH),
        "width-field",
        "the girdle width field was not found",
    ) {
        return;
    }
    let could_undo = editor.get_can_undo();
    let width = editor.get_design_girdle_diameter_text();

    let focused = focus_field(ctx.app, STONE_WIDTH);
    driving::stroke(ui.window(), Key::Tab);
    ctx.expect(
        focused
            && editor.get_can_undo() == could_undo
            && editor.get_design_girdle_diameter_text() == width,
        "untouched-width",
        "leaving an untouched field changed the design",
    );

    let typed = focus_field(ctx.app, STONE_WIDTH) && type_into(ctx, text_field(STONE_WIDTH), "6.5+0.25");
    driving::stroke(ui.window(), Key::Return);
    driving::stroke(ui.window(), Key::Tab);
    ctx.expect(
        typed && design_width() == Some(6.75),
        "width-applied",
        format!("typed {typed}, the design has {:?}", design_width()),
    );
    editor.invoke_undo();
    pump(400);
    let shown = field_reads(ctx.app, STONE_WIDTH).map(|(text, _)| text);
    ctx.expect(
        editor.get_can_undo() == could_undo
            && editor.get_design_girdle_diameter_text() == width
            && shown.as_deref() == Some(width.as_str()),
        "one-undo-step",
        format!("after one Undo the field reads {shown:?}"),
    );

    let typed = focus_field(ctx.app, STONE_WIDTH) && type_into(ctx, text_field(STONE_WIDTH), "abc");
    let mark = harness_support::message_mark();
    driving::stroke(ui.window(), Key::Tab);
    let refusal = "Girdle width 'abc' is not a number.";
    ctx.expect_message(mark, "error", refusal);
    let reads = field_reads(ctx.app, STONE_WIDTH);
    ctx.expect(
        typed && reads == Some(("abc".to_owned(), refusal.to_owned())),
        "refusal-marked",
        format!("the field reads {reads:?}"),
    );
    let focused = focus_field(ctx.app, STONE_WIDTH);
    driving::stroke(ui.window(), Key::Escape);
    let shown = field_reads(ctx.app, STONE_WIDTH).map(|(text, _)| text);
    ctx.expect(
        focused && shown.as_deref() == Some(width.as_str()),
        "escape-reverts",
        format!("after Escape the field reads {shown:?}"),
    );
    ctx.check_health("a typed girdle width");
}

/// A width typed and not entered is applied when its field goes away.
fn a_typed_width_survives_folding_the_panel(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let panel = ui.global::<ParametersModel>();
    let width = editor.get_design_girdle_diameter_text();
    let typed = reveal_in_sidebar(ctx.app, STONE_WIDTH) && type_into(ctx, text_field(STONE_WIDTH), "8");
    panel.invoke_collapse();
    pump(600);
    ctx.expect(
        typed && editor.get_design_girdle_diameter_text().as_str() == "8.0000",
        "fold-applies-width",
        format!("the design reads {:?}", editor.get_design_girdle_diameter_text()),
    );

    let show_preform = || {
        panel.invoke_show_panel(0);
        editor.set_inspector_collapsed(false);
        editor.set_inspector_height(TALL_INSPECTOR);
        editor.set_inspector_tab(1);
        pump(400);
    };
    show_preform();
    let typed = type_into(ctx, text_field(PREFORM_WIDTH), "9");
    let noted = ctx.app.main_view().has("Enter applies");
    panel.invoke_show_panel(1);
    pump(600);
    let stone = reveal_in_sidebar(ctx.app, STONE_WIDTH)
        .then(|| field_reads(ctx.app, STONE_WIDTH))
        .flatten()
        .map(|(text, _)| text);
    ctx.expect(
        typed
            && noted
            && editor.get_design_girdle_diameter_text().as_str() == "9.0000"
            && stone.as_deref() == Some("9.0000"),
        "tab-change-applies-width",
        format!("typed {typed}, noted {noted}, the Stone tab reads {stone:?}"),
    );
    editor.invoke_undo();
    pump(300);
    let first = editor.get_design_girdle_diameter_text();
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        first.as_str() == "8.0000" && editor.get_design_girdle_diameter_text() == width,
        "one-step-each",
        format!("the first Undo left {first:?}"),
    );

    advanced_mode(&ui);
    show_preform();
    let typed = focus_field(ctx.app, GRAVITY) && type_into(ctx, text_field(GRAVITY), "3.5");
    let noted = ctx.app.main_view().has("Enter applies");
    driving::stroke(ui.window(), Key::Return);
    ctx.expect(
        typed
            && noted
            && !ctx.app.main_view().has("Enter applies")
            && editor.get_design_specific_gravity_text().as_str() == "3.5000",
        "gravity-note",
        format!(
            "typed {typed}, noted {noted}, the design reads {:?}",
            editor.get_design_specific_gravity_text()
        ),
    );
    ctx.check_health("yield fields that go away");
}

/// A width typed and not entered is in the design after another place is shown, and after the
/// panel's fold button.
fn a_typed_width_survives_a_change_of_place(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let width = editor.get_design_girdle_diameter_text();

    let typed = reveal_in_sidebar(ctx.app, STONE_WIDTH) && type_into(ctx, text_field(STONE_WIDTH), "8");
    select_top_tab_model(ctx.app, 1);
    pump(20);
    ctx.expect(
        typed && editor.get_design_girdle_diameter_text().as_str() == "8.0000",
        "place-change-applies-width",
        format!("typed {typed}, the design reads {:?}", editor.get_design_girdle_diameter_text()),
    );

    select_top_tab_model(ctx.app, 0);
    ui.global::<ParametersModel>().invoke_show_panel(1);
    pump(400);
    let typed = reveal_in_sidebar(ctx.app, STONE_WIDTH) && type_into(ctx, text_field(STONE_WIDTH), "9");
    let parameters = ui.global::<ParametersModel>();
    let fold = Control::named("Fold the panel away to its rail: the picture takes the room");
    let folded =
        driving::press(ctx.app, fold).map(|credit| credit.judge(!parameters.get_open()));
    pump(600);
    let shown = driving::press(ctx.app, Control::named("Show the tiers")).map(|credit| {
        credit.judge(parameters.get_open() && parameters.get_panel_tab() == 0);
    });
    pump(300);
    ctx.expect(
        typed
            && folded.is_ok()
            && shown.is_ok()
            && editor.get_design_girdle_diameter_text().as_str() == "9.0000",
        "fold-button-applies-width",
        format!(
            "typed {typed}, folded {folded:?}, shown {shown:?}, the design reads {:?}",
            editor.get_design_girdle_diameter_text()
        ),
    );

    editor.invoke_undo();
    pump(300);
    let first = editor.get_design_girdle_diameter_text();
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        first.as_str() == "8.0000" && editor.get_design_girdle_diameter_text() == width,
        "one-step-for-each-width",
        format!("the first Undo left {first:?}"),
    );
    ctx.check_health("a typed width and a change of place");
}

/// Text typed for one tier never lands on another.
fn a_draft_belongs_to_the_tier_it_was_typed_for(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    wait_for_solve(ctx, &ui);
    let tiers = ui.global::<EditorModel>().get_tiers();
    let first = free_tier(&ui);
    let second = first.and_then(|first| {
        let angle = tiers.row_data(first)?.angle_deg;
        (0..tiers.row_count())
            .find(|&at| tiers.row_data(at).is_some_and(|row| row.angle_deg != angle))
    });
    let (Some(first), Some(second)) = (first, second) else {
        ctx.expect(false, "two-tiers", "the template has no two tiers to tell apart");
        return;
    };
    let kept = design_angle(second);
    if !ctx.expect(
        open_inline_editor(ctx, &ui, first),
        "inline-editor-opens",
        "the angle cell did not open its editor",
    ) {
        return;
    }
    driving::stroke(ui.window(), "4");
    driving::stroke(ui.window(), "1");
    let opened = open_inline_editor(ctx, &ui, second);
    wait_for_solve(ctx, &ui);
    ctx.expect(
        opened && holds_angle(first, 41.0) && design_angle(second) == kept,
        "draft-stays-with-its-tier",
        format!(
            "tier {} at {:?}, tier {} at {:?}",
            first + 1,
            design_angle(first),
            second + 1,
            design_angle(second)
        ),
    );
    ctx.check_health("a typed angle and another tier");
}

/// The angle of tier `tier` of the live design, without its sign.
fn design_angle(tier: usize) -> Option<f64> {
    harness_support::editor_design()
        .and_then(|design| design.tiers.get(tier).map(|found| found.angle_deg.abs()))
}

fn holds_angle(tier: usize, expected: f64) -> bool {
    design_angle(tier).is_some_and(|angle| (angle - expected).abs() < 1e-6)
}

/// Gives the Tier form's Angle field the keyboard.
fn focus_angle_field(app: &HarnessApp) -> bool {
    let field = app
        .main_view()
        .by_label(FIELD)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    field.is_some_and(|field| {
        field.mock_single_click(PointerEventButton::Left);
        pump(150);
        true
    })
}

fn wait_for_solve(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the design is solved", Duration::from_secs(60), || {
        !editor.get_solve_running()
    });
}

/// Solve and Save take the typed angle, or stop and say why.
fn an_action_applies_typed_text_first_and_stops_at_a_bad_one(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    wait_for_solve(ctx, &ui);

    let typed = focus_angle_field(ctx.app) && type_into(ctx, ANGLE_FIELD, "42.5");
    editor.invoke_solve();
    wait_for_solve(ctx, &ui);
    ctx.expect(
        typed && holds_angle(0, 42.5) && editor.get_can_undo(),
        "solve-takes-typed-angle",
        format!("typed {typed}, tier 1 at {:?}", design_angle(0)),
    );

    let typed = type_into(ctx, ANGLE_FIELD, "95");
    let mark = harness_support::message_mark();
    editor.invoke_save_native();
    pump(300);
    ctx.expect_message(mark, "error", "Angle 95.00\u{b0} exceeds 90");
    ctx.expect(
        typed
            && editor.get_is_dirty()
            && holds_angle(0, 42.5)
            && driving::field_text(ctx.app, ANGLE_FIELD).as_deref() == Some("95"),
        "save-stops-at-bad-text",
        format!("the field reads {:?}", driving::field_text(ctx.app, ANGLE_FIELD)),
    );
    editor.invoke_unsaved_dialog_discard();
    pump(300);
    let saved = editor
        .get_tiers()
        .row_data(0)
        .map(|row| row.angle_full.to_string());
    ctx.expect(
        driving::field_text(ctx.app, ANGLE_FIELD) == saved,
        "discard-restores-the-angle",
        format!(
            "the field reads {:?}, the design {saved:?}",
            driving::field_text(ctx.app, ANGLE_FIELD)
        ),
    );

    let Some(index) = free_tier(&ui) else {
        ctx.expect(false, "free-tier", "the template has no free flat tier");
        return;
    };
    if !ctx.expect(
        open_inline_editor(ctx, &ui, index),
        "inline-editor-opens",
        "the angle cell did not open its editor",
    ) {
        return;
    }
    driving::stroke(ui.window(), "4");
    driving::stroke(ui.window(), "1");
    editor.invoke_solve();
    wait_for_solve(ctx, &ui);
    ctx.expect(
        holds_angle(index, 41.0),
        "solve-takes-the-cell",
        format!("tier {} at {:?}", index + 1, design_angle(index)),
    );
    ctx.check_health("typed text before an action");
}

/// A tab change settles; the autosave timer does not. (A row that scrolls away keeps its text:
/// the large tier table scenario.)
fn typed_text_is_applied_when_its_field_goes_away_but_not_by_the_autosave(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    wait_for_solve(ctx, &ui);
    let panel = ui.global::<ParametersModel>();
    let typed = focus_angle_field(ctx.app) && type_into(ctx, ANGLE_FIELD, "42.5");
    panel.invoke_show_panel(1);
    pump(600);
    ctx.expect(
        typed && holds_angle(0, 42.5),
        "tab-change-settles",
        format!("typed {typed}, tier 1 at {:?}", design_angle(0)),
    );

    panel.invoke_show_panel(0);
    pump(400);
    let typed = focus_angle_field(ctx.app) && type_into(ctx, ANGLE_FIELD, "4");
    // Past the two minutes of the autosave timer.
    pump(121_000);
    ctx.expect(
        typed
            && holds_angle(0, 42.5)
            && driving::field_text(ctx.app, ANGLE_FIELD).as_deref() == Some("4"),
        "autosave-leaves-typed-text",
        format!(
            "tier 1 at {:?}, the field reads {:?}",
            design_angle(0),
            driving::field_text(ctx.app, ANGLE_FIELD)
        ),
    );
    ctx.check_health("typed text and removed fields");
}

/// Leaves an actual edited draft in the Preform tab without pressing Apply Preform.
fn fill_preform(ctx: &mut Ctx<'_>, ui: &MainWindow, value: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    ui.global::<ParametersModel>().invoke_show_panel(0);
    raise_inspector(ctx.app);
    editor.set_inspector_tab(1);
    pump(400);
    let half_width = text_field("Half-Width (Model Units, Girdle Half-Width = 1)");
    if !type_into(ctx, half_width, value) {
        return false;
    }
    ctx.wait_for("the Preform has unapplied sizes", Duration::from_secs(10), || {
        editor.get_preform_edit_pending()
    }) && ctx.expect(
        ctx.app.main_view().has("Apply Preform, changes not applied yet"),
        "preform-draft-visible",
        "the Preform does not show its unapplied sizes",
    )
}

fn check_preform_question(ctx: &mut Ctx<'_>, ui: &MainWindow, dirty: bool, sentence: &str) {
    let editor = ui.global::<EditorModel>();
    let save = Control::named("Save")
        .role(AccessibleRole::Button)
        .inside_component("ConfirmActionDialog");
    let design = harness_support::editor_design_dump();
    if !ctx.expect(
        design.is_some() && editor.get_is_dirty() == dirty && editor.get_preform_edit_pending(),
        "form-question-fixture",
        format!("the Preform must be unapplied over a document with dirty={dirty}"),
    ) {
        return;
    }
    editor.invoke_open_native();
    pump(300);
    let save_offered = !save.find_all(&ctx.app.main_view()).is_empty();
    ctx.expect(
        editor.get_unsaved_dialog_open()
            && editor.get_unsaved_dialog_message() == sentence
            && editor.get_unsaved_dialog_can_save() == dirty
            && save_offered == dirty,
        "form-question-without-save",
        format!(
            "open {}, Save offered {save_offered}, message {:?}; expected dirty={dirty} with {sentence:?}",
            editor.get_unsaved_dialog_open(),
            editor.get_unsaved_dialog_message()
        ),
    );
    editor.invoke_unsaved_dialog_cancel();
    ctx.wait_for("Cancel retains the document and its Preform draft", Duration::from_secs(10), || {
        !editor.get_unsaved_dialog_open()
            && editor.get_is_dirty() == dirty
            && editor.get_preform_edit_pending()
            && harness_support::editor_design_dump() == design
    });
}

/// Only a document that already has an unsaved design edit offers Save with its Preform question.
fn a_filled_form_is_asked_about_without_a_save(ctx: &mut Ctx<'_>) {
    const FORM: &str = "The Preform tab holds sizes that were not applied.";
    const DIRTY: &str = "Opening a file will discard the current design's unsaved changes. The Preform tab holds sizes that were not applied.";
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First)
        || save_as(ctx, "pending-preform.psdd").is_none()
    {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !fill_preform(ctx, &ui, "1.65") {
        return;
    }
    check_preform_question(ctx, &ui, false, FORM);
    if !ctx.expect(nudge_first_tier(&ui), "preform-dirty-control", "the tier nudge did not edit the saved design")
        || !fill_preform(ctx, &ui, "1.75")
    {
        return;
    }
    check_preform_question(ctx, &ui, true, DIRTY);
    ctx.check_health("clean and dirty questions about a Preform");
}

/// An angle that is typed and not entered is part of the design Optimize searches.
fn an_effect_that_still_waits_is_part_of_the_optimized_design(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the template is solved", Duration::from_secs(30), || {
        !editor.get_solve_running()
    });
    if !type_into(ctx, ANGLE_FIELD, "41.5") {
        return;
    }
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    let started = editor.get_optimize_running();
    editor.invoke_optimize_cancel();
    ctx.wait_for("Optimize ends", Duration::from_secs(120), || {
        !editor.get_optimize_running()
    });
    let angle = harness_support::editor_design().map(|design| design.tiers[0].angle_deg);
    ctx.expect(
        started
            && angle.is_some_and(|angle| (angle.abs() - 41.5).abs() < 1e-6)
            && !ui.global::<OptimizeModel>().get_results_stale(),
        "typed-angle-optimized",
        format!("started {started}, tier 1 at {angle:?}"),
    );
    ctx.check_health("Optimize with a typed angle");
}
