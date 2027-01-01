//! Scenarios: the Cheater Offset field commits through Enter and through leaving the field
//! and the multi-select bar's Offset moves ticked tiers only.
//!
//! Both routes run the real `TypedDrafts` store, `commit_tier_cheater` and `commit_tier_note`.
//! A refused offset keeps its draft and the design; a note runs no solve; an accepted offset is
//! one edit whose masts are solved again.

use super::{
    Scenario, editor::{Card, show_edit_tab, template_design},
    existing_install,
    meet_pick::prepare_tier,
    design_helpers::{click_tier_row, open_tier_form},
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving,
    effects::Credit,
};
use pleochroma_cut::{
    EditorModel, KeyboardHolder, MainWindow, TierTableModel, TypedDrafts,
    harness_effects::judges::refusal::RefusedOffset, harness_routes::control::Control,
    harness_support,
};
use pleochroma_cut_core::{Design, Edit, History};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The accessible label of the offset field.
const OFFSET_FIELD: &str = "Cheater Offset in Degrees";
/// The accessible label of the note field; focusing it leaves the offset field.
const NOTE_FIELD: &str = "Note for This Tier";
/// The offset the accepted commit types, in degrees.
const OFFSET_DEG: f64 = 1.5;
/// The offset field.
const OFFSET: Control<'static> = Control::named(OFFSET_FIELD).role(AccessibleRole::TextInput);
/// The note field.
const NOTE_BOX: Control<'static> = Control::named(NOTE_FIELD).role(AccessibleRole::TextInput);
/// Text the offset field refuses on Enter.
const REFUSED: &str = "abc";
/// Text the offset field refuses when it is left. It differs from [`REFUSED`] because a refusal
/// that Enter has shown is not repeated.
const REFUSED_ON_LEAVING: &str = "1.5x";
/// The note the finish-only commit types.
const NOTE: &str = "Hold this facet";
/// Mock time that lets the auto-solve debounce (150 ms) fire. A solve is counted when it starts,
/// so nothing has to be waited for.
const DEBOUNCE_MS: u64 = 500;
/// How long a background solve may take to land.
const SOLVE_TIMEOUT: Duration = Duration::from_secs(30);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "tier_offset_commit_routes_keep_refused_drafts",
            seed: existing_install,
            run: offset_commit_routes,
        },
        Scenario {
            name: "an_offset_turns_the_stone_while_auto_solve_is_off",
            seed: existing_install,
            run: an_offset_turns_the_stone_while_auto_solve_is_off,
        },
        Scenario {
            name: "offset_never_moves_an_unticked_tier_in_the_window",
            seed: existing_install,
            run: offset_never_moves_an_unticked_tier_in_the_window,
        },
        Scenario {
            name: "an_offset_that_moves_nothing_keeps_the_typed_text",
            seed: existing_install,
            run: an_offset_that_moves_nothing_keeps_the_typed_text,
        },
        Scenario {
            name: "typed_facets_and_rotations_are_exact_in_the_window",
            seed: existing_install,
            run: typed_facets_and_rotations_are_exact_in_the_window,
        },
        Scenario {
            name: "a_typed_number_reaches_the_design_bit_for_bit",
            seed: existing_install,
            run: a_typed_number_reaches_the_design_bit_for_bit,
        },
    ]
}

/// The multi-select bar's Offset box.
const BAR_OFFSET: Control<'static> =
    Control::named("Offset in Degrees").role(AccessibleRole::TextInput);
/// What the app says about a tier whose angle follows a relation.
const DRIVEN: &str = "This angle follows a relation. Edit it in the Tier form.";

/// A template design and the rows of the tiers called `names`.
fn template_rows(ctx: &mut Ctx<'_>, names: [&str; 2]) -> Option<[usize; 2]> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let design = harness_support::editor_design()?;
    let row = |name: &str| design.tiers.iter().position(|tier| tier.name == name);
    let rows = row(names[0]).zip(row(names[1])).map(<[_; 2]>::from);
    ctx.expect(
        rows.is_some(),
        "template-tiers-found",
        format!("no tiers {names:?}"),
    );
    rows
}

