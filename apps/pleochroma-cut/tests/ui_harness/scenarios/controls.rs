//! Scenarios: shared controls keep to the design they act on.
//!
//! The rules that live in Slint are pinned through the same functions the components call
//! (`TierDraft.target_row`, `ControlRules`, `ProblemBannerState`); journeys drive the real fields,
//! rows and popovers where the state can be reached through them, and set the models a Rust
//! controller would set (the verdict, the guide step) where it cannot.

use super::{
    Scenario,
    design_helpers::{
        ANGLE_FIELD, click_tier_row, free_tier, open_tier_form, text_field, type_into,
    },
    editor::{tier_angle, tier_count},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    ControlRules, EditorModel, GuideModel, MainWindow, ParametersModel, ProblemBannerState,
    SliderModel, SolverState, TierDraft, VerdictModel, VerdictReasonData,
    harness_routes::control::Control,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "tier_pending_load_resolves_by_identity",
            seed: existing_install,
            run: pending_load_resolves_by_identity,
        },
        Scenario {
            name: "tier_pending_load_follows_remove_and_reorder",
            seed: existing_install,
            run: pending_load_follows_remove_and_reorder,
        },
        Scenario {
            name: "tier_rejected_autosave_clears_stale_error",
            seed: existing_install,
            run: rejected_autosave_clears_stale_error,
        },
        Scenario {
            name: "tier_concave_draft_survives_dock_remount",
            seed: existing_install,
            run: concave_draft_survives_dock_remount,
        },
        Scenario {
            name: "tier_zero_angle_flip_switches_block_both_ways",
            seed: existing_install,
            run: zero_flip_switches_block_both_ways,
        },
        Scenario {
            name: "tier_typed_angle_text_steps_at_full_precision",
            seed: existing_install,
            run: typed_angle_text_steps_at_full_precision,
        },
        Scenario {
            name: "tier_guide_lock_blocks_offset_enter_and_keeps_selection",
            seed: existing_install,
            run: guide_lock_blocks_offset_enter,
        },
        Scenario {
            name: "verdict_show_waits_while_stale",
            seed: existing_install,
            run: verdict_show_waits_while_stale,
        },
        Scenario {
            name: "problem_banner_prefers_a_fresh_solve_failure",
            seed: existing_install,
            run: problem_banner_prefers_a_fresh_solve_failure,
        },
        Scenario {
            name: "builder_partner_list_is_height_bounded",
            seed: existing_install,
            run: builder_partner_list_is_height_bounded,
        },
        Scenario {
            name: "cut_mode_strip_fits_the_real_width",
            seed: existing_install,
            run: cut_mode_strip_fits_the_real_width,
        },
    ]
}

/// A refused move is resolved by the tier's identity, never by its old row.
///
/// Fails when the pending row is a bare index: after a remove or a reorder, "discard and load"
/// would load the wrong row or one past the end of the table.
fn pending_load_resolves_by_identity(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let draft = ui.global::<TierDraft>();
    // Known identity: the row it has now (moved from 2 to 4), or none when the tier is gone.
    ctx.expect(
        draft.invoke_target_row(2, true, 4, 6) == 4,
        "identity-follows-reorder",
        "a tier moved from row 2 to row 4 is not followed",
    );
    ctx.expect(
        draft.invoke_target_row(2, true, -1, 6) == -1,
        "identity-gone-drops-request",
        "a removed tier still resolves to a row",
    );
    ctx.expect(
        draft.invoke_target_row(2, true, 6, 6) == -1,
        "identity-out-of-table-drops-request",
        "a row past the end of the table resolves",
    );
    // No identity (the row was not in the identity list): the recorded row, if it still exists.
    ctx.expect(
        draft.invoke_target_row(2, false, -1, 6) == 2
            && draft.invoke_target_row(6, false, -1, 6) == -1
            && draft.invoke_target_row(-1, false, -1, 6) == -1,
        "index-only-request-stays-in-range",
        "a request without identity resolves outside the table",
    );
}

