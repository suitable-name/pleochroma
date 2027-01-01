//! Scenarios: the Design sheet in the wired window, with the real draft store and history.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    design_helpers::{ANGLE_FIELD, advanced_mode, open_tier_form, text_field, type_into},
};
use crate::support::{Ctx, WindowView, app::pump, driving, reach};
use pleochroma_cut::{
    EditorModel, MainWindow, ParametersModel, RiFieldModel, TierDraft, TypedDrafts,
    harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

const OFFSET_REFUSED: &str = "The index offset must be a number of teeth.";
const ANGLE_REFUSED: &str = "Angle 95.00° exceeds 90° -- angles are measured from the girdle plane, \
    so no crown or pavilion facet can be steeper than that.";
const OFFSET_FIELD: &str = "Index offset (teeth)";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let scenario = |name, run| Scenario {
        name,
        seed: existing_install,
        run,
    };
    vec![
        scenario(
            "the_design_sheet_takes_the_keyboard_and_escape_closes_it",
            the_design_sheet_takes_the_keyboard_and_escape_closes_it,
        ),
        scenario(
            "every_way_out_of_the_design_sheet_applies_the_open_field",
            every_way_out_of_the_design_sheet_applies_the_open_field,
        ),
        scenario(
            "the_typed_range_survives_the_close_button",
            the_typed_range_survives_the_close_button,
        ),
        scenario(
            "a_refused_text_keeps_the_sheet_open_and_says_why",
            a_refused_text_keeps_the_sheet_open_and_says_why,
        ),
        scenario(
            "a_bad_index_offset_does_not_stop_a_new_title",
            a_bad_index_offset_does_not_stop_a_new_title,
        ),
        scenario(
            "the_sheet_shows_the_design_after_a_refusal_and_after_undo",
            the_sheet_shows_the_design_after_a_refusal_and_after_undo,
        ),
        scenario(
            "the_rows_of_the_design_sheet_end_inside_it_in_the_app",
            the_rows_of_the_design_sheet_end_inside_it_in_the_app,
        ),
        scenario("passing_the_teeth_field_does_nothing", passing_the_teeth_field_does_nothing),
        scenario(
            "the_gear_dialog_works_from_the_keyboard_in_the_app",
            the_gear_dialog_works_from_the_keyboard_in_the_app,
        ),
        scenario(
            "the_gear_changes_with_enter_and_with_the_button",
            the_gear_changes_with_enter_and_with_the_button,
        ),
        scenario(
            "the_symmetry_card_shows_only_for_a_change_in_the_app",
            the_symmetry_card_shows_only_for_a_change_in_the_app,
        ),
    ]
}

/// Gives the keyboard to the field `label` near the top of the sheet.
fn focus_near_top(ctx: &mut Ctx<'_>, label: &str) {
    scroll_body(ctx, 4000.0);
    let found = element(ctx, AccessibleRole::TextInput, label);
    ctx.expect(
        found.is_some(),
        "sheet-field",
        format!("the field {label} was not found"),
    );
    if let Some(field) = found {
        field.mock_single_click(PointerEventButton::Left);
        pump(600);
    }
}

/// A template design remapped to 100 teeth, so its Teeth field is on screen.
fn hundred_teeth_design(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = advanced_design(ctx)?;
    let editor = ui.global::<EditorModel>();
    let asked = editor.invoke_gear_apply("100".into());
    ctx.expect(asked, "remap-dialog", "the change to 100 teeth opened no dialog");
    editor.invoke_gear_remap_confirm();
    pump(400);
    Some(ui)
}

