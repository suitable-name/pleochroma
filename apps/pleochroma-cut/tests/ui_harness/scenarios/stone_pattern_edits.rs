//! Scenarios: the stone's own color pattern on an open design, and the material section's
//! callbacks. A typical Watermelon and the Crystal Axis through the table are one undo step
//! a Done of the stone's Color Pattern window that changes
//! nothing only closes, and Add Pattern called on a material that has a
//! pattern opens and writes nothing. Remove Pattern empties the
//! material section. The section's buttons and "Save to Material" are in `material_section`.

mod material_section;

use super::{
    Scenario,
    design_helpers::{raise_inspector, wait_until_solved},
    editor::{Card, expect_template_replacement, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{pump, wait_until},
    driving, library_designs,
};
use material_section::{
    a_job_view_keeps_the_pattern_at_the_designs_width, a_removed_pattern_leaves_the_section,
    add_pattern_refuses_a_stored_pattern, color_pattern_is_saved_to_its_material,
};
use pleochroma_cut::{
    ColorPatternModel, ColorPatternWindow, EditorModel, HistoryModel, LibraryModel, MainWindow,
    ParametersModel, SettingsModel, ViewportModel, Zoning,
    harness_routes::control::Control,
    harness_support::{self, DeliveryHold},
};
use pleochroma_cut_core::material::pattern::TemplateId;
use pleochroma_editor::{
    color_pattern::{stone::TYPICAL_STONE_CHANGED_HINT, text},
    guide::{InspectorTab, viewing_events as events},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long a step is waited for.
const STEP_BOUND: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "stone_pattern_is_one_step_and_an_unchanged_done_only_closes",
            seed: existing_install,
            run: stone_pattern_edits,
        },
        Scenario {
            name: "a_stored_pattern_is_told_in_the_main_window",
            seed: existing_install,
            run: a_stored_pattern_is_told,
        },
        Scenario {
            name: "done_stores_the_name_that_is_still_in_the_field",
            seed: existing_install,
            run: done_stores_the_typed_name,
        },
        Scenario {
            name: "the_pattern_window_follows_an_edit_and_says_when_its_stone_is_gone",
            seed: existing_install,
            run: the_window_follows,
        },
        Scenario {
            name: "the_window_says_what_the_pattern_is_for",
            seed: existing_install,
            run: the_window_says_what_it_is_for,
        },
        Scenario {
            name: "add_pattern_refuses_a_material_that_has_one",
            seed: existing_install,
            run: add_pattern_refuses_a_stored_pattern,
        },
        Scenario {
            name: "a_removed_pattern_is_gone_from_the_section_at_once",
            seed: existing_install,
            run: a_removed_pattern_leaves_the_section,
        },
        Scenario {
            name: "color_pattern_is_saved_to_its_material",
            seed: existing_install,
            run: color_pattern_is_saved_to_its_material,
        },
        Scenario {
            name: "the_zones_of_a_material_follow_the_stone_on_view",
            seed: existing_install,
            run: a_job_view_keeps_the_pattern_at_the_designs_width,
        },
        Scenario {
            name: "the_zoning_card_follows_undo_from_one_pattern_to_another",
            seed: existing_install,
            run: the_zoning_card_follows_undo,
        },
        Scenario {
            name: "one_action_presents_the_card_once",
            seed: existing_install,
            run: one_action_presents_the_card_once,
        },
        Scenario {
            name: "a_parked_answer_ends_with_its_design",
            seed: existing_install,
            run: a_parked_answer_ends_with_its_design,
        },
    ]
}

/// A template design made of sapphire, solved.
fn sapphire_design(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let taken = ui
        .global::<EditorModel>()
        .invoke_apply_named_material("Sapphire".into(), 0.0)
        == 0;
    ctx.expect(taken, "fixtures", "the design did not take Sapphire");
    if !wait_until_solved(ctx) {
        return None;
    }
    Some(ui)
}

/// The strip of zone colors on the Material chip.
fn swatches(ui: &MainWindow) -> Vec<slint::Color> {
    ui.global::<ViewportModel>()
        .get_render_color_zone_swatches()
        .iter()
        .collect()
}