/// A move the dirty draft refused follows its tier through a remove and a reorder, and the
/// load that is confirmed afterwards loads that very tier.
///
/// The journey goes through the models' own callbacks (`remove_tier`, `move_tier`). The draft in
/// the way is a new tier's: a saved tier's refused change stops a remove and a move, a new
/// tier's draft waits through both. Fails when the request is a bare row: after removing a tier above it, the notice would still name that
/// row (`pending_load_index` stays 2) and "Discard Draft, Load" loads the neighbour or nothing.
fn pending_load_follows_remove_and_reorder(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let draft = ui.global::<TierDraft>();
    let identity_at = |row: usize| {
        editor
            .get_tier_form_identities()
            .row_data(row)
            .map(|s| s.to_string())
    };
    let before = tier_count(&ui);
    if !ctx.expect(
        before >= 4,
        "four-tiers",
        format!("the template has {before} tier(s), the journey needs 4"),
    ) {
        return;
    }
    let Some(target) = identity_at(2) else {
        ctx.expect(
            false,
            "identities-listed",
            "the tier identities are not listed",
        );
        return;
    };
    // A new tier's draft is never added by moving on, so the move to the third row raises the
    // notice.
    editor.invoke_begin_new_tier(false);
    pump(300);
    let typed = type_into(ctx, ANGLE_FIELD, "41");
    let clicked = click_tier_row(ctx.app, 3);
    ctx.expect(
        typed && clicked && draft.get_show_dirty_warning() && draft.get_pending_load_index() == 2,
        "refused-move-recorded",
        format!(
            "typed = {typed}, clicked = {clicked}, notice = {}, pending row = {}",
            draft.get_show_dirty_warning(),
            draft.get_pending_load_index()
        ),
    );
    // A tier above the target is removed: the target is row 1 now.
    editor.invoke_remove_tier(1);
    pump(500);
    ctx.expect(
        tier_count(&ui) + 1 == before
            && identity_at(1).as_deref() == Some(target.as_str())
            && draft.get_pending_load_index() == 1
            && draft.get_pending_load_identity() == target.as_str(),
        "pending-load-follows-remove",
        format!(
            "tiers {} of {before}, target now at {:?}, pending row {}, pending identity {:?}",
            tier_count(&ui),
            (0..tier_count(&ui)).find(|&row| identity_at(row).as_deref() == Some(target.as_str())),
            draft.get_pending_load_index(),
            draft.get_pending_load_identity()
        ),
    );
    // The target is moved one row later: the request keeps naming it.
    editor.invoke_move_tier(1, 1);
    pump(500);
    let row =
        (0..tier_count(&ui)).find(|&row| identity_at(row).as_deref() == Some(target.as_str()));
    ctx.expect(
        row.is_some_and(|row| {
            i32::try_from(row).is_ok_and(|row| row == draft.get_pending_load_index())
        }) && draft.get_pending_load_identity() == target.as_str(),
        "pending-load-follows-reorder",
        format!(
            "target at {row:?}, pending row {}",
            draft.get_pending_load_index()
        ),
    );
    // Confirming loads the tier the request was for.
    let label = format!(
        "Discard Draft, Load #{}",
        draft.get_pending_load_index() + 1
    );
    let confirm = driving::press(ctx.app, Control::named(&label));
    pump(400);
    let loaded =
        draft.get_loaded_tier_identity() == target.as_str() && draft.get_pending_load_index() < 0;
    ctx.expect(
        confirm.is_ok() && loaded,
        "confirm-loads-the-requested-tier",
        format!(
            "clicked {label:?}: {:?}, loaded identity {:?}, pending row {}",
            confirm.as_ref().err(),
            draft.get_loaded_tier_identity(),
            draft.get_pending_load_index()
        ),
    );
    if let Ok(credit) = confirm {
        credit.judge(loaded);
    }
    ctx.check_health("a waiting request through a remove and a move");
}