fn passing_the_teeth_field_does_nothing(ctx: &mut Ctx<'_>) {
    let Some(ui) = hundred_teeth_design(ctx) else {
        return;
    };
    if !open_sheet(ctx) {
        return;
    }
    focus_near_top(ctx, "Custom Gear Teeth");
    let mark = harness_support::message_mark();
    for _ in 0..3 {
        driving::stroke(ui.window(), Key::Tab);
        pump(100);
    }
    let said = harness_support::messages_since(mark);
    ctx.expect(said.is_empty(), "teeth-passed-quietly", "passing the field said something");
    let open = sheet_is_open(ctx);
    ctx.expect(open, "teeth-passed-open", "passing the field closed the sheet");
    let remap = ui.global::<EditorModel>().get_gear_remap_open();
    ctx.expect(!remap, "teeth-passed-no-dialog", "passing the field opened the remap dialog");
    ctx.check_health("passing the Teeth field");
}

fn the_gear_dialog_works_from_the_keyboard_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(ui) = advanced_design(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let teeth = || editor.get_gear_teeth();
    let before = teeth();
    let asked = editor.invoke_gear_apply("77".into());
    pump(300);
    ctx.expect(asked && editor.get_gear_remap_open(), "gear-asked", "no dialog for 77 teeth");
    driving::stroke(ui.window(), Key::Tab);
    pump(100);
    let path = harness_support::focus_path(ui.window());
    ctx.expect(
        path.iter().any(|name| name.contains("GearRemapDialog")),
        "gear-tab",
        format!("after Tab the keyboard is at {path:?}"),
    );
    driving::stroke(ui.window(), Key::Escape);
    pump(300);
    ctx.expect(
        !editor.get_gear_remap_open() && teeth() == before,
        "gear-escape",
        format!("Escape left the gear at {}", teeth()),
    );

    let asked = editor.invoke_gear_apply("77".into());
    pump(300);
    ctx.expect(asked, "gear-asked-again", "no second dialog for 77 teeth");
    driving::stroke(ui.window(), Key::Return);
    pump(400);
    ctx.expect(
        !editor.get_gear_remap_open() && teeth() == 77,
        "gear-enter",
        format!("Enter left the gear at {}", teeth()),
    );
    editor.invoke_undo();
    pump(400);
    ctx.expect(
        teeth() == before,
        "gear-one-step",
        format!("one undo left the gear at {}", teeth()),
    );
    ctx.check_health("gear dialog from the keyboard");
}