/// Waits until the card marks the typical pattern `index`.
fn marks(ctx: &mut Ctx<'_>, ui: &MainWindow, index: i32) -> bool {
    let zoning = ui.global::<Zoning>();
    ctx.wait_for(
        &format!("the card marks pattern {index} of the design"),
        STEP_BOUND,
        || !zoning.get_typical_pattern_busy() && zoning.get_typical_pattern_index() == index,
    )
}

/// Opens the stone's Color Pattern window and adds a layer, waiting for its colors.
fn open_with_a_new_layer(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<ColorPatternWindow> {
    ui.global::<Zoning>().invoke_edit_stone_pattern();
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    let window = harness_support::color_pattern_window().filter(|_| opened);
    ctx.expect(
        window.is_some(),
        "pattern-opens",
        "the stone's Color Pattern window did not open",
    );
    let window = window?;
    let model = window.global::<ColorPatternModel>();
    model.invoke_add_zone(1);
    ctx.wait_for("the colors of the layer are solved", STEP_BOUND, || {
        !model.get_solving_colors() && model.get_save_refusal().is_empty()
    })
    .then_some(window)
}

/// Whether `window`'s log holds `text` since `mark`.
fn told_in(mark: usize, window: &str, text: &str) -> bool {
    harness_support::messages_since(mark)
        .iter()
        .any(|message| message.window == window && message.text == text)
}

/// Done after a change: the sentence stands in the main window, which stays.
fn a_stored_pattern_is_told(ctx: &mut Ctx<'_>) {
    let Some(ui) = sapphire_design(ctx) else {
        return;
    };
    let Some(window) = open_with_a_new_layer(ctx, &ui) else {
        return;
    };
    let mark = harness_support::message_mark();
    window.global::<ColorPatternModel>().invoke_save();
    pump(800);
    ctx.expect(
        told_in(mark, "MainWindow", "Saved the color pattern to this stone."),
        "stored-told",
        "the main window was not told of the store",
    );
    ctx.check_health("a stored stone pattern");
}

/// Done with a layer name still in its field stores that name.
fn done_stores_the_typed_name(ctx: &mut Ctx<'_>) {
    let Some(ui) = sapphire_design(ctx) else {
        return;
    };
    let Some(window) = open_with_a_new_layer(ctx, &ui) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    let Some(id) = model.get_zone_rows().row_data(0).map(|row| row.id) else {
        return;
    };
    model.invoke_start_rename(id);
    pump(300);
    pleochroma_cut_ui_units::type_text(&window, "Rim");
    pump(100);
    let done = Control::named("Done").in_window(SecondaryWindow::ColorPattern);
    let credit = match driving::press(ctx.app, done) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "pattern-done", why);
            return;
        }
    };
    let closed = ctx.wait_for("the stored pattern closes its window", STEP_BOUND, || {
        !harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    credit.judge(closed);
    if !closed {
        return;
    }
    if !wait_until_solved(ctx) {
        return;
    }
    ui.global::<Zoning>().invoke_edit_stone_pattern();
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        ctx.expect(false, "pattern-opens", "the window did not open again");
        return;
    };
    pump(500);
    let stored = window
        .global::<ColorPatternModel>()
        .get_zone_rows()
        .row_data(0)
        .map(|row| row.name.to_string());
    ctx.expect(
        stored.as_deref() == Some("Rim"),
        "pattern-done-stores-name",
        format!("the stored pattern calls its top layer {stored:?}"),
    );
    window.global::<ColorPatternModel>().invoke_cancel();
    pump(300);
    ctx.check_health("Done with a typed layer name");
}