/// Two ticked tiers that follow a relation: Enter moves nothing, so the box keeps its text.
fn an_offset_that_moves_nothing_keeps_the_typed_text(ctx: &mut Ctx<'_>) {
    let Some(rows) = template_rows(ctx, ["Upper Girdle", "Lower Girdle"]) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    for (row, relation) in rows
        .into_iter()
        .zip(["=[Crown Main]+6.5", "=[Pavilion Main]+1.5"])
    {
        let row = i32::try_from(row).unwrap_or(-1);
        editor.invoke_inline_set_angle(row, relation.into());
        pump(200);
        editor.invoke_toggle_multi_select(row);
        pump(200);
    }
    let mark = harness_support::message_mark();
    let Some(credit) = type_in(ctx, BAR_OFFSET, "0.5", "offset-field") else {
        return;
    };
    driving::stroke(ui.window(), Key::Return);
    pump(300);
    let shown = driving::field_text(ctx.app, BAR_OFFSET);
    let said = harness_support::messages_since(mark);
    let kept = shown.as_deref() == Some("0.5") && said.iter().any(|message| message.text == DRIVEN);
    credit.judge(kept);
    ctx.expect(
        kept,
        "refused-bar-offset-keeps-its-text",
        format!("box {shown:?}, messages {said:?}"),
    );
}

/// Offset, + Add and Rotate hand the typed number to the design without narrowing it.
fn typed_facets_and_rotations_are_exact_in_the_window(ctx: &mut Ctx<'_>) {
    let Some([crown, pavilion]) = template_rows(ctx, ["Crown Main", "Pavilion Main"]) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let table = ui.global::<TierTableModel>();
    let row = i32::try_from(pavilion).unwrap_or(-1);
    editor.invoke_toggle_multi_select(i32::try_from(crown).unwrap_or(-1));
    editor.invoke_toggle_multi_select(row);
    pump(200);
    let offset = table.invoke_offset_selected("0.1".into());
    pump(300);
    let stored = harness_support::editor_design().map(|design| design.tiers[pavilion].angle_deg);
    ctx.expect(
        offset && stored.map(f64::to_bits) == Some((-(41.0_f64 + 0.1)).to_bits()),
        "typed-offset-is-exact",
        format!("accepted = {offset}, stored angle {stored:?}"),
    );

    let added = table.invoke_add_facet(row, "12.1".into());
    pump(300);
    let held = harness_support::editor_design().is_some_and(|design| {
        design.tiers[pavilion]
            .indices
            .iter()
            .any(|index| index.to_bits() == 12.1_f64.to_bits())
    });
    ctx.expect(
        added && held,
        "typed-facet-is-exact",
        format!("accepted = {added}, position held = {held}"),
    );

    for (direction, teeth) in [(1, 0.1), (-1, -0.1)] {
        let want = harness_support::editor_design().and_then(|mut copy| {
            let edit = copy.rotate_indices(pavilion, teeth).ok()?;
            copy.apply_edit(edit).ok()?;
            Some(copy.tiers[pavilion].indices.clone())
        });
        let rotated = table.invoke_rotate_tier(row, "0.1".into(), direction);
        pump(300);
        let got =
            harness_support::editor_design().map(|design| design.tiers[pavilion].indices.clone());
        let bits = |list: &Option<Vec<f64>>| {
            list.as_ref()
                .map(|list| list.iter().map(|index| index.to_bits()).collect::<Vec<_>>())
        };
        ctx.expect(
            rotated && want.is_some() && bits(&got) == bits(&want),
            "typed-rotation-is-exact",
            format!("accepted = {rotated}, indices {got:?}, expected {want:?}"),
        );
    }
}

/// "95.1" added in the "+ Add" box of one tier and entered in the Indices field of another is the
/// same number in both.
fn a_typed_number_reaches_the_design_bit_for_bit(ctx: &mut Ctx<'_>) {
    let Some([crown, pavilion]) = template_rows(ctx, ["Crown Main", "Pavilion Main"]) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let table = ui.global::<TierTableModel>();
    let added = table.invoke_add_facet(i32::try_from(pavilion).unwrap_or(-1), "95.1".into());
    pump(300);

    let row = i32::try_from(crown).unwrap_or(-1);
    editor.invoke_pick_tier(row);
    pump(200);
    if let Some(tier) = editor.get_tiers().row_data(crown) {
        let indices = format!("{}, 95.1", tier.indices_full);
        editor.invoke_save_tier(
            row,
            tier.angle_full,
            0,
            "".into(),
            tier.name,
            indices.into(),
        );
    }
    pump(300);

    let holds = |at: usize| {
        harness_support::editor_design().is_some_and(|design| {
            design.tiers[at]
                .indices
                .iter()
                .any(|index| index.to_bits() == 95.1_f64.to_bits())
        })
    };
    let (first, second) = (holds(pavilion), holds(crown));
    ctx.expect(
        added && first && second,
        "typed-number-is-the-same-in-both-fields",
        format!("accepted = {added}, + Add = {first}, Indices field = {second}"),
    );
}

