//! An edit of the design's material ends a preview of another material.
//!
//! `a_material_edit_ends_the_preview` starts a "Preview as..." on a template design and drives
//! every way of editing the design's material through its own callback: the combo, a typed
//! index, a confirmed guess, an accepted suggestion and the explicit "use this material". A
//! pick that changes nothing and a refused one leave the preview alone.

use super::{
    super::{
        editor::{Card, show_edit_tab, template_design},
        main_window::{select_render_view, select_top_tab_model},
    },
    pump,
};
use crate::support::Ctx;
use pleochroma_cut::{
    BaselineModel, EditorModel, MainWindow, SolverState, ViewportModel, harness_support,
};
use pleochroma_editor::live_deltas::DeltaFigure;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The toast of a preview that an edit ended.
const FOLLOWS: &str = "The view follows the design's material again.";
/// The materials the edits and previews are picked from.
const MATERIALS: [&str; 6] = ["Ruby", "Spinel", "Topaz", "Quartz", "Zircon", "Emerald"];
const WAIT: Duration = Duration::from_secs(30);

/// The design's own traced material, as the editor publishes it.
fn design_material(ui: &MainWindow) -> String {
    ui.global::<ViewportModel>()
        .get_design_material_name()
        .to_string()
}

/// A material of [`MATERIALS`] that is neither the design's nor `taken`.
fn other_than(ui: &MainWindow, taken: &str) -> &'static str {
    let own = design_material(ui);
    MATERIALS
        .into_iter()
        .find(|name| *name != own && *name != taken)
        .unwrap_or(MATERIALS[0])
}

/// The Material combo's row of `name`.
fn combo_row(ui: &MainWindow, name: &str) -> i32 {
    let options = ui.global::<EditorModel>().get_material_combo_options();
    (0..options.row_count())
        .find(|&row| {
            options
                .row_data(row)
                .is_some_and(|option| option.as_str() == name)
        })
        .and_then(|row| i32::try_from(row).ok())
        .unwrap_or(-1)
}

/// The Brilliance text of the editor's figures card.
fn card_brilliance(ui: &MainWindow) -> String {
    let rows = ui.global::<BaselineModel>().get_card_open();
    (0..rows.row_count())
        .filter_map(|row| rows.row_data(row))
        .find(|row| row.name.as_str() == DeltaFigure::Brilliance.label())
        .map_or_default(|row| row.value.to_string())
}

/// Starts a preview of a material other than the design's and `taken`.
fn preview(ctx: &mut Ctx<'_>, ui: &MainWindow, taken: &str) -> bool {
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_preview_material_chosen(other_than(ui, taken).into());
    pump(400);
    ctx.expect(
        viewport.get_previewing(),
        "preview-started",
        "Preview as started no preview",
    )
}

/// The edit `what` ended the preview, said so since `mark` and put `material` into the picture.
fn expect_followed(ctx: &mut Ctx<'_>, ui: &MainWindow, what: &str, material: &str, mark: usize) {
    let viewport = ui.global::<ViewportModel>();
    let said = harness_support::messages_since(mark);
    ctx.expect(
        viewport.get_viewport_material_linked() && !viewport.get_previewing(),
        "preview-ended",
        format!("{what}: the view still previews another material"),
    );
    ctx.expect(
        ui.get_toast_visible() && said.last().is_some_and(|message| message.text == FOLLOWS),
        "preview-toast",
        format!("{what}: the messages read {said:?}"),
    );
    let render = harness_support::render_material().unwrap_or_default();
    ctx.expect(
        render.starts_with(&format!("{material}|")),
        "preview-picture",
        format!("{what}: the picture traces {render}"),
    );
}

/// Whether the end of a preview was said since `mark`.
fn told_follows(mark: usize) -> bool {
    harness_support::messages_since(mark)
        .iter()
        .any(|message| message.text == FOLLOWS)
}

/// The step `what` left the running preview alone and said nothing about it since `mark`.
fn expect_kept(ctx: &mut Ctx<'_>, ui: &MainWindow, what: &str, mark: usize) {
    let told = told_follows(mark);
    ctx.expect(
        ui.global::<ViewportModel>().get_previewing() && !told,
        "preview-kept",
        format!("{what}: the preview ended or was announced (announced: {told})"),
    );
}

pub(super) fn run(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the new design's first solve ends", WAIT, || {
        !editor.get_solve_running()
    });
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 1);
    combo_edits(ctx, &ui);
    other_routes(ctx, &ui);
    ctx.check_health("material edits during a preview");
}