/// An angle edit keeps the pattern; another material takes its stone away until Undo.
fn the_window_follows(ctx: &mut Ctx<'_>) {
    let Some(ui) = sapphire_design(ctx) else {
        return;
    };
    let Some(window) = open_with_a_new_layer(ctx, &ui) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    let editor = ui.global::<EditorModel>();
    editor.invoke_nudge_angle(0, 0.5);
    if !wait_until_solved(ctx) {
        return;
    }
    ctx.expect(
        model.get_target_lost().is_empty(),
        "angle-keeps-pattern",
        "an angle edit took the stone away",
    );
    editor.invoke_apply_named_material("Ruby".into(), 0.0);
    if !wait_until_solved(ctx) {
        return;
    }
    if !ctx.wait_for("the window says its stone is gone", STEP_BOUND, || {
        !model.get_target_lost().is_empty()
    }) {
        return;
    }
    if !keep_as_preset_offered(ctx, &model) {
        return;
    }
    editor.invoke_undo();
    if !wait_until_solved(ctx) {
        return;
    }
    if !ctx.wait_for("the stone is back", STEP_BOUND, || {
        model.get_target_lost().is_empty() && model.get_save_refusal().is_empty()
    }) {
        return;
    }
    model.invoke_save();
    pump(800);
    if !wait_until_solved(ctx) {
        return;
    }
    ctx.expect(
        !harness_support::is_window_open(SecondaryWindow::ColorPattern)
            && editor.get_design_material_is_zoned(),
        "followed-done",
        "Done did not store the pattern into the edited design",
    );
    ctx.check_health("a followed stone pattern");
}

fn keep_as_preset_offered(ctx: &mut Ctx<'_>, model: &ColorPatternModel<'_>) -> bool {
    let keep = Control::named("Keep as Preset...")
        .inside_component("PatternTargetLostBar")
        .in_window(SecondaryWindow::ColorPattern);
    let credit = match driving::press(ctx.app, keep) {
        Ok(credit) => credit.drives("ColorPatternModel.save_preset"),
        Err(why) => return ctx.expect(false, "lost-bar", why),
    };
    pump(200);
    let opened = ctx.expect(
        model.get_gallery_open()
            && model.get_preset_naming()
            && !model.get_save_refusal().is_empty(),
        "lost-bar",
        "Keep as Preset did not open the name field, or Done stayed on",
    );
    credit.judge(opened);
    model.invoke_preset_name_cancelled();
    model.invoke_close_gallery();
    pump(200);
    opened
        && ctx.expect(
            !model.get_gallery_open() && !model.get_preset_naming(),
            "lost-bar-back",
            "the preset name and gallery stayed open after cancellation",
        )
}

/// A library design: the line under the header says it is a preview, and Done says so too.
fn the_window_says_what_it_is_for(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for("the library is listed", STEP_BOUND, || {
        library.get_diagram_list().row_count() > 0
    }) {
        return;
    }
    let Some(row) = library.get_diagram_list().row_data(0) else {
        ctx.expect(false, "fixtures", "the library lists no design");
        return;
    };
    library.invoke_select_diagram(row.id);
    let zoning = ui.global::<Zoning>();
    if !ctx.wait_for("the row's stone can take a pattern", STEP_BOUND, || {
        library.get_detail_geometry_ready() && zoning.get_stone_pattern_enabled()
    }) {
        return;
    }
    let Some(window) = open_with_a_new_layer(ctx, &ui) else {
        return;
    };
    let model = window.global::<ColorPatternModel>();
    ctx.expect(
        model.get_session_note() == text::PREVIEW_ONLY_NOTE,
        "preview-note",
        format!("the line reads '{}'", model.get_session_note()),
    );
    let mark = harness_support::message_mark();
    let raised = harness_support::tutorial_events().len();
    model.invoke_save();
    pump(800);
    ctx.expect(
        told_in(mark, "MainWindow", text::SHOWN_ON_PREVIEW),
        "preview-not-saved",
        "Done on a preview did not say that nothing was saved",
    );
    ctx.expect(
        !harness_support::tutorial_events()[raised..]
            .iter()
            .any(|event| event == events::PATTERN_SAVED),
        "preview-event",
        "Done on a preview raised the event of a saved pattern",
    );
    ctx.check_health("a previewed stone pattern");
}

