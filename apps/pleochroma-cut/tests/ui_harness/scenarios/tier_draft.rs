//! Scenarios: drafts of the Tiers tab stay drafts.
//!
//! The Tier form's draft lives in `TierDraft` (`ui/models/tier_draft.slint`); these journeys drive
//! the real form through accessibility and prove it is kept across a click on its own row, across a
//! remount of the Edit tab and when a refused move would otherwise carry a row-specific request on.
//! The Design sheet keeps an unconfirmed gear and symmetry out of the design's values. The tier
//! table's zero-angle flip and its inline angle editor act on exact values only.

use super::{
    Scenario,
    design_helpers::{
        ANGLE_FIELD, advanced_mode, click_tier_row, free_tier, open_tier_form, text_field,
        type_into,
    },
    editor::{Card, show_edit_tab, template_design, tier_angle},
    existing_install,
};
use crate::support::{Ctx, HarnessApp, app::pump, driving};
use pleochroma_cut::{
    EditorModel, MainWindow, ParametersModel, harness_effects::judges::open_design,
    harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, Model,
    platform::{Key, PointerEventButton},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

mod forms;
mod gear;
mod margin_bar;
mod notices;
mod picks;

/// The inline angle field of the tier table's angle cell.
const INLINE_ANGLE: Control<'static> =
    text_field("Angle in Degrees").inside_component("TierAngleCell");

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut list = vec![
        Scenario {
            name: "tier_draft_survives_same_row_click_and_remount",
            seed: existing_install,
            run: draft_survives_same_row_click_and_remount,
        },
        Scenario {
            name: "tier_draft_refused_move_cancels_add_anchor",
            seed: existing_install,
            run: refused_move_cancels_add_anchor,
        },
        Scenario {
            name: "tier_zero_flip_needs_exact_zero",
            seed: existing_install,
            run: zero_flip_needs_exact_zero,
        },
        Scenario {
            name: "design_sheet_drops_unconfirmed_gear_and_symmetry",
            seed: existing_install,
            run: design_sheet_drops_unconfirmed_gear_and_symmetry,
        },
        Scenario {
            name: "the_strip_keeps_a_refused_order",
            seed: existing_install,
            run: the_strip_keeps_a_refused_order,
        },
        Scenario {
            name: "applying_the_present_symmetry_makes_no_edit",
            seed: existing_install,
            run: applying_the_present_symmetry_makes_no_edit,
        },
        Scenario {
            name: "tier_inline_angle_keys_edit_the_draft",
            seed: existing_install,
            run: inline_angle_keys_edit_the_draft,
        },
    ];
    list.extend(notices::scenarios());
    list.extend(forms::scenarios());
    list.extend(picks::scenarios());
    list.extend(margin_bar::scenarios());
    list
}

/// Reads the first error after `mark` whose text holds `part`; whether there was one.
fn read_error(ctx: &mut Ctx<'_>, mark: usize, part: &str) -> bool {
    let logged = harness_support::messages_since(mark)
        .into_iter()
        .find(|message| message.kind == "error" && message.text.contains(part));
    logged.is_some_and(|message| ctx.expect_message(mark, "error", &message.text))
}

/// Presses `control`, waits `wait_ms` more and judges the press by `seen`.
///
/// The error says why the control could not be pressed, or that nothing was seen.
fn press_for(
    ctx: &Ctx<'_>,
    control: Control<'_>,
    wait_ms: u64,
    seen: impl FnOnce() -> bool,
) -> Result<(), String> {
    let credit = driving::press(ctx.app, control)?;
    pump(wait_ms);
    let seen = seen();
    credit.judge(seen);
    if seen {
        Ok(())
    } else {
        Err(format!("pressing {:?} had no effect", control.label()))
    }
}

/// Opens the Design sheet by its Edit button.
fn open_design_sheet(ctx: &Ctx<'_>) -> Result<(), String> {
    let edit = Control::named("Edit Design Settings");
    press_for(ctx, edit, 0, || {
        ctx.app.main_view().has("Close Design Settings")
    })
}

