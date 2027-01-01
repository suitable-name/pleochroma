//! Scenario: Generate steps with and without "Keep Linked", and Remove Relation.
//! The desktop says what the editor says (`GeneratedSeries::message`,
//! `relation_removed_text`) and shows the editor's row values: the Angle field's seed and the
//! relation note of a driven tier, and a relation typed into the Angle field.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design, tier_count},
    existing_install,
    raw_text_dialog::with_moved_first_angle,
    design_helpers::{ANGLE_FIELD, TALL_INSPECTOR, click_tier_row},
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving,
    effects::Credit,
};
use pleochroma_cut::{
    ConcaveFormData, EditorModel, MainWindow, RawTextModel, RelationModel, SettingsModel,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "step_ladder_relations",
            seed: existing_install,
            run: ladder_relations,
        },
        Scenario {
            name: "a_waiting_edit_is_in_the_text_and_survives_remove_relation",
            seed: existing_install,
            run: waiting_edits_are_applied_first,
        },
        Scenario {
            name: "the_steps_panel_answers_generate_and_mirror",
            seed: existing_install,
            run: panel_answers,
        },
        Scenario {
            name: "mirroring_names_the_meets_it_dropped",
            seed: existing_install,
            run: mirroring_names_the_meets_it_dropped,
        },
    ]
}

/// The field of the Steps panel read as `label`, filled with `text`.
fn fill(app: &HarnessApp, label: &str, text: &str) -> bool {
    let field = app.main_view().elements().into_iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::TextInput)
            && element
                .accessible_label()
                .is_some_and(|read| read.as_str() == label)
    });
    field.is_some_and(|field| {
        field.invoke_accessible_default_action();
        field.set_accessible_value(text);
        pump(150);
        true
    })
}

/// Whether the Mirror button is on, and what it reads after its name.
fn mirror_button(app: &HarnessApp) -> Option<(Option<bool>, String)> {
    app.main_view()
        .elements()
        .into_iter()
        .find(|element| {
            element.accessible_role() == Some(AccessibleRole::Button)
                && element
                    .accessible_label()
                    .is_some_and(|read| read.as_str() == "Mirror")
        })
        .map(|button| {
            let said = button.accessible_description().map(|text| text.to_string());
            (button.accessible_enabled(), said.unwrap_or_default())
        })
}

/// The wired panel: Generate without a count says so and Enter with one builds the ladder;
/// Mirror is off on a concave tier with its reason and on again on a crown tier.
fn panel_answers(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1920, 3200);
    pump(200);
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    let steps = driving::pointer_press(ctx.app, Control::named("Steps / Mirror"));
    pump(300);
    let shown = ctx.app.main_view().has("Generate");
    let steps = steps.map(|credit| credit.judge(shown));
    if !ctx.expect(
        shown && steps.is_ok(),
        "steps-open",
        format!("the Steps / Mirror panel did not open: {steps:?}"),
    ) {
        return;
    }
    generate_from_the_panel(ctx, &ui);
    mirror_from_the_panel(ctx, &ui);
    ctx.check_health("the Steps / Mirror panel");
}

fn generate_from_the_panel(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let filled = [
        ("Start Angle in Degrees", "30"),
        ("Step in Degrees", "4"),
        ("Index Positions", "0:12:96"),
    ]
    .into_iter()
    .all(|(label, text)| fill(ctx.app, label, text));
    ctx.expect(filled, "steps-fields", "a field of the panel was not found");
    let before = tier_count(ui);
    let mark = harness_support::message_mark();
    let generate = driving::pointer_press(ctx.app, Control::named("Generate"));
    pump(400);
    let unchanged = tier_count(ui) == before;
    ctx.expect(
        unchanged,
        "steps-no-count",
        format!("{} tiers, {before} before", tier_count(ui)),
    );
    let told = ctx.expect_message(mark, "error", "");
    let generate = generate.map(|credit| credit.judge(told && unchanged));
    ctx.expect(
        generate.is_ok(),
        "steps-no-count",
        format!("Generate could not be pressed: {generate:?}"),
    );
    if !fill(ctx.app, "Number of Tiers", "3") {
        return;
    }
    driving::stroke(ui.window(), Key::Return);
    pump(400);
    ctx.expect(
        tier_count(ui) == before + 3,
        "steps-enter",
        format!("{} tiers after Enter, {before} before", tier_count(ui)),
    );
}