/// Shows the History steps before taking a position from their live model.
fn open_history(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    raise_inspector(ctx.app);
    let history = ui.global::<HistoryModel>();
    let editor = ui.global::<EditorModel>();
    let tab = Control::named("History")
        .role(uiprobe::AccessibleRole::Tab)
        .inside_component("EditorInspector");
    let credit = match driving::press(ctx.app, tab) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "zoning-history-tab", why),
    };
    let shown = ctx.wait_for("History lists its real steps", STEP_BOUND, || {
        editor.get_inspector_tab() == InspectorTab::History.index()
            && !editor.get_inspector_collapsed()
            && history.get_rows().row_count() > 0
            && history.get_current_position() >= 0
    });
    credit.judge(shown);
    shown
}

fn history_is_at(history: &HistoryModel<'_>, position: i32) -> bool {
    history.get_current_position() == position
        && history
            .get_rows()
            .iter()
            .any(|row| row.current && row.position == position)
}

fn applied_pattern(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    index: i32,
    step: i32,
    template: TemplateId,
    before: &[slint::Color],
) -> bool {
    let zoning = ui.global::<Zoning>();
    let history = ui.global::<HistoryModel>();
    if !marks(ctx, ui, index) {
        return false;
    }
    let ready = || {
        let colors = swatches(ui);
        history_is_at(&history, step)
            && zoning.get_stone_pattern_overridden()
            && !colors.is_empty()
            && colors != before
            && harness_support::editor_design().is_some_and(|design| {
                design
                    .material
                    .color_pattern_override
                    .and_then(|pattern| pattern.template)
                    == Some(template)
            })
    };
    let landed = wait_until(STEP_BOUND, ready);
    ctx.expect(landed, "distinct-zoning-patterns", format!(
        "pattern {template:?}, expected step {step}, live step {}, prior swatches {before:?}, shown {:?}",
        history.get_current_position(), swatches(ui),
    ))
}

/// The chip, the design and the exact strip of zone colors follow Undo, Redo and a History jump.
fn the_zoning_card_follows_undo(ctx: &mut Ctx<'_>) {
    let Some(ui) = sapphire_design(ctx) else {
        return;
    };
    if !open_history(ctx, &ui) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    let zoning = ui.global::<Zoning>();
    let history = ui.global::<HistoryModel>();
    let base = history.get_current_position();
    let plain = harness_support::editor_design();
    if !ctx.expect(
        plain.is_some() && zoning.get_typical_pattern_index() == -1 && swatches(&ui).is_empty(),
        "plain-zoning-fixture",
        "the initial sapphire has a zoning pattern or no open design",
    ) {
        return;
    }

    zoning.invoke_apply_typical_pattern(0);
    if !applied_pattern(ctx, &ui, 0, base + 1, TemplateId::HexagonalBanding, &[]) {
        return;
    }
    let first = swatches(&ui);
    let pattern_a = harness_support::editor_design();
    let first_step = history.get_current_position();
    zoning.invoke_apply_typical_pattern(1);
    if !applied_pattern(ctx, &ui, 1, first_step + 1, TemplateId::PartiColor, &first) {
        return;
    }
    let second = swatches(&ui);
    let pattern_b = harness_support::editor_design();
    let second_step = history.get_current_position();
    ctx.expect(
        !first.is_empty()
            && !second.is_empty()
            && first != second
            && pattern_a.is_some()
            && pattern_b.is_some()
            && pattern_a != plain
            && pattern_b != plain
            && pattern_a != pattern_b
            && first_step == base + 1
            && second_step == first_step + 1,
        "distinct-zoning-patterns",
        "the two patterns did not produce distinct identities, swatches and history steps",
    );

    editor.invoke_undo();
    if !marks(ctx, &ui, 0) {
        return;
    }
    ctx.wait_for(
        "Undo restores the first design pattern, exact swatches and history row",
        STEP_BOUND,
        || {
            swatches(&ui) == first
                && harness_support::editor_design() == pattern_a
                && history_is_at(&history, first_step)
        },
    );
    editor.invoke_redo();
    if !marks(ctx, &ui, 1) {
        return;
    }
    ctx.wait_for(
        "Redo restores the second design pattern, exact swatches and history row",
        STEP_BOUND,
        || {
            swatches(&ui) == second
                && harness_support::editor_design() == pattern_b
                && history_is_at(&history, second_step)
        },
    );
    history.invoke_jump(base);
    if !marks(ctx, &ui, -1) {
        return;
    }
    ctx.wait_for(
        "the History jump restores the plain sapphire with no pattern",
        STEP_BOUND,
        || {
            !zoning.get_stone_pattern_overridden()
                && swatches(&ui).is_empty()
                && harness_support::editor_design() == plain
                && history_is_at(&history, base)
        },
    );
    ctx.check_health("the zoning card along the history");
}