/// Closes the Design sheet by its close button.
fn close_design_sheet(ctx: &Ctx<'_>) -> Result<(), String> {
    let close = Control::named("Close Design Settings");
    press_for(ctx, close, 0, || {
        !ctx.app.main_view().has("Close Design Settings")
    })
}

/// Whether the tool tile labelled `label` reads as picked.
fn tile_on(app: &HarnessApp, label: &str) -> bool {
    app.main_view()
        .by_label(label)
        .into_iter()
        .any(|tile| tile.accessible_checked() == Some(true))
}

/// A draft survives a click on the row it describes and a remount of the Edit tab.
fn draft_survives_same_row_click_and_remount(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    // Not a number the form can apply on Enter: no focus change happens, so nothing commits.
    let typed = "95";
    if !type_into(ctx, ANGLE_FIELD, typed) {
        return;
    }

    // Same-row click: the draft stays.
    let clicked = click_tier_row(ctx.app, 1);
    let shown = driving::field_text(ctx.app, ANGLE_FIELD);
    ctx.expect(
        clicked && shown.as_deref() == Some(typed),
        "same-row-click-keeps-draft",
        format!("after a click on the drafted row the field shows {shown:?}, expected {typed:?}"),
    );

    // Remount: another panel tab, then the Tiers tab again.
    let panel = ui.global::<ParametersModel>();
    let mark = harness_support::message_mark();
    panel.invoke_show_panel(1);
    pump(300);
    // Leaving the tab settles the form: the text stays and the refusal is told.
    let told = read_error(ctx, mark, "exceeds 90");
    ctx.expect(
        told,
        "tab-change-error-toast",
        "leaving the tab did not say why the angle is refused",
    );
    panel.invoke_show_panel(0);
    pump(400);
    let shown = driving::field_text(ctx.app, ANGLE_FIELD);
    ctx.expect(
        shown.as_deref() == Some(typed),
        "remount-keeps-draft",
        format!(
            "after leaving and reopening the Tiers tab the field shows {shown:?}, expected {typed:?}"
        ),
    );
    ctx.check_health("tier draft kept across a remount");
}

/// A move the dirty draft refuses cancels the row-specific Add Anchor request.
fn refused_move_cancels_add_anchor(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    // An angle beyond 90 degrees is refused, so the move to the next row raises the notice.
    if !type_into(ctx, ANGLE_FIELD, "95") {
        return;
    }
    editor.set_suggested_constraint_kind(2);
    let mark = harness_support::message_mark();
    let clicked = click_tier_row(ctx.app, 2);
    let notice_up = !ctx.app.main_view().by_label("Keep Draft").is_empty();
    ctx.expect(
        clicked && notice_up,
        "refused-move-notice",
        format!("row clicked = {clicked}, Keep Draft notice up = {notice_up}"),
    );
    ctx.expect(
        editor.get_suggested_constraint_kind() == -1,
        "refused-move-cancels-add-anchor",
        format!(
            "the Add Anchor request is still {} after the refused move",
            editor.get_suggested_constraint_kind()
        ),
    );
    let shown = driving::field_text(ctx.app, ANGLE_FIELD);
    ctx.expect(
        shown.as_deref() == Some("95"),
        "refused-move-keeps-draft",
        format!("the draft reads {shown:?}, expected \"95\""),
    );
    // The refused save raises the angle error, which the scenario reads.
    let told = read_error(ctx, mark, "exceeds 90");
    ctx.expect(
        told,
        "refused-move-error-toast",
        "the refused save did not say why the angle is refused",
    );
}

/// How many buttons the tier table shows labelled with tier `index`'s code: the flip button of a
/// tier at exactly 0 degrees (any other row shows its code as plain text).
fn flip_buttons(ctx: &Ctx<'_>, ui: &MainWindow, index: usize) -> usize {
    let Some(row) = ui.global::<EditorModel>().get_tiers().row_data(index) else {
        return 0;
    };
    let code = if row.code.is_empty() {
        match row.block.as_str() {
            "Crown" => "C".to_string(),
            "Pavilion" => "P".to_string(),
            _ => "G".to_string(),
        }
    } else {
        row.code.to_string()
    };
    ctx.app
        .main_view()
        .by_label(&code)
        .into_iter()
        .filter(|e| e.accessible_role() == Some(AccessibleRole::Button))
        .count()
}