/// The bar still shows an older count after all but one box was unticked: Offset moves nothing,
/// says why and takes the bar away. Fails when the cursor row is moved in its place.
fn offset_never_moves_an_unticked_tier_in_the_window(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.invoke_pick_tier(5);
    pump(200);
    editor.invoke_toggle_multi_select(1);
    let ticked: Vec<_> = editor
        .get_tiers()
        .iter()
        .enumerate()
        .filter_map(|(index, tier)| tier.multi_selected.then_some(index))
        .collect();
    if !ctx.expect(
        editor.get_selected_tier_index() == 5
            && editor.get_multi_selected_count() == 1
            && ticked == [1],
        "offset-stale-count-fixture",
        format!(
            "cursor {}, count {}, ticked rows {ticked:?}",
            editor.get_selected_tier_index(),
            editor.get_multi_selected_count(),
        ),
    ) {
        return;
    }
    editor.set_multi_selected_count(3);
    let before = harness_support::editor_tiers();
    let mark = harness_support::message_mark();
    let accepted = ui
        .global::<TierTableModel>()
        .invoke_offset_selected("0.5".into());
    pump(500);
    let unchanged = before.is_some() && harness_support::editor_tiers() == before;
    ctx.expect(
        !accepted && unchanged,
        "offset-without-a-group-moves-nothing",
        format!("accepted = {accepted}, tiers unchanged = {unchanged}"),
    );
    let said = harness_support::messages_since(mark);
    let count = editor.get_multi_selected_count();
    let why = "Tick two or more tiers first, then press Offset.";
    ctx.expect(
        said.iter().any(|message| message.kind == "info" && message.text == why) && count == 1,
        "offset-without-a-group-says-why",
        format!("messages {said:?}, bar count {count}"),
    );
}

/// The tier the journey edits and the masts its accepted offset must produce, measured here with
/// the core solver on a copy of the design.
struct Expected {
    tier: usize,
    masts: Vec<f64>,
}

/// The first tier whose offset moves at least one mast of `design`.
fn mast_moving_offset(design: &Design) -> Option<Expected> {
    let before = design.solve().ok()?;
    (0..design.tiers.len()).find_map(|tier| {
        let mut edited = design.clone();
        History::new()
            .apply(
                &mut edited,
                Edit::SetCheaterOffset {
                    index: tier,
                    offset_deg: Some(OFFSET_DEG),
                },
            )
            .ok()?;
        let after = edited.solve().ok()?;
        before
            .iter()
            .zip(&after)
            .any(|(old, new)| (old.mast - new.mast).abs() > 1e-6)
            .then(|| Expected {
                tier,
                masts: after.iter().map(|solved| solved.mast).collect(),
            })
    })
}

/// Clicks `field` so that it has the keyboard; a finding named `check` when it does not.
fn focus_on(ctx: &mut Ctx<'_>, field: Control<'_>, check: &str) -> bool {
    match driving::focus_field(ctx.app, field) {
        Ok(()) => true,
        Err(why) => ctx.expect(false, check, why),
    }
}

/// Clicks `field` and types `text` into it. The caller says with the credit whether that had its
/// effect; `None` with a finding named `check` when the field did not take the text.
fn type_in(ctx: &mut Ctx<'_>, field: Control<'_>, text: &str, check: &str) -> Option<Credit> {
    if !focus_on(ctx, field, check) {
        return None;
    }
    match driving::type_into(ctx.app, field, text) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, check, why);
            None
        }
    }
}

/// The design and its revision: equal only when no edit landed in between.
fn design_state() -> (Option<(u64, u64)>, Option<String>) {
    (
        harness_support::design_revision(),
        harness_support::editor_design_dump(),
    )
}