/// One typical pattern on a zoned design presents the card once.
fn one_action_presents_the_card_once(ctx: &mut Ctx<'_>) {
    let Some(ui) = sapphire_design(ctx) else {
        return;
    };
    let zoning = ui.global::<Zoning>();
    zoning.invoke_apply_typical_pattern(0);
    if !marks(ctx, &ui, 0) {
        return;
    }
    if !wait_until_solved(ctx) {
        return;
    }
    let before = harness_support::stone_card_refreshes();
    zoning.invoke_apply_typical_pattern(1);
    if !marks(ctx, &ui, 1) {
        return;
    }
    if !wait_until_solved(ctx) {
        return;
    }
    let presented = harness_support::stone_card_refreshes() - before;
    ctx.expect(
        presented == 1,
        "card-presented-once",
        format!("the card was presented {presented} times"),
    );
    ctx.check_health("one presentation of the zoning card");
}

/// Presses the chip and waits until its matched colors are held at the gate.
fn park(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<DeliveryHold> {
    let hold = harness_support::STONE_ZONING_LANDINGS.hold_next();
    ui.global::<Zoning>().invoke_apply_typical_pattern(0);
    ctx.wait_for("the matched colors wait at the gate", STEP_BOUND, || {
        hold.parked() == 1
    })
    .then_some(hold)
}

/// Lets the held answer land and waits for it.
fn release(ctx: &mut Ctx<'_>, hold: &DeliveryHold) -> bool {
    hold.release();
    let landed = ctx.wait_for("the held answer lands", STEP_BOUND, || {
        !hold.kept().is_empty()
    });
    pump(400);
    landed
}

/// Creates another design from a template, discarding the open one.
fn open_another_design(ctx: &mut Ctx<'_>) -> bool {
    let before = harness_support::design_revision();
    if !expect_template_replacement(ctx, Card::First, "template-design") {
        return false;
    }
    ctx.wait_for("another design is open", STEP_BOUND, || {
        harness_support::design_revision().map(|(epoch, _)| epoch) != before.map(|(epoch, _)| epoch)
    })
}

/// The real matching thread and three ends: another design, another material, another library
/// row.
fn a_parked_answer_ends_with_its_design(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(ui) = sapphire_design(ctx) else {
        return;
    };
    if ends_with_another_design(ctx, &ui)
        && ends_with_another_material(ctx, &ui)
        && ends_with_another_row(ctx, &ui)
    {
        ctx.check_health("a parked typical zoning");
    }
}

fn ends_with_another_design(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let Some(hold) = park(ctx, ui) else {
        return false;
    };
    if !open_another_design(ctx) {
        return false;
    }
    ctx.expect(
        !ui.global::<Zoning>().get_typical_pattern_busy(),
        "busy-after-another-design",
        "the chips stay busy on the new design",
    );
    let mark = harness_support::message_mark();
    if !release(ctx, &hold) {
        return false;
    }
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.iter().all(|message| message.window != "MainWindow"),
        "another-design-silent",
        format!("a message came: {said:?}"),
    )
}

fn ends_with_another_material(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let taken = editor.invoke_apply_named_material("Sapphire".into(), 0.0) == 0;
    ctx.expect(taken, "fixtures", "the new design did not take Sapphire");
    if !wait_until_solved(ctx) {
        return false;
    }
    let Some(hold) = park(ctx, ui) else {
        return false;
    };
    editor.invoke_apply_named_material("Ruby".into(), 0.0);
    if !wait_until_solved(ctx) {
        return false;
    }
    let mark = harness_support::message_mark();
    if !release(ctx, &hold) {
        return false;
    }
    ctx.expect_message(mark, "warning", TYPICAL_STONE_CHANGED_HINT)
}