fn mirror_from_the_panel(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    const SENTENCE: &str = "Only a flat tier can be mirrored to the other block.";
    let editor = ui.global::<EditorModel>();
    let before = editor.get_tiers().row_count();
    editor.invoke_save_concave_tier(
        -1,
        ConcaveFormData {
            name: "Harness".into(),
            angle_deg: "-40".into(),
            indices: "0, 24, 48, 72".into(),
            tool: "CYL".into(),
            diameter_ratio: "0.25".into(),
            ..Default::default()
        },
    );
    if !ctx.wait_for("the concave tier is added", Duration::from_secs(8), || {
        editor.get_tiers().row_count() > before
    }) {
        return;
    }
    let crown = editor
        .get_tiers()
        .iter()
        .position(|row| row.block == "Crown" && row.kind == 0);
    let Some(crown) = crown else {
        return;
    };
    for (row, on) in [(before, false), (crown, true)] {
        if !ctx.expect(
            click_tier_row(ctx.app, row + 1),
            "mirror-row",
            "the tier row was not found",
        ) {
            return;
        }
        pump(400);
        let button = mirror_button(ctx.app);
        let right = button.as_ref().is_some_and(|(enabled, said)| {
            *enabled == Some(on) && (on || said == SENTENCE)
        });
        ctx.expect(
            right,
            "mirror-state",
            format!("on row {row} the button reads {button:?}"),
        );
    }
}

/// The crown main meets "Star", which has no counterpart on the pavilion: mirroring it warns
/// and names the meet; mirroring a tier without named meets is an info.
fn mirroring_names_the_meets_it_dropped(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1920, 3200);
    pump(200);
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    let tiers = editor.get_tiers();
    let named = |name: &str| tiers.iter().find(|row| row.name.as_str() == name);
    let (Some(main), Some(star)) = (named("Crown Main"), named("Star")) else {
        ctx.expect(false, "mirror-meets-rows", "the template lacks Crown Main or Star");
        return;
    };
    editor.invoke_save_tier(
        main.index,
        main.angle_full.clone(),
        1,
        "Star".into(),
        main.name.clone(),
        main.indices_full.clone(),
    );
    pump(400);
    let mark = harness_support::message_mark();
    editor.invoke_mirror_tier_to_other_block(main.index, "'".into());
    pump(400);
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.iter().any(|message| {
            message.kind == "warning" && message.text.contains("Dropped unmatched meets (Star).")
        }),
        "mirror-lost-meet",
        format!("the messages read {said:?}"),
    );
    ctx.expect_message(mark, "warning", "");
    let mark = harness_support::message_mark();
    editor.invoke_mirror_tier_to_other_block(star.index, "'".into());
    pump(400);
    ctx.expect_message(mark, "info", "Mirrored as ");
    ctx.check_health("mirrored meets");
}

/// A Stone tab edit still waiting when Edit as Text opens, and a nudge still waiting when
/// Remove Relation runs: both are in the design before the action reads it.
fn waiting_edits_are_applied_first(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1920, 3200);
    pump(200);
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    waiting_stone_edit_is_in_the_text(ctx, &ui);
    waiting_nudge_survives_remove_relation(ctx, &ui);
    ctx.check_health("waiting edits");
}