/// An error left by an earlier attempt does not outlive a save that is accepted, and the
/// accepted draft becomes the form's clean baseline.
///
/// Rust's `save_tier` clears the error on an accepted save itself (`clear_tier_form_error`), so this
/// pins the contract the baseline relies on (an accepted save leaves no error and a clean draft).
fn rejected_autosave_clears_stale_error(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_tier_form_error("left over from an earlier attempt".into());
    editor.set_tier_form_error_field("angle".into());
    let focused = focus_field(ctx, "Angle in Degrees");
    let typed = type_into(ctx, ANGLE_FIELD, "45");
    driving::stroke(ui.window(), Key::Return);
    pump(300);
    ctx.expect(
        focused && typed,
        "angle-field-reached",
        format!("field clicked = {focused}, typed = {typed}"),
    );
    ctx.expect(
        editor.get_tier_form_error().is_empty() && editor.get_tier_form_error_field().is_empty(),
        "accepted-save-clears-stale-error",
        format!(
            "after an accepted save the form still reports {:?} on {:?}",
            editor.get_tier_form_error(),
            editor.get_tier_form_error_field()
        ),
    );
    let draft = ui.global::<TierDraft>();
    ctx.expect(
        draft.get_loaded_angle_snapshot() == draft.get_tier_angle(),
        "accepted-save-is-the-new-baseline",
        format!(
            "after an accepted save the baseline reads {:?} but the field {:?}",
            draft.get_loaded_angle_snapshot(),
            draft.get_tier_angle()
        ),
    );
    ctx.check_health("stale tier form error");
}

/// Gives the text field labelled `label` the keyboard focus the way a screen reader does.
fn focus_field(ctx: &Ctx<'_>, label: &str) -> bool {
    ctx.app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .is_some_and(|field| {
            field.invoke_accessible_default_action();
            pump(150);
            true
        })
}

/// A concave draft survives leaving and re-entering the Tiers tab.
///
/// Fails when the draft lives in the inspector, which the remount re-creates blank.
fn concave_draft_survives_dock_remount(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let concave =
        driving::press(ctx.app, Control::named("More Ways to Add a Tier")).and_then(|menu| {
            menu.judge(ctx.app.main_view().has("Concave Tier"));
            driving::press(ctx.app, Control::named("Concave Tier"))
        });
    match concave {
        Ok(credit) => {
            pump(300);
            credit.judge(ctx.app.main_view().has("Add Concave Tier"));
        }
        Err(why) => {
            ctx.expect(
                false,
                "add-concave-opens",
                format!("the Concave Tier button was not found: {why}"),
            );
            return;
        }
    }
    let typed = type_into(ctx, text_field("Facet Name"), "Dish");
    ctx.expect(
        typed,
        "concave-name-typed",
        "the concave form's Facet Name field was not found",
    );
    let panel = ui.global::<ParametersModel>();
    panel.invoke_show_panel(1);
    pump(300);
    panel.invoke_show_panel(0);
    pump(400);
    ctx.expect(
        driving::field_text(ctx.app, text_field("Facet Name")).as_deref() == Some("Dish"),
        "concave-draft-kept-across-remount",
        format!(
            "after the remount the concave form's name reads {:?}, expected \"Dish\"",
            driving::field_text(ctx.app, text_field("Facet Name"))
        ),
    );
    ctx.check_health("concave draft remount");
}

/// How many tiers the table lists as crown tiers.
fn crown_rows(ui: &MainWindow) -> usize {
    let tiers = ui.global::<EditorModel>().get_tiers();
    (0..tiers.row_count())
        .filter(|&i| tiers.row_data(i).is_some_and(|row| row.block == "Crown"))
        .count()
}

/// Presses the flip button of tier `index` (the button reading its code); whether one was found.
fn press_flip(ctx: &Ctx<'_>, ui: &MainWindow, index: usize) -> bool {
    let Some(row) = ui.global::<EditorModel>().get_tiers().row_data(index) else {
        return false;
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
    let button = ctx
        .app
        .main_view()
        .by_label(&code)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Button));
    button.is_some_and(|button| {
        button.invoke_accessible_default_action();
        pump(400);
        true
    })
}