fn ends_with_another_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    ui.global::<EditorModel>()
        .invoke_apply_named_material("Sapphire".into(), 0.0);
    if !wait_until_solved(ctx) {
        return false;
    }
    let zoning = ui.global::<Zoning>();
    let library = ui.global::<LibraryModel>();
    let Some(row) = library.get_diagram_list().row_data(0) else {
        return ctx.expect(false, "fixtures", "the library lists no design");
    };
    let Some(hold) = park(ctx, ui) else {
        return false;
    };
    library.invoke_select_diagram(row.id);
    let viewport = ui.global::<ViewportModel>();
    if !ctx.wait_for("the library row is on view", STEP_BOUND, || {
        !viewport.get_shows_editor_design()
    }) {
        return false;
    }
    let mark = harness_support::message_mark();
    if !release(ctx, &hold) {
        return false;
    }
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.iter().all(|message| message.window != "MainWindow")
            && !zoning.get_typical_pattern_busy(),
        "other-row-silent",
        format!("a message came or the chips stay busy: {said:?}"),
    )
}

/// The Watermelon of a tourmaline, waited for and its axis commit given time to land.
fn apply_watermelon(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    ui.global::<Zoning>().invoke_apply_typical_pattern(0);
    let applied = ctx.wait_for("the Watermelon reaches the design", STEP_BOUND, || {
        editor.get_design_material_is_zoned()
    });
    pump(1500);
    applied
}

fn stone_pattern_edits(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    ui.global::<ParametersModel>().invoke_show_panel(1);
    pump(200);
    let editor = ui.global::<EditorModel>();
    let settings = ui.global::<SettingsModel>();
    let taken = editor.invoke_apply_named_material("Tourmaline".into(), 0.0) == 0;
    ctx.expect(taken, "fixtures", "the design did not take Tourmaline");
    if !wait_until_solved(ctx) {
        return;
    }
    let plain = !editor.get_design_material_is_zoned() && !settings.get_c_axis_override_enabled();
    ctx.expect(
        plain,
        "fixtures",
        "the tourmaline design starts with a pattern or a set axis",
    );

    if !apply_watermelon(ctx, &ui) {
        return;
    }
    ctx.expect(
        settings.get_c_axis_override_enabled(),
        "watermelon-axis",
        "the Watermelon did not set the Crystal Axis",
    );
    editor.invoke_undo();
    if !wait_until_solved(ctx) {
        return;
    }
    ctx.expect(
        !editor.get_design_material_is_zoned() && !settings.get_c_axis_override_enabled(),
        "watermelon-one-step",
        "one Undo did not take back both the Watermelon and its Crystal Axis",
    );

    if !apply_watermelon(ctx, &ui) {
        return;
    }
    if !wait_until_solved(ctx) {
        return;
    }
    ui.global::<Zoning>().invoke_edit_stone_pattern();
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        ctx.expect(
            false,
            "pattern-opens",
            "the stone's Color Pattern window did not open",
        );
        return;
    };
    pump(500);
    let mark = harness_support::message_mark();
    window.global::<ColorPatternModel>().invoke_save();
    pump(800);
    ctx.expect(
        !harness_support::is_window_open(SecondaryWindow::ColorPattern),
        "unchanged-done-closes",
        "an unchanged Done left the Color Pattern window open",
    );
    let said = harness_support::messages_since(mark);
    ctx.expect(
        !said
            .iter()
            .any(|message| message.text.contains("Saved the color pattern")),
        "unchanged-done-silent",
        format!("an unchanged Done reported a save: {said:?}"),
    );
    // No step was added: one Undo takes the Watermelon off.
    editor.invoke_undo();
    if !wait_until_solved(ctx) {
        return;
    }
    ctx.expect(
        !editor.get_design_material_is_zoned(),
        "unchanged-done-no-step",
        "an unchanged Done added an undo step",
    );
    ctx.check_health("the stone's color pattern");
}