fn waiting_stone_edit_is_in_the_text(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let dump = || harness_support::editor_design_dump().unwrap_or_default();
    let before = dump();
    let settings = ui.global::<SettingsModel>();
    settings.set_girdle_frosted(!settings.get_girdle_frosted());
    settings.invoke_stone_effects_edited();
    let raw = ui.global::<RawTextModel>();
    raw.invoke_open();
    ctx.expect(
        dump() != before,
        "waiting-stone-first",
        "Edit as Text opened before the waiting Stone tab edit was applied",
    );
    if !ctx.wait_for(
        "Edit as Text shows the text",
        Duration::from_secs(30),
        || raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty(),
    ) {
        return;
    }
    let Some((edited, _)) = with_moved_first_angle(&raw.get_text()) else {
        ctx.expect(false, "waiting-stone-grammar", "the text has no tier line");
        return;
    };
    pump(1000);
    raw.set_text(edited.as_str().into());
    raw.invoke_text_edited(edited.as_str().into());
    let applies = ctx.wait_for("the text can be applied", Duration::from_secs(8), || {
        raw.get_can_apply()
    });
    ctx.expect(
        applies,
        "waiting-stone-apply",
        format!("the check says {:?}", raw.get_status()),
    );
    raw.invoke_close();
}

fn waiting_nudge_survives_remove_relation(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    generate(ui, "30", 3, true);
    let (Some((driver, angle, ..)), Some((follower, ..))) = (row(ui, "Step1"), row(ui, "Step3"))
    else {
        ctx.expect(false, "waiting-nudge-ladder", "the linked ladder is missing");
        return;
    };
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>().invoke_nudge_angle(driver, 0.5);
    ui.global::<RelationModel>()
        .invoke_remove_relation(follower);
    pump(400);
    let nudged = row(ui, "Step1").is_some_and(|(_, now, ..)| now != angle);
    let freed = row(ui, "Step3").is_some_and(|(_, _, relation, _)| relation.is_empty());
    let said = harness_support::messages_since(mark);
    let stale = said
        .iter()
        .any(|message| message.text.contains("older design revision"));
    ctx.expect(
        nudged && freed && !stale,
        "waiting-nudge-kept",
        format!("nudged {nudged}, freed {freed}, the messages read {said:?}"),
    );
}

/// The row of the tier called `name`: its index, angle cell, relation and Angle field seed.
fn row(ui: &MainWindow, name: &str) -> Option<(i32, String, String, String)> {
    let tiers = ui.global::<EditorModel>().get_tiers();
    (0..tiers.row_count())
        .filter_map(|i| tiers.row_data(i).map(|row| (i, row)))
        .find(|(_, row)| row.name.as_str() == name)
        .and_then(|(i, row)| {
            Some((
                i32::try_from(i).ok()?,
                row.angle_deg.to_string(),
                row.relation_text.to_string(),
                row.relation_seed.to_string(),
            ))
        })
}

/// `count` steps from `start`, four degrees apart, on eight indices.
fn generate(ui: &MainWindow, start: &str, count: i32, linked: bool) {
    let (prefix, step, indices) = ("Step".into(), "4".into(), "0:12:96".into());
    if linked {
        ui.global::<RelationModel>()
            .invoke_generate_step_series_linked(
                prefix,
                start.into(),
                step,
                count.to_string().into(),
                indices,
                "".into(),
            );
    } else {
        ui.global::<EditorModel>().invoke_generate_step_series(
            prefix,
            start.into(),
            step,
            count.to_string().into(),
            indices,
            "".into(),
        );
    }
    pump(200);
}

/// The toast on screen reads `expected`.
fn says(ctx: &mut Ctx<'_>, ui: &MainWindow, expected: &str) {
    let said = ui.get_toast_message();
    ctx.expect(
        said.as_str() == expected,
        "ladder-toast",
        format!("the toast reads {said:?} instead of {expected:?}"),
    );
}

/// Whether an element of the main window reads `text` to a screen reader.
fn reads(app: &HarnessApp, text: &str) -> bool {
    app.main_view().elements().into_iter().any(|element| {
        element
            .accessible_label()
            .is_some_and(|label| label.as_str() == text)
    })
}

/// Unlinked, linked, one tier, a refused linked ladder and Remove Relation.
fn ladder_relations(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1920, 3200);
    pump(200);
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    unlinked_ladder(ctx, &ui);
    typed_relation(ctx, &ui);
    one_tier_and_a_refused_ladder(ctx, &ui);
    linked_ladder(ctx, &ui);
    ctx.check_health("step ladders");
}