fn the_gear_changes_with_enter_and_with_the_button(ctx: &mut Ctx<'_>) {
    let Some(ui) = hundred_teeth_design(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if !open_sheet(ctx) {
        return;
    }
    let mark = harness_support::message_mark();
    type_in_sheet(ctx, "Custom Gear Teeth", "100");
    driving::stroke(ui.window(), Key::Return);
    pump(300);
    let same = harness_support::messages_since(mark)
        .iter()
        .any(|message| message.text == "Already using this gear.");
    let open = sheet_is_open(ctx);
    ctx.expect(same && open, "same-gear", "the present gear did not leave the sheet open");

    type_in_sheet(ctx, "Custom Gear Teeth", "90");
    driving::stroke(ui.window(), Key::Return);
    pump(300);
    let by_enter = editor.get_gear_remap_open() && !sheet_is_open(ctx);
    ctx.expect(by_enter, "gear-by-enter", "Enter opened no remap dialog");
    editor.invoke_gear_remap_cancel();
    pump(300);

    if !open_sheet(ctx) {
        return;
    }
    type_in_sheet(ctx, "Custom Gear Teeth", "90");
    press_in_sheet(ctx, AccessibleRole::Button, "Change Gear...");
    let by_button = editor.get_gear_remap_open() && !sheet_is_open(ctx);
    ctx.expect(by_button, "gear-by-button", "the button opened no remap dialog");
    editor.invoke_gear_remap_cancel();
    pump(300);
    ctx.check_health("gear by Enter and button");
}

fn the_symmetry_card_shows_only_for_a_change_in_the_app(ctx: &mut Ctx<'_>) {
    let Some(ui) = advanced_design(ctx) else {
        return;
    };
    if !prepare_five_fold_sheet(ctx, &ui) {
        return;
    }
    let solves = harness_support::solve_entries();
    let revision = harness_support::design_revision();
    if !open_sheet(ctx) {
        return;
    }

    let order = text_field("Symmetry Order").inside_component("DesignSheet");
    scroll_body(ctx, 4000.0);
    let focus = driving::focus_field(ctx.app, order);
    let shown = driving::field_text(ctx.app, order);
    let Some(order_field) = order
        .find_all(&ctx.app.main_view())
        .into_iter()
        .find(|field| harness_support::focus_is_in(ui.window(), field))
    else {
        ctx.expect(false, "symmetry-order-focused", format!("the five-fold field did not take focus: {focus:?}"));
        return;
    };
    if !ctx.expect(
        focus.is_ok() && shown.as_deref() == Some("5"),
        "symmetry-order-focused",
        format!("the focused order field read {shown:?}, wanted 5"),
    ) {
        return;
    }
    for _ in 0..4 {
        driving::stroke(ui.window(), Key::Tab);
        pump(100);
    }
    let following = focused_sheet_control(ctx, &ui);
    let left_order = !harness_support::focus_is_in(ui.window(), &order_field);
    scroll_body(ctx, 4000.0);
    let card = symmetry_card(ctx);
    ctx.expect(
        left_order && following.is_some() && !card,
        "no-card",
        format!("passing the unchanged order left the field {left_order}, focused {following:?}, showed card {card}"),
    );
    ctx.expect(
        harness_support::solve_entries() == solves && harness_support::design_revision() == revision,
        "no-solve",
        "passing the order field edited the design or started a solve",
    );

    if type_into(ctx, order, "6") && press_symmetry_review(ctx, "Review Change", true) {
        press_symmetry_review(ctx, "Cancel Symmetry Change", false);
    }
    ctx.expect(
        harness_support::solve_entries() == solves && harness_support::design_revision() == revision,
        "review-is-only-a-proposal",
        "reviewing or cancelling the different order edited the five-fold design or started a solve",
    );
    ctx.check_health("symmetry card");
}

/// The order edits the schedule and replans the same authored tiers on the same gear.
fn prepare_five_fold_sheet(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for("the template solve lands", Duration::from_secs(60), || {
        !editor.get_solve_running() && harness_support::solved_masts_match_design()
    }) {
        return false;
    }
    let Some(mut expected) = harness_support::editor_design() else {
        return ctx.expect(false, "five-fold", "the solved template is missing");
    };
    if !ctx.expect(expected.meta.symmetry_order != 5, "five-fold", "the template already uses order 5") {
        return false;
    }
    let before = harness_support::editor_generation();
    let jobs = harness_support::preview_jobs_landed();
    expected.meta.symmetry_order = 5;
    let applied = editor.invoke_apply_symmetry("5".into(), expected.meta.mirror);
    let generation = harness_support::editor_generation();
    if !ctx.expect(
        applied
            && generation.is_some()
            && generation != before
            && harness_support::editor_design().as_ref() == Some(&expected),
        "five-fold",
        format!(
            "order 5 must keep gear {} and every authored tier. Apply returned {applied}; \
             live order {:?}, generation {before:?} to {generation:?}",
            expected.meta.gear_teeth,
            harness_support::editor_design().map(|design| design.meta.symmetry_order),
        ),
    ) {
        return false;
    }
    let settled = reach("the current five-fold replan lands", Duration::from_secs(60), || {
        harness_support::preview_jobs_landed() > jobs
            && Some(harness_support::preview_job_generation()) == generation
            && harness_support::editor_generation() == generation
            && harness_support::solved_masts_match_design()
            && editor.get_symmetry_order_text() == "5"
            && !editor.get_solve_running()
    });
    ctx.expect(
        settled.is_ok() && !editor.get_status_is_problem(),
        "five-fold-replan",
        format!(
            "{settled:?}; order {:?}, live {:?}, preview {}, masts {:?}, preview jobs {jobs} to {}, \
             solve state {:?}, running {}, status {:?}",
            editor.get_symmetry_order_text(),
            harness_support::editor_generation(),
            harness_support::preview_job_generation(),
            harness_support::solved_masts_generation(),
            harness_support::preview_jobs_landed(),
            editor.get_solve_state(),
            editor.get_solve_running(),
            editor.get_status_text(),
        ),
    )
}

fn focused_sheet_control(ctx: &Ctx<'_>, ui: &MainWindow) -> Option<String> {
    let view = ctx.app.main_view();
    let sheet = view.by_label("Design Sheet").into_iter().next()?;
    WindowView::subtree("DesignSheet", sheet, view.size)
        .controls()
        .into_iter()
        .find(|control| {
            control.enabled
                && control.width > 0.0
                && control.height > 0.0
                && harness_support::focus_is_in(ui.window(), &control.handle)
        })
        .map(|control| control.label)
}

fn symmetry_card(ctx: &Ctx<'_>) -> bool {
    element(ctx, AccessibleRole::Button, "Apply Symmetry").is_some()
}

fn press_symmetry_review(ctx: &mut Ctx<'_>, label: &str, card_visible: bool) -> bool {
    let control = Control::named(label).role(AccessibleRole::Button).inside_component("DesignSheet");
    match driving::press(ctx.app, control) {
        Ok(credit) => {
            pump(300);
            scroll_body(ctx, 4000.0);
            let visible = symmetry_card(ctx);
            let held = sheet_is_open(ctx) && visible == card_visible;
            credit.judge(held);
            ctx.expect(held, "symmetry-card", format!("{label} left card visible {visible}, wanted {card_visible}"))
        }
        Err(why) => ctx.expect(false, "symmetry-card", format!("{label}: {why}")),
    }
}

/// A template design in the Advanced interface; `None` when the setup failed.
fn advanced_design(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    advanced_mode(&ui);
    Some(ui)
}

fn open_sheet(ctx: &mut Ctx<'_>) -> bool {
    match driving::press(ctx.app, Control::named("Edit Design Settings")) {
        Ok(credit) => {
            pump(300);
            let opened = sheet_is_open(ctx);
            credit.judge(opened);
            ctx.expect(opened, "design-sheet-opens", "Edit Design Settings did not open the sheet")
        }
        Err(why) => ctx.expect(
            false,
            "design-sheet-opens",
            format!("the Design sheet's Edit button was not found: {why}"),
        ),
    }
}

fn sheet_is_open(ctx: &Ctx<'_>) -> bool {
    ctx.app
        .main_view()
        .by_label("Design Sheet")
        .into_iter()
        .next()
        .is_some()
}

/// The sheet's scrolled body.
fn body(ctx: &Ctx<'_>) -> Option<ElementHandle> {
    ctx.app
        .main_view()
        .by_label("Design Sheet")
        .into_iter()
        .find(|e| e.size().height > 0.0)
        .and_then(|sheet| {
            sheet
                .query_descendants()
                .match_inherits("ScrollView")
                .find_first()
        })
}

fn scroll_body(ctx: &Ctx<'_>, delta_y: f32) {
    if let Some(area) = body(ctx) {
        area.scroll(0.0, delta_y);
        pump(300);
    }
}

fn element(ctx: &Ctx<'_>, role: AccessibleRole, label: &str) -> Option<ElementHandle> {
    ctx.app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(role))
}

