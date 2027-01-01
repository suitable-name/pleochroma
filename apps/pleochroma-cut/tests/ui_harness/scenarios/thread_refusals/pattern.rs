//! Scenario: the threads of the Color Pattern window, refused. Each says why where the picture or
//! the color is missing, and the next edit or view switch works.

use super::{
    super::editor::{Card, template_design},
    CAUSE, STEP_BOUND, Scenario, existing_install,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{ColorPatternModel, MessageModel, harness_support};
use slint::{ComponentHandle, Model};

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_refused_pattern_thread_is_told_and_the_next_edit_works",
        seed: existing_install,
        run: refused_pattern_threads,
    }]
}

/// The stage's render, outline and two pictures, then the picker's pictures and its solve. The
/// app is restarted first: a worker that runs already is not started again.
fn refused_pattern_threads(ctx: &mut Ctx<'_>) {
    if !ctx.restart("a fresh Color Pattern window", || Ok(()))
        || !template_design(ctx, Card::First)
    {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let render = harness_support::refuse_next_thread("color-pattern-preview");
    let outline = harness_support::refuse_next_thread("color-pattern-outline");
    let inset = harness_support::refuse_next_thread("color-pattern-inset");
    harness_support::open_color_pattern_window(&ui);
    let Some(window) = harness_support::color_pattern_window() else {
        ctx.expect(false, "refused-thread-pattern", "the window did not open");
        return;
    };
    let model = window.global::<ColorPatternModel>();
    pump(400);
    if !ctx.wait_for("the refused stage threads are told", STEP_BOUND, || {
        model.get_render_notice().contains(CAUSE)
    }) {
        return;
    }
    ctx.expect(
        render.reached() && outline.reached() && inset.reached(),
        "refused-thread-taken",
        "a stage thread was not asked for",
    );

    let main = harness_support::refuse_next_thread("color-pattern-slice");
    model.invoke_view_changed(1);
    pump(400);
    ctx.expect(
        main.reached() && model.get_render_notice().contains(CAUSE),
        "refused-thread-taken",
        format!("the slice: {}", model.get_render_notice()),
    );
    model.invoke_view_changed(0);
    pump(400);
    if !ctx.wait_for("the next view switch draws the stage", STEP_BOUND, || {
        model.get_preview_image().size().width > 0
            && model.get_inset_image().size().width > 0
            && model.get_render_notice().is_empty()
    }) {
        return;
    }

    picker_rows(ctx, &window.global::<MessageModel>(), &model);
    model.invoke_cancel();
    pump(300);
    model.invoke_discard_confirmed();
    pump(300);
    ctx.check_health("refused Color Pattern threads");
}

fn picker_rows(ctx: &mut Ctx<'_>, message: &MessageModel<'_>, model: &ColorPatternModel<'_>) {
    const PICTURE_ERROR: &str =
        "The pictures of the gallery and the color picker could not be drawn: the worker thread could not be created (refused by the UI harness).";
    let Some(slot) = model.get_color_tiles().row_data(0).map(|tile| tile.slot) else {
        ctx.expect(false, "refused-thread-pattern", "the layer has no color tile");
        return;
    };
    let mark = harness_support::message_mark();
    let pictures = harness_support::refuse_next_thread("color-pattern-pictures");
    let solve = harness_support::refuse_next_thread("color-pattern-solve");
    model.invoke_open_picker(slot);
    pump(100);
    ctx.expect(
        pictures.reached() && message.get_kind() == "error" && message.get_text() == PICTURE_ERROR,
        "refused-thread-taken",
        format!("the picker's pictures: {}", message.get_text()),
    );
    super::expect_exact_message(ctx, mark, "error", PICTURE_ERROR);
    // Opening the picker requests its first solve, before any edited hue.
    if !ctx.wait_for("the first picker solve is refused and stops", STEP_BOUND, || {
        solve.reached()
            && model.get_picker_open()
            && !model.get_picker_solving()
            && model.get_picker_result_text() == "This color could not be worked out. Pick another one."
    }) {
        return;
    }
    drop(solve);
    let initial_hue = model.get_picker_h();
    let previous_plane = model.get_picker_plane();
    let hue = if initial_hue < 180.0 { 210.0_f32 } else { 40.0 };
    model.invoke_picker_lch_changed(47.0, 55.0, hue);
    if ctx.wait_for("the next hue draws its plane and solves that color", STEP_BOUND, || {
        model.get_picker_open()
            && (model.get_picker_h() - hue).abs() < f32::EPSILON
            && model.get_picker_plane().size().width > 0
            && model.get_picker_plane() != previous_plane
            && !model.get_picker_solving()
            && model.get_picker_result_text().starts_with("In the stone at")
    }) {
        model.invoke_picker_cancelled();
    }
}