/// The retained draft of tier `identity`'s offset, empty when none is held.
fn offset_draft(ui: &MainWindow, identity: &str) -> String {
    let drafts = ui.global::<TypedDrafts>();
    drafts
        .invoke_text(draft_id(identity), "".into(), drafts.get_revision())
        .to_string()
}

/// The id of the draft of tier `identity`'s offset.
fn draft_id(identity: &str) -> slint::SharedString {
    format!("tier-cheater:{identity}").into()
}

/// One commit of `typed` has just happened through `route`: it was answered with the refusal and
/// nothing else moved. Whether all of that holds.
fn expect_refused(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    identity: &str,
    route: &str,
    typed: &str,
    before: &(Option<(u64, u64)>, Option<String>),
    (solves, mark): (harness_support::SolveEntries, usize),
) -> bool {
    let said = harness_support::messages_since(mark)
        .into_iter()
        .rev()
        .find(|message| message.kind == "error")
        .map(|message| message.text);
    let draft = offset_draft(ui, identity);
    let shown = driving::field_text(ctx.app, OFFSET);
    let problems = RefusedOffset {
        typed,
        said: said.as_deref(),
        draft: &draft,
        shown: shown.as_deref(),
        design_kept: design_state() == *before,
        solve_started: harness_support::solve_entries() != solves,
    }
    .problems(route);
    let clean = problems.is_empty();
    for (check, sentence) in problems {
        ctx.expect(false, check, sentence);
    }
    let expected = format!("Cheater offset '{typed}' is not a number.");
    if said.as_deref() == Some(expected.as_str()) {
        // Takes the card off the screen, so that it is not reported as a problem later.
        ctx.expect_message(mark, "error", &expected);
    }
    clean
}

/// The default action of the offset field, which is what a screen reader's "activate" runs, gives
/// it the keyboard. The typed text is discarded again.
fn default_action_takes_the_keyboard(ctx: &mut Ctx<'_>, ui: &MainWindow, identity: &str) -> bool {
    if !focus_on(ctx, NOTE_BOX, "note-field") {
        return false;
    }
    let field = ctx
        .app
        .main_view()
        .by_label(OFFSET_FIELD)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    let Some(field) = field else {
        return ctx.expect(false, "offset-field", "the offset field is not showing");
    };
    field.invoke_accessible_default_action();
    pump(150);
    let holder = harness_support::keyboard_holder(ui.window());
    driving::type_text(ui.window(), "2");
    let typed = driving::field_text(ctx.app, OFFSET);
    ui.global::<TypedDrafts>()
        .invoke_discard(draft_id(identity));
    pump(150);
    let cleared = driving::field_text(ctx.app, OFFSET);
    ctx.expect(
        matches!(holder, KeyboardHolder::Line)
            && typed.as_deref() == Some("2")
            && cleared.as_deref() == Some(""),
        "offset-field-takes-the-keyboard",
        format!("holder {holder:?}, typed {typed:?}, after discarding {cleared:?}"),
    );
    true
}

/// A refused offset through Enter, then another through leaving the field.
fn refuse_through_both_routes(ctx: &mut Ctx<'_>, ui: &MainWindow, identity: &str) -> bool {
    let before = design_state();
    let Some(credit) = type_in(ctx, OFFSET, REFUSED, "offset-field") else {
        return false;
    };
    let staged = offset_draft(ui, identity);
    if !ctx.expect(
        staged == REFUSED,
        "refused-offset-typed",
        format!("staged draft {staged:?}"),
    ) {
        credit.failed();
        return false;
    }
    let solves = harness_support::solve_entries();
    let mark = harness_support::message_mark();
    driving::stroke(ui.window(), Key::Return);
    pump(DEBOUNCE_MS);
    let entered = expect_refused(
        ctx,
        ui,
        identity,
        "Enter",
        REFUSED,
        &before,
        (solves, mark),
    );
    credit.judge(entered);

    let Some(credit) = type_in(ctx, OFFSET, REFUSED_ON_LEAVING, "offset-field") else {
        return false;
    };
    let mark = harness_support::message_mark();
    if !focus_on(ctx, NOTE_BOX, "note-field") {
        credit.failed();
        return false;
    }
    pump(DEBOUNCE_MS);
    let left = expect_refused(
        ctx,
        ui,
        identity,
        "leaving",
        REFUSED_ON_LEAVING,
        &before,
        (solves, mark),
    );
    credit.judge(left);
    true
}