/// Three plain steps: simple angles, no relation, no seed; then Undo.
fn unlinked_ladder(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let before = tier_count(ui);
    generate(ui, "30", 3, false);
    says(ctx, ui, "Generated 3 tiers.");
    for (name, angle) in [("Step1", "30.00"), ("Step2", "34.00"), ("Step3", "38.00")] {
        let found = row(ui, name).map(|(_, angle, relation, seed)| (angle, relation, seed));
        let plain = Some((angle.to_owned(), String::new(), String::new()));
        ctx.expect(
            found == plain,
            "ladder-unlinked-row",
            format!("{name}: {found:?}"),
        );
    }
    ui.global::<EditorModel>().invoke_undo();
    pump(200);
    ctx.expect(
        tier_count(ui) == before,
        "ladder-one-step",
        "Undo does not take the whole ladder back",
    );
}

/// Two free steps, then `=Step1 + 5` typed into the Angle field of "Step2" and entered: the
/// tier follows "Step1". A relation to itself is refused at the field. One Undo frees the
/// tier, a second takes the ladder back.
fn typed_relation(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let before = tier_count(ui);
    generate(ui, "30", 2, false);
    let Some((index, ..)) = row(ui, "Step2") else {
        ctx.expect(false, "typed-relation-ladder", "the ladder is missing");
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_collapsed(false);
    editor.set_inspector_tab(0);
    editor.set_inspector_height(TALL_INSPECTOR);
    editor.set_selected_tier_index(index);
    editor.invoke_selected_tier_changed(index);
    let loaded = wait_until(Duration::from_secs(8), || {
        driving::field_text(ctx.app, ANGLE_FIELD)
            .and_then(|text| text.parse::<f64>().ok())
            .is_some_and(|angle| (angle - 34.0).abs() < 1e-9)
    });
    if !ctx.expect(loaded, "typed-relation-form", "the form did not load Step2") {
        return;
    }
    follow_the_first_step(ctx, ui);
    refuse_a_relation_to_itself(ctx, ui);

    editor.invoke_undo();
    pump(200);
    let freed = row(ui, "Step2").map(|(_, angle, relation, _)| (angle, relation));
    ctx.expect(
        freed == Some(("34.00".to_owned(), String::new())),
        "typed-relation-one-step",
        format!("after one Undo Step2 is {freed:?}"),
    );
    editor.invoke_undo();
    pump(200);
    ctx.expect(
        tier_count(ui) == before,
        "typed-relation-ladder-undone",
        "the second Undo does not take the ladder back",
    );
    editor.set_selected_tier_index(-1);
    pump(200);
}

/// Types `text` into the Angle field and presses Return. The caller judges the credit of the
/// typing; `None` (a finding) when the field could not be used.
fn enter_angle(ctx: &mut Ctx<'_>, ui: &MainWindow, text: &str) -> Option<Credit> {
    let credit = match driving::type_into(ctx.app, ANGLE_FIELD, text) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "typed-relation-field", why);
            return None;
        }
    };
    if let Err(why) = driving::focus_field(ctx.app, ANGLE_FIELD) {
        credit.failed();
        ctx.expect(false, "typed-relation-focus", why);
        return None;
    }
    driving::stroke(ui.window(), Key::Return);
    Some(credit)
}

/// The typed relation: the row, the note of the form and its "Remove Relation" button.
fn follow_the_first_step(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    const NOTE: &str = "Follows a relation. The angle is now 35.00\u{b0}.";
    let Some(credit) = enter_angle(ctx, ui, "=Step1 + 5") else {
        return;
    };
    let followed = Some((
        "35.00".to_owned(),
        "Step1 + 5".to_owned(),
        "=Step1 + 5".to_owned(),
    ));
    let step2 = || row(ui, "Step2").map(|(_, angle, relation, seed)| (angle, relation, seed));
    ctx.wait_for("the row follows Step1", Duration::from_secs(5), || {
        step2() == followed
    });
    let button = Control::named("Remove Relation")
        .role(AccessibleRole::Button)
        .inside_component("TierFormTab");
    let shown = wait_until(Duration::from_secs(5), || {
        reads(ctx.app, NOTE)
            && button
                .find_all(&ctx.app.main_view())
                .iter()
                .any(|found| found.accessible_enabled() == Some(true))
    });
    let seen = step2() == followed && shown;
    ctx.expect(
        seen,
        "typed-relation-follows",
        format!("Step2 {:?}, note and button shown {shown}", step2()),
    );
    credit.judge(seen);
}