/// The code of a tier is a flip button only at exactly 0 degrees.
fn zero_flip_needs_exact_zero(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let Some(index) = free_tier(&ui) else {
        ctx.expect(
            false,
            "free-tier",
            "the template has no free, non-zero flat tier",
        );
        return;
    };
    let editor = ui.global::<EditorModel>();
    let row = i32::try_from(index).unwrap_or(0);
    editor.invoke_inline_set_angle(row, "0.004".into());
    pump(400);
    ctx.expect(
        flip_buttons(ctx, &ui, index) == 0,
        "near-zero-angle-has-no-flip",
        format!(
            "tier {} at {:?} degrees offers a zero-angle flip",
            index + 1,
            tier_angle(&ui, index)
        ),
    );
    editor.invoke_inline_set_angle(row, "0".into());
    pump(400);
    ctx.expect(
        flip_buttons(ctx, &ui, index) >= 1,
        "exact-zero-angle-has-flip",
        format!(
            "tier {} at {:?} degrees offers no zero-angle flip",
            index + 1,
            tier_angle(&ui, index)
        ),
    );
    ctx.check_health("zero-angle flip");
}

/// Activates the `nth` radio button labelled `label` (the sheet has an "Other" for the gear and
/// one for the symmetry order, in that order).
fn pick_radio(ctx: &Ctx<'_>, label: &str, nth: usize) -> bool {
    let radio = ctx
        .app
        .main_view()
        .by_label(label)
        .into_iter()
        .filter(|e| e.accessible_role() == Some(AccessibleRole::RadioButton))
        .nth(nth);
    radio.is_some_and(|radio| {
        radio.invoke_accessible_default_action();
        pump(200);
        true
    })
}

/// A gear typed under "Other" and a symmetry order typed under "Other" stay in the sheet's draft
/// until confirmed, and closing the sheet drops them.
fn design_sheet_drops_unconfirmed_gear_and_symmetry(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let gear = (editor.get_gear_teeth(), editor.get_gear_custom_text());
    let order = (editor.get_symmetry_order_text(), editor.get_mirror());
    advanced_mode(&ui);
    if let Err(why) = open_design_sheet(ctx) {
        ctx.expect(false, "design-sheet-opens", why);
        return;
    }
    let gear_typed =
        pick_radio(ctx, "Other", 0) && type_into(ctx, text_field("Custom Gear Teeth"), "100");
    let order_typed =
        pick_radio(ctx, "Other", 1) && type_into(ctx, text_field("Symmetry Order"), "5");
    ctx.expect(
        gear_typed && order_typed,
        "design-sheet-fields",
        format!("gear field typed = {gear_typed}, symmetry order field typed = {order_typed}"),
    );
    ctx.expect(
        (editor.get_gear_teeth(), editor.get_gear_custom_text()) == gear
            && (editor.get_symmetry_order_text(), editor.get_mirror()) == order,
        "design-sheet-draft-stays-private",
        format!(
            "while typing, the model reads gear {:?} {:?}, order {:?} (was {gear:?}, {order:?})",
            editor.get_gear_teeth(),
            editor.get_gear_custom_text(),
            editor.get_symmetry_order_text()
        ),
    );
    // X keeps what was applied and drops what was not, and a message names what was dropped.
    let mark = harness_support::message_mark();
    let closed = close_design_sheet(ctx);
    ctx.expect(
        closed.is_ok(),
        "design-sheet-closes",
        format!("the Design sheet did not close: {closed:?}"),
    );
    ctx.expect(
        (editor.get_gear_teeth(), editor.get_gear_custom_text()) == gear
            && (editor.get_symmetry_order_text(), editor.get_mirror()) == order,
        "design-sheet-close-drops-draft",
        format!(
            "after closing, the model reads gear {:?} {:?}, order {:?} (was {gear:?}, {order:?})",
            editor.get_gear_teeth(),
            editor.get_gear_custom_text(),
            editor.get_symmetry_order_text()
        ),
    );
    let named = harness_support::messages_since(mark).iter().any(|message| {
        message.kind == "info"
            && message.text.contains("(100 teeth)")
            && message.text.contains("(5-fold)")
    });
    ctx.expect(
        named,
        "design-sheet-names-dropped",
        "closing did not name the typed gear and order",
    );
    ctx.check_health("design sheet closed");
    gear::a_cancelled_pick_leaves_the_segments(ctx, &ui);
}