/// A note commits once over Enter and blur and runs no solve.
fn commit_note_without_solve(ctx: &mut Ctx<'_>, ui: &MainWindow, tier: usize) -> bool {
    let before = harness_support::design_revision();
    let solves = harness_support::solve_entries();
    let Some(credit) = type_in(ctx, NOTE_BOX, NOTE, "note-field") else {
        return false;
    };
    driving::stroke(ui.window(), Key::Return);
    // A finish-only edit carries the solved masts to the new generation at once.
    let kept = harness_support::solved_masts_match_design();
    if !focus_on(ctx, OFFSET, "offset-field") {
        credit.failed();
        return false;
    }
    pump(DEBOUNCE_MS);
    let note = harness_support::editor_design()
        .and_then(|design| design.tier_note(tier).map(str::to_owned));
    let after = harness_support::design_revision();
    let committed = note.as_deref() == Some(NOTE);
    credit.judge(committed);
    ctx.expect(committed, "note-commits", format!("stored note {note:?}"));
    ctx.expect(
        after == before.map(|(epoch, generation)| (epoch, generation + 1)),
        "note-enter-then-blur-is-one-edit",
        format!("revision {before:?} became {after:?}"),
    );
    let started = harness_support::solve_entries();
    ctx.expect(
        kept && started == solves,
        "note-runs-no-solve",
        format!("masts kept = {kept}, solves started {started:?}, were {solves:?}"),
    );
    true
}

/// The masts the tier table shows for the flat tiers, in design order.
fn table_masts(ui: &MainWindow, tiers: usize) -> Vec<Option<f64>> {
    let rows = ui.global::<EditorModel>().get_tiers();
    (0..tiers)
        .map(|tier| {
            rows.iter()
                .find(|row| row.kind == 0 && usize::try_from(row.index) == Ok(tier))
                .and_then(|row| row.mast_full.parse().ok())
        })
        .collect()
}

/// The accepted offset: one edit through Enter and blur, and the masts solved for it.
fn accept_offset(ctx: &mut Ctx<'_>, ui: &MainWindow, identity: &str, expected: &Expected) {
    let before = harness_support::design_revision();
    let without_offset = harness_support::editor_design_dump();
    let solves = harness_support::solve_generation();
    let Some(credit) = type_in(ctx, OFFSET, &OFFSET_DEG.to_string(), "offset-field") else {
        return;
    };
    driving::stroke(ui.window(), Key::Return);
    if !focus_on(ctx, NOTE_BOX, "note-field") {
        credit.failed();
        return;
    }
    let landed = wait_until(SOLVE_TIMEOUT, || {
        harness_support::solve_generation() > solves && harness_support::solved_masts_match_design()
    });
    pump(300);
    let stored = harness_support::editor_design()
        .and_then(|design| design.cheater_offset_deg(expected.tier));
    let accepted = stored.map(f64::to_bits) == Some(OFFSET_DEG.to_bits());
    credit.judge(accepted);
    ctx.expect(
        accepted,
        "accepted-offset-is-stored",
        format!("stored offset {stored:?}"),
    );
    let after = harness_support::design_revision();
    ctx.expect(
        after == before.map(|(epoch, generation)| (epoch, generation + 1)),
        "offset-enter-then-blur-is-one-edit",
        format!("revision {before:?} became {after:?}"),
    );
    ctx.expect(
        offset_draft(ui, identity).is_empty(),
        "accepted-offset-drops-draft",
        format!("still held: {:?}", offset_draft(ui, identity)),
    );
    let shown = table_masts(ui, expected.masts.len());
    ctx.expect(
        landed
            && shown
                .iter()
                .zip(&expected.masts)
                .all(|(shown, want)| shown.is_some_and(|shown| (shown - want).abs() < 1e-6)),
        "accepted-offset-recomputes-masts",
        format!(
            "solve landed = {landed}, table masts {shown:?}, expected {:?}",
            expected.masts
        ),
    );
    // One Undo takes the offset back whole: the two routes made one history step.
    ui.global::<EditorModel>().invoke_undo();
    pump(400);
    ctx.expect(
        harness_support::editor_design_dump() == without_offset,
        "one-undo-removes-the-offset",
        "one Undo did not restore the design from before the offset",
    );
}