/// Types `text` into the field `label` of the sheet, without Enter.
fn type_in_sheet(ctx: &mut Ctx<'_>, label: &str, text: &str) {
    scroll_body(ctx, 4000.0);
    if element(ctx, AccessibleRole::TextInput, label).is_none() {
        scroll_body(ctx, -4000.0);
    }
    type_into(ctx, text_field(label), text);
}

/// Presses the button or radio button `label`, from the top of the sheet.
fn press_in_sheet(ctx: &mut Ctx<'_>, role: AccessibleRole, label: &str) {
    scroll_body(ctx, 4000.0);
    let found = element(ctx, role, label);
    ctx.expect(
        found.is_some(),
        "sheet-control",
        format!("the control {label} was not found"),
    );
    if let Some(control) = found {
        control.invoke_accessible_default_action();
        pump(300);
    }
}

fn press_pointer(ui: &MainWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
    pump(200);
}

fn the_design_sheet_takes_the_keyboard_and_escape_closes_it(ctx: &mut Ctx<'_>) {
    let Some(ui) = advanced_design(ctx) else {
        return;
    };
    if !open_sheet(ctx) {
        return;
    }
    let path = harness_support::focus_path(ui.window());
    ctx.expect(
        path.iter().any(|name| name.contains("DesignSheet")),
        "sheet-takes-the-keyboard",
        format!("the keyboard is at {path:?}"),
    );
    driving::stroke(ui.window(), Key::Escape);
    pump(200);
    let closed = !sheet_is_open(ctx);
    ctx.expect(closed, "escape-closes", "Escape left the sheet open");
    ctx.expect(
        !harness_support::focus_path(ui.window()).is_empty(),
        "keyboard-comes-home",
        "nothing holds the keyboard after Escape",
    );
    if open_sheet(ctx) {
        press_pointer(&ui, 200.0, 300.0);
        let closed = !sheet_is_open(ctx);
        ctx.expect(closed, "press-closes", "a press beside the card left the sheet open");
    }
    ctx.check_health("design sheet keyboard");
}

