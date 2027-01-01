//! A note and a cheater offset that are typed and not entered belong to their tier: another
//! tier's click and Save take them.

use std::time::Duration;

use pleochroma_cut::{EditorModel, harness_support};
use slint::ComponentHandle;

use super::{
    super::{
        Scenario,
        editor::{Card, template_design},
        existing_install,
        design_helpers::{advanced_mode, click_tier_row, open_tier_form, text_field, type_into},
    },
    focus_field, wait_for_solve,
};
use crate::support::{Ctx, app::pump};

const NOTE_FIELD: &str = "Note for This Tier";
const OFFSET_FIELD: &str = "Cheater Offset in Degrees";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_note_and_an_offset_survive_a_click_on_another_tier",
            seed: existing_install,
            run: a_note_and_an_offset_survive_a_click_on_another_tier,
        },
        Scenario {
            name: "an_offset_typed_before_save_is_in_the_file",
            seed: existing_install,
            run: an_offset_typed_before_save_is_in_the_file,
        },
    ]
}

/// The note and the offset the live design holds for tier `tier`.
fn annotations(tier: usize) -> (Option<String>, Option<f64>) {
    harness_support::editor_design().map_or((None, None), |design| {
        (
            design.tier_note(tier).map(str::to_owned),
            design.cheater_offset_deg(tier),
        )
    })
}

/// A note and an offset typed for tier 1 land on tier 1 when tier 2 is picked.
fn a_note_and_an_offset_survive_a_click_on_another_tier(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    advanced_mode(&ui);
    pump(300);
    wait_for_solve(ctx, &ui);
    let editor = ui.global::<EditorModel>();

    let typed =
        focus_field(ctx.app, NOTE_FIELD) && type_into(ctx, text_field(NOTE_FIELD), "check meet here");
    let clicked = click_tier_row(ctx.app, 2);
    let first = annotations(0).0;
    let second = annotations(1).0;
    ctx.expect(
        typed && clicked && first.as_deref() == Some("check meet here") && second.is_none(),
        "note-follows-its-tier",
        format!("typed {typed}, clicked {clicked}, tier 1 {first:?}, tier 2 {second:?}"),
    );
    ctx.expect(editor.get_is_dirty(), "note-is-an-edit", "the design is clean");
    editor.invoke_undo();
    pump(400);
    ctx.expect(
        annotations(0).0.is_none(),
        "one-undo-removes-the-note",
        format!("after one Undo tier 1 holds {:?}", annotations(0).0),
    );

    let clicked = click_tier_row(ctx.app, 1);
    let typed = focus_field(ctx.app, OFFSET_FIELD) && type_into(ctx, text_field(OFFSET_FIELD), "0.5");
    let left = click_tier_row(ctx.app, 2);
    let (first, second) = (annotations(0).1, annotations(1).1);
    ctx.expect(
        clicked && typed && left && first == Some(0.5) && second.is_none(),
        "offset-follows-its-tier",
        format!("typed {typed}, tier 1 {first:?}, tier 2 {second:?}"),
    );
    ctx.check_health("a typed note and offset and another tier");
}

/// Save takes a typed offset into the file, or stops at text it cannot read.
fn an_offset_typed_before_save_is_in_the_file(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    advanced_mode(&ui);
    pump(300);
    wait_for_solve(ctx, &ui);
    let editor = ui.global::<EditorModel>();
    let path = ctx.scratch_file("offset_before_save.psdd");

    harness_support::queue_picker_path(path.clone());
    let typed = focus_field(ctx.app, OFFSET_FIELD) && type_into(ctx, text_field(OFFSET_FIELD), "abc");
    let mark = harness_support::message_mark();
    editor.invoke_save_native();
    pump(500);
    ctx.expect_message(mark, "error", "Cheater offset 'abc' is not a number.");
    ctx.expect(
        typed && !path.exists(),
        "bad-offset-writes-nothing",
        format!("typed {typed}, the file exists: {}", path.exists()),
    );
    harness_support::clear_picker_answers();

    harness_support::queue_picker_path(path.clone());
    let typed = focus_field(ctx.app, OFFSET_FIELD) && type_into(ctx, text_field(OFFSET_FIELD), "0.5");
    editor.invoke_save_native();
    let wanted = path.display().to_string();
    let saved = ctx.wait_for("the design is saved", Duration::from_secs(15), || {
        editor.get_last_saved_path().as_str() == wanted
    });
    pump(300);
    ctx.expect(
        typed && saved && annotations(0).1 == Some(0.5),
        "offset-is-saved",
        format!("typed {typed}, saved {saved}, tier 1 {:?}", annotations(0).1),
    );

    let replaced = template_design(ctx, Card::Last);
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    pump(150);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    let reopened = ctx.wait_for(
        "the saved design opens with its offset",
        Duration::from_secs(15),
        || annotations(0).1 == Some(0.5),
    );
    ctx.expect(
        replaced && reopened,
        "offset-is-in-the-file",
        format!("replaced {replaced}, reopened {reopened}"),
    );
    ctx.check_health("an offset typed before Save");
}
