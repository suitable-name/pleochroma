//! The whole window from a first start: the layout is stored only once the cutter changes it,
//! and what the program folds or clamps by itself is not stored.

use super::{ROOMY, design, handle, move_to, press_at, release_at};
use crate::support::{
    Ctx,
    app::{pump, settle, wait_until},
    driving,
};
use pleochroma_cut::{
    EditorModel, PreferencesModel, UpdateModel, harness_routes::control::Control, harness_support,
};
use slint::ComponentHandle;
use std::{fs, time::Duration};

/// The height of the inspector on a first start.
const FIRST_HEIGHT: f64 = 380.0;

/// The `[settings]` table on disk; `None` while there is no readable file.
fn stored() -> Option<toml::Table> {
    let text = fs::read_to_string(harness_support::settings_path()).ok()?;
    let document: toml::Table = toml::from_str(&text).ok()?;
    document.get("settings")?.as_table().cloned()
}

pub(super) fn stored_flag(key: &str) -> bool {
    stored().and_then(|table| table.get(key).and_then(toml::Value::as_bool)) == Some(true)
}

pub(super) fn stored_number(key: &str) -> Option<f64> {
    stored()?.get(key)?.as_float()
}

fn near(value: Option<f64>, expected: f64) -> bool {
    value.is_some_and(|value| (value - expected).abs() < 0.5)
}

/// Lets the settings writer finish: longer than its quiet time. Nothing is waited for, so
/// `settle` lets the real time run out without a finding.
pub(super) fn let_the_writer_finish() {
    pump(700);
    settle(1500);
}

fn expect_untouched(ctx: &mut Ctx<'_>, step: &str) {
    let_the_writer_finish();
    ctx.expect(
        !stored_flag("editor_layout_touched"),
        "layout-untouched",
        format!("{step}: the layout is stored as touched"),
    );
}

/// Drags the panel's handle 40 px to the left and waits until the file holds the wider panel.
fn widen(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let Some(bar) = handle(ctx.app, true) else {
        return ctx.expect(false, "split-handle", "no upright handle");
    };
    let (at, size) = (bar.absolute_position(), bar.size());
    let (x, y) = (at.x + 4.0, at.y + size.height / 2.0);
    let wider = f64::from(ui.global::<EditorModel>().get_dock_width()) + 40.0;
    press_at(&ui, x, y);
    move_to(&ui, x - 40.0, y);
    release_at(&ui, x - 40.0, y);
    let kept = wait_until(Duration::from_secs(5), || {
        stored_flag("editor_layout_touched") && near(stored_number("editor_dock_width"), wider)
    });
    ctx.expect(
        kept,
        "layout-drag-kept",
        format!(
            "the file holds the width {:?}, expected {wider}",
            stored_number("editor_dock_width")
        ),
    )
}

/// Answers one visible first-run question and proves the real answer settled.
fn answer_first_run(
    ctx: &mut Ctx<'_>,
    label: &str,
    done: impl FnMut() -> bool,
) -> bool {
    let credit = match driving::press(ctx.app, Control::named(label)) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "layout-first-run-question", why),
    };
    let answered = ctx.wait_for(label, Duration::from_secs(5), done);
    credit.judge(answered);
    answered
}

/// Starts with the genuine first-run profile and answers both questions before opening a template.
fn dismiss_first_run(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let preferences = ui.global::<PreferencesModel>();
    let update = ui.global::<UpdateModel>();
    ctx.expect(
        preferences.get_first_run_tour_pending() && update.get_consent_pending(),
        "layout-first-run-pending",
        "the Welcome and the New Versions questions must both be pending",
    ) && answer_first_run(ctx, "Not Now", || !preferences.get_first_run_tour_pending())
        && answer_first_run(ctx, "Don't Check", || !update.get_consent_pending())
}

pub(super) fn a_drag_and_a_header_click_are_kept_and_a_lesson_is_not(ctx: &mut Ctx<'_>) {
    if !dismiss_first_run(ctx) || !design(ctx) {
        return;
    }
    expect_untouched(ctx, "a first start with a template");
    ctx.app.set_size(1100, ROOMY.1);
    pump(600);
    ctx.app.set_size(ROOMY.0, ROOMY.1);
    pump(600);
    expect_untouched(ctx, "a narrower window and back");

    if !widen(ctx) {
        return;
    }
    ctx.expect(
        near(stored_number("editor_inspector_height"), FIRST_HEIGHT),
        "layout-first-change",
        format!(
            "the file holds the height {:?}",
            stored_number("editor_inspector_height")
        ),
    );

    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let pressed = driving::press(ctx.app, Control::named("INSPECTOR"));
    let folded = editor.get_inspector_collapsed();
    let unpressed = pressed.map(|credit| credit.judge(folded)).err();
    ctx.expect(
        unpressed.is_none() && folded,
        "layout-header-fold",
        format!("the header did not fold the inspector: {unpressed:?}"),
    );
    // What "Add Tier", a lesson and "Show Me Where" do.
    editor.invoke_show_tier_form();
    pump(300);
    ctx.expect(
        !editor.get_inspector_collapsed(),
        "layout-program-unfold",
        "the inspector stayed folded",
    );
    if !widen(ctx) {
        return;
    }
    ctx.expect(
        stored_flag("editor_inspector_collapsed"),
        "layout-fold-kept",
        "the unfolding by the program was stored",
    );
    ctx.check_health("layout from a first start");
}