fn every_way_out_of_the_design_sheet_applies_the_open_field(ctx: &mut Ctx<'_>) {
    let Some(ui) = advanced_design(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let ways = [
        ("Out by Close", AccessibleRole::Button, "Close Design Settings"),
        ("Out to Stone", AccessibleRole::Button, "Edit in Stone Tab"),
        ("Out by Gear", AccessibleRole::RadioButton, "80"),
    ];
    for (title, role, label) in ways {
        ui.global::<ParametersModel>().invoke_show_panel(0);
        pump(200);
        if !open_sheet(ctx) {
            return;
        }
        type_in_sheet(ctx, "Design Title", title);
        press_in_sheet(ctx, role, label);
        let shown = editor.get_design_title();
        ctx.expect(
            shown.as_str() == title,
            "way-out-applies",
            format!("after {label} the title is {shown:?}, typed {title:?}"),
        );
        let closed = !sheet_is_open(ctx);
        ctx.expect(closed, "way-out-closes", format!("{label} left the sheet open"));
        if editor.get_gear_remap_open() {
            editor.invoke_gear_remap_cancel();
            pump(200);
        }
    }
    ctx.check_health("ways out of the design sheet");
}

fn the_typed_range_survives_the_close_button(ctx: &mut Ctx<'_>) {
    let Some(ui) = advanced_design(ctx) else {
        return;
    };
    if !open_sheet(ctx) {
        return;
    }
    press_in_sheet(ctx, AccessibleRole::RadioButton, "RI Range Typed by Hand");
    type_in_sheet(ctx, "Lowest RI", "1.63");
    press_in_sheet(ctx, AccessibleRole::Button, "Close Design Settings");
    let preview = ui.global::<RiFieldModel>().get_preview();
    ctx.expect(
        preview.starts_with("1.63"),
        "range-applied",
        format!("the cutting sheet prints {preview:?}"),
    );
    ctx.check_health("typed range");
}

/// Dismisses only the single, exact refusal for this step.
fn expect_refused_once(ctx: &mut Ctx<'_>, mark: usize, sentence: &str, check: &'static str) -> bool {
    let problems: Vec<_> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| matches!(message.kind.as_str(), "error" | "warning"))
        .collect();
    ctx.expect(
        matches!(problems.as_slice(), [only]
            if only.window == "MainWindow" && only.kind == "error" && only.text == sentence),
        check,
        format!("expected only {sentence:?}, got {problems:?}"),
    ) && ctx.expect_message(mark, "error", sentence)
}