/// A tier cannot follow itself: the row stays and the form says why. The saved text is then
/// typed back, so no draft is left in the form.
fn refuse_a_relation_to_itself(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let mark = harness_support::message_mark();
    let Some(credit) = enter_angle(ctx, ui, "=Step2 + 1") else {
        return;
    };
    let refused = wait_until(Duration::from_secs(5), || {
        !editor.get_tier_form_error().is_empty()
    });
    let kept = row(ui, "Step2").is_some_and(|(_, _, relation, _)| relation == "Step1 + 5");
    ctx.expect(
        refused && kept,
        "typed-relation-itself",
        format!(
            "the form says {:?}, the relation was kept: {kept}",
            editor.get_tier_form_error()
        ),
    );
    credit.judge(refused && kept);
    ctx.expect_message(mark, "error", &editor.get_tier_form_error());
    match driving::type_into(ctx.app, ANGLE_FIELD, "=Step1 + 5") {
        Ok(credit) => credit.verified(),
        Err(why) => {
            ctx.expect(false, "typed-relation-put-back", why);
        }
    }
}

/// A ladder of one tier links nothing, and a linked rung at 90 degrees refuses the whole
/// ladder.
fn one_tier_and_a_refused_ladder(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let before = tier_count(ui);
    generate(ui, "30", 1, true);
    says(ctx, ui, "Generated 1 tier.");
    ui.global::<EditorModel>().invoke_undo();
    pump(200);
    let mark = harness_support::message_mark();
    generate(ui, "86", 2, true);
    ctx.expect(
        tier_count(ui) == before,
        "ladder-refused-whole",
        format!("the ladder left {} tiers of {before}", tier_count(ui)),
    );
    ctx.expect_message(mark, "error", "");
}

/// Three linked steps: the relations, the Angle field and note of a driven tier, and Remove
/// Relation, which keeps the angle and leaves the other rung linked.
fn linked_ladder(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    generate(ui, "30", 3, true);
    says(ctx, ui, "Generated 3 tiers, linked to the first.");
    let text = |name: &str| row(ui, name).map(|(_, _, relation, seed)| (relation, seed));
    let driven = |relation: &str| Some((relation.to_owned(), format!("={relation}")));
    ctx.expect(
        text("Step1") == Some((String::new(), String::new()))
            && text("Step2") == driven("Step1 + 4")
            && text("Step3") == driven("Step1 + 8"),
        "ladder-linked-rows",
        format!(
            "{:?} / {:?} / {:?}",
            text("Step1"),
            text("Step2"),
            text("Step3")
        ),
    );
    let Some((index, ..)) = row(ui, "Step2") else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_collapsed(false);
    editor.set_inspector_tab(0);
    editor.set_inspector_height(TALL_INSPECTOR);
    editor.set_selected_tier_index(index);
    editor.invoke_selected_tier_changed(index);
    let note = "Follows a relation. The angle is now 34.00\u{b0}.";
    let shown = wait_until(Duration::from_secs(8), || {
        driving::field_text(ctx.app, ANGLE_FIELD).as_deref() == Some("=Step1 + 4")
            && reads(ctx.app, note)
    });
    ctx.expect(
        shown,
        "ladder-tier-form",
        format!(
            "the Angle field reads {:?}",
            driving::field_text(ctx.app, ANGLE_FIELD)
        ),
    );
    ui.global::<RelationModel>().invoke_remove_relation(index);
    pump(200);
    says(
        ctx,
        ui,
        "Step2 no longer follows a relation. It keeps its angle.",
    );
    let freed = row(ui, "Step2").map(|(_, angle, relation, seed)| (angle, relation, seed));
    ctx.expect(
        freed == Some(("34.00".to_owned(), String::new(), String::new()))
            && text("Step3") == driven("Step1 + 8"),
        "ladder-removal",
        format!("Step2 {freed:?}, Step3 {:?}", text("Step3")),
    );
}