/// At exactly 0 degrees the flip moves the tier to the other block, and back.
///
/// The sign of the zero is the block: the flip must read the exact value, and write the opposite
/// sign each time, so two presses restore the design.
fn zero_flip_switches_block_both_ways(ctx: &mut Ctx<'_>) {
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
    editor.invoke_inline_set_angle(i32::try_from(index).unwrap_or(0), "0".into());
    pump(400);
    let crowns = crown_rows(&ui);
    ctx.expect(
        press_flip(ctx, &ui, index),
        "flip-first",
        "no flip button at 0 degrees",
    );
    let flipped = crown_rows(&ui);
    ctx.expect(
        flipped != crowns,
        "flip-changes-block",
        format!("the flip left {crowns} crown tiers as {flipped}"),
    );
    // The row may have moved with its block: look for the one flip button the table still shows.
    let again = (0..tier_count(&ui)).any(|i| press_flip(ctx, &ui, i) && crown_rows(&ui) == crowns);
    ctx.expect(
        again,
        "flip-back-restores-block",
        format!(
            "a second flip did not restore {crowns} crown tiers (now {})",
            crown_rows(&ui)
        ),
    );
    ctx.check_health("zero-angle flip both ways");
}

/// Up and the wheel step the typed text itself, at the precision it was typed.
///
/// The inline editor steps its draft with `SliderModel.stepped_angle_text`; a typed number must
/// step from what was typed (not from the rounded cell), and text that is not a number stays as
/// typed (answer empty).
fn typed_angle_text_steps_at_full_precision(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let slider = ui.global::<SliderModel>();
    let stepped = slider.invoke_stepped_angle_text("12.345".into(), 0.1);
    let value = stepped.parse::<f64>().unwrap_or(f64::NAN);
    ctx.expect(
        (value - 12.445).abs() < 1e-6,
        "typed-text-steps-from-typed-value",
        format!("12.345 stepped by 0.1 reads {stepped:?}"),
    );
    ctx.expect(
        slider
            .invoke_stepped_angle_text("1+x".into(), 0.1)
            .is_empty(),
        "non-number-text-is-not-stepped",
        "text that is not a number was stepped",
    );
}

/// Locks the tier table the way a guide step does: the guide is open on a step that allows nothing.
pub(super) fn lock_guide(ui: &MainWindow) {
    let guide = ui.global::<GuideModel>();
    guide.set_step_index(-1);
    guide.set_open(true);
}

pub(super) fn unlock_guide(ui: &MainWindow) {
    let guide = ui.global::<GuideModel>();
    guide.set_open(false);
    guide.set_step_index(0);
}

/// Enter in the Offset field is the Offset button: the guide gate holds it too, while the
/// selection itself (Ctrl-click, Shift-click, Space) stays open like an ordinary selection.
///
/// Fails when Enter offsets the selected tiers while the guide has locked the table.
fn guide_lock_blocks_offset_enter(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    lock_guide(&ui);
    // Selection is not an edit: ticking rows works under the lock, as clicking one does.
    editor.invoke_toggle_multi_select(0);
    editor.invoke_toggle_multi_select(1);
    pump(300);
    ctx.expect(
        editor.get_multi_selected_count() == 2,
        "selection-stays-open-under-lock",
        format!(
            "{} rows are ticked under the lock, expected 2",
            editor.get_multi_selected_count()
        ),
    );
    let before = (tier_angle(&ui, 0), tier_angle(&ui, 1));
    let focused = focus_field(ctx, "Offset in Degrees");
    let typed = type_into(ctx, text_field("Offset in Degrees"), "1");
    driving::stroke(ui.window(), Key::Return);
    pump(300);
    ctx.expect(
        focused && typed,
        "offset-field-reached",
        format!("field clicked = {focused}, typed = {typed}"),
    );
    ctx.expect(
        (tier_angle(&ui, 0), tier_angle(&ui, 1)) == before,
        "guide-lock-blocks-offset-enter",
        format!(
            "Enter offset the angles under the lock: {before:?} became {:?}",
            (tier_angle(&ui, 0), tier_angle(&ui, 1))
        ),
    );
    // The same Enter once the lock is gone applies the offset (the control of this check).
    unlock_guide(&ui);
    pump(300);
    let focused = focus_field(ctx, "Offset in Degrees");
    let held = driving::field_text(ctx.app, text_field("Offset in Degrees"));
    driving::stroke(ui.window(), Key::Return);
    let applied = wait_until(Duration::from_secs(10), || {
        (tier_angle(&ui, 0), tier_angle(&ui, 1)) != before
    });
    ctx.expect(
        focused && applied,
        "offset-enter-applies-when-unlocked",
        format!(
            "Enter in the Offset field changed nothing once the guide let go: focused {focused}, \
             the field held {held:?}, the toast reads {:?}",
            ui.get_toast_message()
        ),
    );
    ctx.check_health("guide-locked offset");
}