/// Clicks the text field labelled `label`, which gives it the keyboard (the standard field has
/// no default action). Returns whether it was found.
fn focus_field(app: &HarnessApp, label: &str) -> bool {
    let field = app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    field.is_some_and(|field| {
        field.mock_single_click(PointerEventButton::Left);
        pump(150);
        true
    })
}

/// Types `text` as the Symmetry Order of the open Design sheet and presses Enter.
fn enter_order(ctx: &mut Ctx<'_>, ui: &MainWindow, text: &str) -> bool {
    let typed = focus_field(ctx.app, "Symmetry Order")
        && type_into(ctx, text_field("Symmetry Order"), text);
    if typed {
        driving::stroke(ui.window(), Key::Return);
        pump(150);
    }
    typed
}

/// Whether a visible element's label starts with `start`.
fn shows_line_starting(ctx: &Ctx<'_>, start: &str) -> bool {
    ctx.app.main_view().elements().into_iter().any(|e| {
        e.accessible_label()
            .is_some_and(|label| label.starts_with(start))
    })
}

/// Whether the Apply Symmetry button can be pressed; `None` when it is not shown.
fn apply_symmetry_enabled(app: &HarnessApp) -> Option<bool> {
    app.main_view()
        .by_label("Apply Symmetry")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
        .and_then(|button| button.accessible_enabled())
}

/// A symmetry order that cannot be used is shown with its reason, Apply Symmetry is off and
/// the typed text stays; a usable order applies and closes the strip.
fn the_strip_keeps_a_refused_order(ctx: &mut Ctx<'_>) {
    const REASON: &str = "Symmetry order must be a positive whole number.";
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    advanced_mode(&ui);
    let opened = open_design_sheet(ctx);
    let entered = opened.is_ok() && pick_radio(ctx, "Other", 1) && enter_order(ctx, &ui, "abc");
    if !ctx.expect(
        entered,
        "symmetry-order-entered",
        format!("the Symmetry Order field was not reached: {opened:?}"),
    ) {
        return;
    }
    let revision = harness_support::design_revision();
    ctx.expect(
        shows_line_starting(ctx, REASON) && !shows_line_starting(ctx, "abc-fold"),
        "strip-says-why",
        "the strip does not show the reason alone",
    );
    ctx.expect(
        apply_symmetry_enabled(ctx.app) == Some(false),
        "apply-greyed",
        format!(
            "Apply Symmetry reads enabled = {:?}",
            apply_symmetry_enabled(ctx.app)
        ),
    );
    let mark = harness_support::message_mark();
    let applied = editor.invoke_apply_symmetry("abc".into(), editor.get_mirror());
    pump(150);
    let field = ctx
        .app
        .main_view()
        .by_label("Symmetry Order")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .and_then(|field| field.accessible_value());
    ctx.expect(
        !applied
            && field.as_deref() == Some("abc")
            && harness_support::design_revision() == revision,
        "refusal-changes-nothing",
        format!("applied = {applied}, the field reads {field:?}"),
    );
    ctx.expect_message(mark, "error", "Symmetry order must be a positive whole number.");

    let entered = enter_order(ctx, &ui, "4");
    ctx.expect(
        entered && shows_line_starting(ctx, "4-fold"),
        "strip-says-the-effect",
        "the strip does not describe an order of 4",
    );
    let apply = Control::named("Apply Symmetry");
    let pressed = press_for(ctx, apply, 300, || {
        apply_symmetry_enabled(ctx.app).is_none() && editor.get_symmetry_order_text() == "4"
    });
    ctx.expect(
        pressed.is_ok(),
        "apply-closes-the-strip",
        format!(
            "press {pressed:?}, the order reads {:?}",
            editor.get_symmetry_order_text()
        ),
    );
    ctx.check_health("refused symmetry order");
}