/// Fails when an offset applied while no solve may run leaves the worker's stone as it was.
fn an_offset_turns_the_stone_while_auto_solve_is_off(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(60_000);
    if prepare_tier(ctx, &ui, "Lower Girdle", 1, "Pavilion Main, Girdle").is_none() {
        return;
    }
    let solved = wait_until(SOLVE_TIMEOUT, harness_support::solved_masts_match_design);
    pump(500);
    let expected = harness_support::editor_design()
        .as_ref()
        .and_then(mast_moving_offset);
    let Some(expected) = expected else {
        ctx.expect(
            false,
            "offset-moves-a-mast",
            "no tier of the template changes a mast under a cheater offset",
        );
        return;
    };
    let shown = click_tier_row(ctx.app, expected.tier + 1)
        && driving::field_text(ctx.app, OFFSET).is_some();
    if !ctx.expect(
        solved && shown,
        "offset-field-reached",
        format!("solved = {solved}, field shown = {shown}"),
    ) {
        return;
    }
    let hold = harness_support::hold_auto_solve_off();
    let entries = harness_support::solve_entries();
    let before = harness_support::editor_generation();
    let Some(credit) = type_in(ctx, OFFSET, &OFFSET_DEG.to_string(), "offset-field") else {
        return;
    };
    driving::stroke(ui.window(), Key::Return);
    let drawn = wait_until(SOLVE_TIMEOUT, || {
        let now = harness_support::editor_generation();
        now != before && Some(harness_support::preview_job_generation()) == now
    });
    pump(400);
    credit.judge(drawn);
    ctx.expect(
        drawn,
        "offset-reaches-the-picture",
        "no preview frame of the edit landed",
    );
    ctx.expect(
        harness_support::solve_entries() == entries,
        "offset-launches-no-solve",
        format!(
            "solves before {entries:?}, after {:?}",
            harness_support::solve_entries()
        ),
    );
    let masts = table_masts(&ui, expected.masts.len());
    ctx.expect(
        masts
            .iter()
            .zip(&expected.masts)
            .all(|(shown, want)| shown.is_some_and(|shown| (shown - want).abs() < 1e-6)),
        "offset-turns-the-stone",
        format!("table masts {masts:?}, expected {:?}", expected.masts),
    );
    drop(hold);
}

/// Fails when a refused offset is acknowledged as saved (the draft and the field fall back to the
/// stored text), when a note commit solves, or when an accepted offset is not solved again.
fn offset_commit_routes(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(60_000);
    // The template's depths are all exact, and an offset moves none of them: the Lower Girdle meets
    // its neighbors instead.
    if prepare_tier(ctx, &ui, "Lower Girdle", 1, "Pavilion Main, Girdle").is_none() {
        return;
    }
    let solved = wait_until(SOLVE_TIMEOUT, harness_support::solved_masts_match_design);
    pump(500);
    let expected = harness_support::editor_design()
        .as_ref()
        .and_then(mast_moving_offset);
    let Some(expected) = expected else {
        ctx.expect(
            false,
            "offset-moves-a-mast",
            "no tier of the template changes a mast under a cheater offset",
        );
        return;
    };
    let identity = editor
        .get_tier_form_identities()
        .row_data(expected.tier)
        .map_or_default(|identity| identity.to_string());
    let shown = click_tier_row(ctx.app, expected.tier + 1)
        && driving::field_text(ctx.app, OFFSET).is_some();
    if !ctx.expect(
        solved && shown && !identity.is_empty(),
        "offset-field-reached",
        format!("solved = {solved}, field shown = {shown}, identity {identity:?}"),
    ) {
        return;
    }
    if !default_action_takes_the_keyboard(ctx, &ui, &identity)
        || !refuse_through_both_routes(ctx, &ui, &identity)
    {
        return;
    }
    // The refused draft goes before the note, so the offset field holds the stored text again.
    ui.global::<TypedDrafts>()
        .invoke_discard(draft_id(&identity));
    if !commit_note_without_solve(ctx, &ui, expected.tier) {
        return;
    }
    accept_offset(ctx, &ui, &identity, &expected);
    ctx.check_health("cheater offset commit routes");
}