/// Whether the verdict popover's first Show button is enabled; `None` when it is not shown.
fn show_enabled(ctx: &Ctx<'_>) -> Option<bool> {
    ctx.app
        .main_view()
        .by_label("Show the Tier for Reason 1")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
        .map(|button| button.accessible_enabled().unwrap_or(true))
}

/// What a screen reader reads after the first Show button's name.
fn show_description(ctx: &Ctx<'_>) -> Option<String> {
    ctx.app
        .main_view()
        .by_label("Show the Tier for Reason 1")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
        .and_then(|button| button.accessible_description())
        .map(|text| text.to_string())
}

/// Activates the popover's first Show button the way a screen reader does.
fn press_show(ctx: &Ctx<'_>) {
    let button = ctx
        .app
        .main_view()
        .by_label("Show the Tier for Reason 1")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Button));
    if let Some(button) = button {
        button.invoke_accessible_default_action();
        pump(200);
    }
}

/// While the verdict is out of date its Show buttons wait (their row numbers belong to the
/// design the verdict was checked on).
///
/// Fails when Show stays active and selects whichever tier now sits on that row.
fn verdict_show_waits_while_stale(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let verdict = ui.global::<VerdictModel>();
    // A background verdict worker may overwrite the model between steps (forced state can lose to
    // the app's own verdict): the state is put back before every read and press.
    let assert_verdict = |stale: bool| {
        verdict.set_reasons(ModelRc::new(VecModel::from(vec![VerdictReasonData {
            level: 2,
            text: "A tier is wrong".into(),
            tier: 1,
            fix_label: "".into(),
            fix_hint: "".into(),
        }])));
        verdict.set_level(2);
        verdict.set_word("Problem".into());
        verdict.set_headline("One problem".into());
        verdict.set_stale(stale);
        pump(120);
    };
    assert_verdict(true);
    match driving::press(ctx.app, Control::named("Overall Verdict: Problem")) {
        Ok(credit) => {
            pump(300);
            assert_verdict(true);
            credit.judge(show_enabled(ctx).is_some());
        }
        Err(why) => {
            ctx.expect(
                false,
                "verdict-popover-opens",
                format!("the verdict badge was not found: {why}"),
            );
            return;
        }
    }
    let selected = ui.global::<EditorModel>().get_selected_tier_index();
    ctx.expect(
        show_enabled(ctx) == Some(false),
        "stale-verdict-show-is-inactive",
        "Show is active while the verdict is out of date",
    );
    assert_verdict(true);
    let described = show_description(ctx);
    ctx.expect(
        described.as_deref()
            == Some(
                "The design changed since this was checked. The verdict updates when the solve \
                 finishes.",
            ),
        "stale-verdict-show-says-why",
        format!("the stale Show reads {described:?}"),
    );
    assert_verdict(true);
    press_show(ctx);
    ctx.expect(
        ui.global::<EditorModel>().get_selected_tier_index() == selected,
        "stale-verdict-show-selects-nothing",
        "a stale Show changed the selection",
    );
    assert_verdict(false);
    ctx.expect(
        show_enabled(ctx) == Some(true),
        "fresh-verdict-show-is-active",
        "Show stays inactive after the verdict is current",
    );
}