fn a_refused_text_keeps_the_sheet_open_and_says_why(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    advanced_mode(&ui);
    let Some(before) = harness_support::editor_design() else {
        ctx.expect(false, "sheet-design", "the editor has no live design");
        return;
    };
    let tier = ui.global::<TierDraft>();
    let mark = harness_support::message_mark();
    if !type_into(ctx, ANGLE_FIELD, "95") || !open_sheet(ctx) {
        return;
    }
    // Moving the keyboard to the sheet validates the tier form on blur. The refused
    // angle stays in its own draft and does not become an error of the sheet's Close.
    if !expect_refused_once(ctx, mark, ANGLE_REFUSED, "angle-refused-on-blur") {
        return;
    }
    ctx.expect(
        tier.get_tier_angle() == "95" && harness_support::editor_design().as_ref() == Some(&before),
        "angle-held",
        "the invalid angle was lost or entered the design",
    );

    let offset = before.meta.gear_index_offset.to_string();
    let drafts = ui.global::<TypedDrafts>();
    type_in_sheet(ctx, OFFSET_FIELD, "abc");
    let mark = harness_support::message_mark();
    press_in_sheet(ctx, AccessibleRole::Button, "Close Design Settings");
    expect_refused_once(ctx, mark, OFFSET_REFUSED, "refusal-told-once");
    let retained = drafts.invoke_text("index-offset".into(), offset.as_str().into(), drafts.get_revision());
    ctx.expect(
        sheet_is_open(ctx)
            && retained == "abc"
            && tier.get_tier_angle() == "95"
            && harness_support::editor_design().as_ref() == Some(&before),
        "refusal-holds-the-sheet",
        format!("after the refused Close, offset {retained:?}, angle {:?}", tier.get_tier_angle()),
    );

    type_in_sheet(ctx, OFFSET_FIELD, &offset);
    press_in_sheet(ctx, AccessibleRole::Button, "Close Design Settings");
    ctx.expect(
        !sheet_is_open(ctx)
            && tier.get_tier_angle() == "95"
            && harness_support::editor_design().as_ref() == Some(&before),
        "tier-form-does-not-hold",
        "correcting the offset did not close the sheet with the unfinished angle and design intact",
    );
    ctx.check_health("refused text");
}