/// The combo: a new material, the same again, a refused index and a typed index.
fn combo_edits(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let target = other_than(ui, "");
    if !preview(ctx, ui, target) {
        return;
    }
    let before = card_brilliance(ui);
    let apply = |row: i32| {
        editor.invoke_material_picked(row);
        pump(400);
    };
    let type_index = |index: &str| {
        let answer = editor.invoke_commit_ri_override(index.into());
        pump(400);
        answer
    };
    let mark = harness_support::message_mark();
    apply(combo_row(ui, target));
    expect_followed(ctx, ui, "a new material", target, mark);
    ctx.wait_for("the editor card rates the edited material", WAIT, || {
        card_brilliance(ui) != before
    });

    // Again, with no preview: nothing to end, nothing said.
    let mark = harness_support::message_mark();
    apply(combo_row(ui, target));
    ctx.expect(
        !told_follows(mark),
        "preview-toast-once",
        "a view that follows the design was told so again",
    );

    if !preview(ctx, ui, target) {
        return;
    }
    let mark = harness_support::message_mark();
    apply(editor.get_material_combo_index());
    expect_kept(ctx, ui, "the same pick", mark);
    let mark = harness_support::message_mark();
    let refusal = type_index("not an index");
    ctx.expect(
        !refusal.is_empty(),
        "index-refused",
        "a text that is no index was answered as applied",
    );
    expect_kept(ctx, ui, "a refused index", mark);
    let mark = harness_support::message_mark();
    let _ = type_index("1.70");
    expect_followed(ctx, ui, "a typed index", target, mark);
}

/// The confirmed guess, the accepted suggestion and the explicit "use this material".
fn other_routes(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();

    let guessed = other_than(ui, "");
    if preview(ctx, ui, guessed) {
        let mark = harness_support::message_mark();
        editor.invoke_set_material_from_guess(guessed.into());
        pump(400);
        expect_followed(ctx, ui, "a confirmed guess", guessed, mark);
    }
    // The same guess again edits nothing.
    if preview(ctx, ui, "") {
        let mark = harness_support::message_mark();
        editor.invoke_set_material_from_guess(guessed.into());
        pump(400);
        expect_kept(ctx, ui, "the same guess again", mark);
    }

    let suggested = other_than(ui, "");
    if preview(ctx, ui, suggested) {
        let mark = harness_support::message_mark();
        editor.set_material_suggestion_name(suggested.into());
        editor.invoke_material_suggestion_accept(suggested.into());
        pump(400);
        expect_followed(ctx, ui, "an accepted suggestion", suggested, mark);
    }
    if preview(ctx, ui, "") {
        let mark = harness_support::message_mark();
        editor.invoke_material_suggestion_accept(suggested.into());
        pump(400);
        expect_kept(ctx, ui, "the same suggestion again", mark);
    }

    // A refused explicit pick changes nothing, the preview included.
    let refused = other_than(ui, "");
    if preview(ctx, ui, refused) {
        let _fault = harness_support::refuse_next_material_apply();
        let mark = harness_support::message_mark();
        let code = editor.invoke_apply_named_material(refused.into(), 0.0);
        pump(400);
        ctx.expect(code == 2, "explicit-refused", format!("code {code}"));
        expect_kept(ctx, ui, "a refused pick", mark);
        ctx.expect_message(mark, "error", "the edit cannot be applied to this design");
    }

    own_material_again(ctx, ui);
}

/// "Use this material" with the design's own material only ends the preview: the design stays
/// solved.
fn own_material_again(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let own = design_material(ui);
    if !ctx.wait_for("the edited design reads solved", WAIT, || {
        !editor.get_solve_running() && editor.get_solve_state() == SolverState::Solved
    }) {
        return;
    }
    let _hold = harness_support::hold_auto_solve_off();
    if preview(ctx, ui, "") {
        let mark = harness_support::message_mark();
        let applied = editor.invoke_apply_named_material(own.as_str().into(), 0.0);
        pump(400);
        ctx.expect(applied == 0, "explicit-pick", format!("code {applied}"));
        expect_followed(ctx, ui, "using the design's own material", &own, mark);
        ctx.expect(
            editor.get_solve_state() == SolverState::Solved,
            "explicit-pick-solved",
            format!("the solve state reads {:?}", editor.get_solve_state()),
        );
    }
}