/// An old verdict reason does not outrank a fresh solve failure in the problem banner.
///
/// Fails when the banner keeps the old reason's words and tier over "the solve failed".
fn problem_banner_prefers_a_fresh_solve_failure(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let verdict = ui.global::<VerdictModel>();
    let editor = ui.global::<EditorModel>();
    let banner = ui.global::<ProblemBannerState>();
    verdict.set_reasons(ModelRc::new(VecModel::from(vec![VerdictReasonData {
        level: 2,
        text: "An old reason".into(),
        tier: 1,
        fix_label: "".into(),
        fix_hint: "".into(),
    }])));
    verdict.set_stale(false);
    editor.set_solve_state(SolverState::Solved);
    pump(100);
    ctx.expect(
        banner.get_from_verdict() && banner.get_tier() == 1,
        "banner-reads-a-current-verdict",
        "a current Problem reason does not drive the banner",
    );
    editor.set_solve_state(SolverState::Failed);
    pump(100);
    ctx.expect(
        !banner.get_from_verdict() && banner.get_tier() == -1,
        "banner-prefers-solve-failure",
        format!(
            "with a failed solve the banner still reads the verdict's tier {}",
            banner.get_tier()
        ),
    );
    editor.set_solve_state(SolverState::Solved);
    verdict.set_stale(true);
    pump(100);
    ctx.expect(
        !banner.get_from_verdict(),
        "banner-ignores-stale-verdict",
        "a stale verdict still drives the banner",
    );
    verdict.set_stale(false);
    verdict.set_reasons(ModelRc::new(
        VecModel::from(Vec::<VerdictReasonData>::new()),
    ));
}

/// The merge-partner list shows at most five rows and scrolls to keep the picked one shown,
/// so Preview, Add and Cancel stay on a 480 px window with any number of partners.
fn builder_partner_list_is_height_bounded(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let rules = ui.global::<ControlRules>();
    ctx.expect(
        (rules.invoke_partner_list_height(12) - 130.0).abs() < 0.01
            && (rules.invoke_partner_list_height(2) - 52.0).abs() < 0.01,
        "partner-list-height-bounded",
        format!(
            "12 partners take {} px",
            rules.invoke_partner_list_height(12)
        ),
    );
    // The last of 12 partners, list at the top: scrolled so its row ends the view.
    let last = rules.invoke_partner_scroll_y(11, 0.0, 12);
    ctx.expect(
        (last + 182.0).abs() < 0.01,
        "last-partner-scrolls-into-view",
        format!("row 11 of 12 puts the list at {last}, expected -182"),
    );
    // Back to the first: the list returns to the top; a row already in view leaves it alone.
    ctx.expect(
        rules.invoke_partner_scroll_y(0, -182.0, 12).abs() < 0.01
            && (rules.invoke_partner_scroll_y(3, -52.0, 12) + 52.0).abs() < 0.01,
        "visible-or-first-partner-scroll",
        "the first partner did not scroll back, or a visible row moved the list",
    );
}

/// The step strip of Cut Mode counts the cells that fit the real width, so a run of cells never
/// lies over the marker after it, also on designs above 20 tiers.
fn cut_mode_strip_fits_the_real_width(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let rules = ui.global::<ControlRules>();
    // 720 px less padding: 230 px of text, 12 px gap, cells of 34 px (30 + 4 gap).
    ctx.expect(
        rules.invoke_fit_plain(620.0, 230.0) == 11 && rules.invoke_fit_plain(2000.0, 230.0) == 20,
        "plain-fit-follows-width",
        format!(
            "620 px fits {} cells, 2000 px fits {}",
            rules.invoke_fit_plain(620.0, 230.0),
            rules.invoke_fit_plain(2000.0, 230.0)
        ),
    );
    ctx.expect(
        rules.invoke_fit_marked(620.0, 230.0, 34.0) == 9
            && rules.invoke_fit_marked(2000.0, 230.0, 34.0) == 18,
        "marked-fit-leaves-room-for-the-marks",
        format!(
            "620 px with both marks fits {} cells",
            rules.invoke_fit_marked(620.0, 230.0, 34.0)
        ),
    );
    ctx.expect(
        rules.invoke_fit_plain(100.0, 230.0) == 3
            && rules.invoke_fit_marked(100.0, 230.0, 34.0) == 3,
        "strip-never-below-three-cells",
        "a very narrow strip shows fewer than three cells",
    );
    // The window follows the current step and never leaves the run.
    ctx.expect(
        rules.invoke_strip_start(0, 9, 30) == 0
            && rules.invoke_strip_start(15, 9, 30) == 11
            && rules.invoke_strip_start(29, 9, 30) == 21,
        "strip-window-follows-step",
        "the strip window does not centre on the step and stop at both ends",
    );
}