fn a_bad_index_offset_does_not_stop_a_new_title(ctx: &mut Ctx<'_>) {
    const NEW_TITLE: &str = "New name";
    let Some(ui) = advanced_design(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let Some(before) = harness_support::editor_design() else {
        ctx.expect(false, "sheet-design", "the editor has no live design");
        return;
    };
    let old_title = pleochroma_editor::files::split_title(&before.meta.headers).0;
    let revision = harness_support::design_revision();
    let empty_history = || !editor.get_can_undo() && !editor.get_can_redo();
    if !ctx.expect(
        empty_history() && old_title != NEW_TITLE && editor.get_design_title() == old_title.as_str(),
        "title-before",
        format!("the fresh design held title {old_title:?}, undo {}, redo {}", editor.get_can_undo(), editor.get_can_redo()),
    ) {
        return;
    }
    let refused = editor.invoke_commit_index_offset("".into());
    ctx.expect(
        refused.as_str() == OFFSET_REFUSED
            && harness_support::editor_design().as_ref() == Some(&before)
            && harness_support::design_revision() == revision
            && empty_history(),
        "offset-refused",
        format!("the offset answer was {refused:?}; the design and empty history must stay"),
    );

    let answer = editor.invoke_commit_design_title(NEW_TITLE.into());
    pump(200);
    let after = harness_support::editor_design();
    ctx.expect(
        answer.is_empty()
            && editor.get_design_title() == NEW_TITLE
            && after.as_ref().is_some_and(|design| {
                pleochroma_editor::files::split_title(&design.meta.headers).0 == NEW_TITLE
                    && design.meta.gear_index_offset.to_bits() == before.meta.gear_index_offset.to_bits()
            })
            && editor.get_can_undo()
            && !editor.get_can_redo(),
        "title-applied",
        format!("the title answer was {answer:?}, shown {:?}", editor.get_design_title()),
    );
    editor.invoke_undo();
    pump(300);
    ctx.expect(
        harness_support::editor_design().as_ref() == Some(&before)
            && editor.get_design_title() == old_title.as_str()
            && !editor.get_can_undo()
            && editor.get_can_redo(),
        "one-step",
        format!("one Undo must restore {old_title:?} and leave only Redo; shown {:?}, undo {}, redo {}", editor.get_design_title(), editor.get_can_undo(), editor.get_can_redo()),
    );
    ctx.check_health("bad offset and new title");
}

/// Gives the keyboard to the sheet's field `label`.
fn focus_in_sheet(ctx: &mut Ctx<'_>, label: &str) {
    scroll_body(ctx, -4000.0);
    let found = element(ctx, AccessibleRole::TextInput, label);
    ctx.expect(
        found.is_some(),
        "sheet-field",
        format!("the field {label} was not found"),
    );
    if let Some(field) = found {
        field.mock_single_click(PointerEventButton::Left);
        pump(600);
    }
}

fn the_sheet_shows_the_design_after_a_refusal_and_after_undo(ctx: &mut Ctx<'_>) {
    let Some(ui) = advanced_design(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let old = editor.get_design_title().to_string();
    if !open_sheet(ctx) {
        return;
    }
    focus_in_sheet(ctx, "Design Title");
    type_in_sheet(ctx, "Design Title", "Typed title");
    driving::stroke(ui.window(), Key::Return);
    pump(200);
    editor.invoke_undo();
    pump(300);
    focus_in_sheet(ctx, "Footnotes");
    type_in_sheet(ctx, "Footnotes", "Test cut");
    driving::stroke(ui.window(), Key::Tab);
    pump(200);
    scroll_body(ctx, -4000.0);
    let shown = element(ctx, AccessibleRole::TextInput, "Design Title")
        .and_then(|field| field.accessible_value())
        .unwrap_or_default();
    ctx.expect(
        shown.as_str() == old && editor.get_design_title().as_str() == old,
        "undone-title-stays-undone",
        format!("the field shows {shown:?}, the design had {old:?}"),
    );
    ctx.check_health("title after undo");
}

fn the_rows_of_the_design_sheet_end_inside_it_in_the_app(ctx: &mut Ctx<'_>) {
    const FIGURES: [(&str, &str); 5] = [
        ("vol-w3", "Printed Volume over Width Cubed"),
        ("lw", "Printed Length over Width"),
        ("cw", "Printed Crown Height over Width"),
        ("pw", "Printed Pavilion Height over Width"),
        ("hw", "Printed Total Height over Width"),
    ];
    let Some(ui) = advanced_design(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    for (key, _) in FIGURES {
        editor.invoke_commit_printed_proportion(key.into(), "1.0523".into());
    }
    pump(300);
    if !open_sheet(ctx) {
        return;
    }
    scroll_body(ctx, -4000.0);
    let Some(area) = body(ctx) else {
        ctx.expect(false, "sheet-body", "the sheet has no scrolled body");
        return;
    };
    let limit = area.absolute_position().x + area.size().width - 22.0;
    for (_, label) in FIGURES {
        let edge = element(ctx, AccessibleRole::TextInput, label)
            .map(|field| field.absolute_position().x + field.size().width);
        ctx.expect(
            edge.is_some_and(|edge| edge <= limit + 0.5),
            "row-ends-inside",
            format!("{label} ends at {edge:?}, the body's rows at {limit}"),
        );
    }
    ctx.check_health("printed rows");
}