/// Apply with the design's own order and Mirror counts as applied and makes no edit.
fn applying_the_present_symmetry_makes_no_edit(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let revision = harness_support::design_revision();
    let applied =
        editor.invoke_apply_symmetry(editor.get_symmetry_order_text(), editor.get_mirror());
    pump(300);
    ctx.expect(
        applied && harness_support::design_revision() == revision,
        "present-symmetry-is-no-edit",
        format!(
            "applied = {applied}, the design revision went from {revision:?} to {:?}",
            harness_support::design_revision()
        ),
    );
    ctx.check_health("present symmetry applied");
}

/// Opens the inline angle editor of tier `index` (its cell is a button reading the angle).
/// Whether the editor is there afterwards.
pub(super) fn open_inline_editor(ctx: &Ctx<'_>, ui: &MainWindow, index: usize) -> bool {
    let Some(row) = ui.global::<EditorModel>().get_tiers().row_data(index) else {
        return false;
    };
    let label = format!("Angle {} degrees", row.angle_deg);
    let cell = ctx
        .app
        .main_view()
        .by_label(&label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Button));
    let Some(cell) = cell else {
        return false;
    };
    cell.invoke_accessible_default_action();
    pump(250);
    driving::field_text(ctx.app, INLINE_ANGLE).is_some()
}

/// Up and Down in the inline angle editor change the text, not the design; only Enter commits
/// (here: one step of 0.1, taken back by one Undo).
fn inline_angle_keys_edit_the_draft(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let Some(index) = free_tier(&ui) else {
        ctx.expect(
            false,
            "free-tier",
            "the template has no free, non-zero flat tier",
        );
        return;
    };
    let before = tier_angle(&ui, index);

    // Up, then Escape: nothing reaches the design.
    if !ctx.expect(
        open_inline_editor(ctx, &ui, index),
        "inline-editor-opens",
        "the angle cell did not open its editor",
    ) {
        return;
    }
    driving::stroke(ui.window(), Key::UpArrow);
    ctx.expect(
        tier_angle(&ui, index) == before,
        "inline-key-does-not-edit-design",
        format!(
            "Up changed the design from {before:?} to {:?} before any commit",
            tier_angle(&ui, index)
        ),
    );
    driving::stroke(ui.window(), Key::Escape);
    ctx.expect(
        tier_angle(&ui, index) == before,
        "inline-escape-leaves-design",
        format!(
            "after Up and Escape the design reads {:?}, expected {before:?}",
            tier_angle(&ui, index)
        ),
    );

    // Up, then Enter: the stepped text is the one commit.
    let again = open_inline_editor(ctx, &ui, index);
    if !ctx.expect(
        again,
        "inline-editor-opens-again",
        "the angle cell did not open its editor after Escape",
    ) {
        return;
    }
    driving::stroke(ui.window(), Key::UpArrow);
    driving::stroke(ui.window(), Key::Return);
    pump(300);
    let wrong = open_design::step_problem(&before, &tier_angle(&ui, index), 0.1);
    ctx.expect(
        wrong.is_none(),
        "inline-enter-commits-step",
        wrong.unwrap_or_default(),
    );
    // Enter was one edit.
    ui.global::<EditorModel>().invoke_undo();
    ctx.wait_for("one Undo takes the step back", Duration::from_secs(5), || {
        tier_angle(&ui, index) == before
    });
    ctx.check_health("inline angle keys");
}
