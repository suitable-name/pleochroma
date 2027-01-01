//! Scenarios: the one sentence under the figures of the editor's card, as drawn.
//!
//! A design without a solid, a change of material and "Measure Tilt" on an unsolved design go
//! through the app's own paths; the sentence is read from the card's text element, open and
//! folded, in Simple and in Advanced.

use super::{
    Scenario,
    aset_figures::set_interface,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    live_figures_caption::set_card_folded,
    main_window::{select_render_view, select_top_tab_model},
};
use crate::support::{
    Ctx,
    app::{DEFAULT_SIZE, pump},
    driving,
};
use pleochroma_cut::{
    BaselineModel, EditorModel, MainWindow, harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::native::{DesignExtras, design_to_string};
use slint::ComponentHandle;
use std::{fs, time::Duration};
use uiprobe::view::WindowView;

/// The card's text element of the sentence.
const NOTE: &str = "FigureNote::note_text";
const NO_STONE: &str = "This design gives no stone, so there are no figures.";
const RESCORED: &str = "Baseline re-scored for Quartz.";
const SOLVE_FIRST: &str = "Solve the design first, then measure the tilt.";
const BASELINE_NO_STONE: &str = "The Baseline gives no stone, so there is nothing to compare with.";
/// A window height at which the card starts open.
const TALL: u32 = 1800;
const WAIT: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let scenario = |name, run| Scenario {
        name,
        seed: existing_install,
        run,
    };
    vec![
        scenario(
            "the_card_says_why_a_design_without_a_solid_has_no_figures",
            no_solid,
        ),
        scenario("a_baseline_without_a_stone_hides_no_figure", repaired),
        scenario(
            "the_card_says_the_baseline_was_rescored_for_a_while",
            rescored,
        ),
        scenario(
            "measure_tilt_on_an_unsolved_design_is_answered",
            unsolved_tilt,
        ),
    ]
}

/// The sentence the card draws, if it draws one.
fn drawn(ui: &MainWindow) -> Option<String> {
    WindowView::of("MainWindow", ui)
        .find_id(NOTE)
        .ok()
        .and_then(|text| text.accessible_label())
        .map(|label| label.to_string())
}

fn expect_drawn(ctx: &mut Ctx<'_>, wanted: Option<&str>, step: &str) {
    pump(200);
    let shown = drawn(ctx.app.ui());
    ctx.expect(
        shown.as_deref() == wanted,
        "card-note",
        format!("{step}: the card draws {shown:?}, wanted {wanted:?}"),
    );
}

/// A design from a template, solved and scored, with its card in a tall window.
fn open_card(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the new design's first solve ends", WAIT, || {
        !editor.get_solve_running()
    });
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 1);
    ctx.app.set_size(DEFAULT_SIZE.0, TALL);
    let baseline = ui.global::<BaselineModel>();
    ctx.wait_for("the card holds figures", WAIT, || {
        !baseline.get_card_copy().is_empty()
    });
    // A picture this narrow starts with the card folded, where a card with figures says nothing.
    set_card_folded(ctx, false);
    pump(200);
    Some(ui)
}

/// Opens the template with its rough lifted above the table, which solves and encloses no
/// solid, and waits until the card says so.
fn open_no_solid(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = open_card(ctx)?;
    let lifted = harness_support::editor_design().and_then(|mut design| {
        let solved = design.solve().ok()?;
        design.preform_y_offset = solved.first()?.mast + design.preform.depth;
        design_to_string(&design, None, &DesignExtras::default()).ok()
    });
    let path = ctx.scratch_file("no-solid.psdd");
    let written = lifted.is_some_and(|text| fs::write(&path, text).is_ok());
    if !ctx.expect(written, "no-solid-file", "the design could not be written") {
        return None;
    }
    let editor = ui.global::<EditorModel>();
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    pump(200);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    ctx.wait_for("the card says why it has no figures", WAIT, || {
        drawn(&ui).as_deref() == Some(NO_STONE)
    });
    Some(ui)
}

/// A design without a solid: the card says why, open and folded, Advanced and Simple. Fails
/// when no sentence is drawn, when the folded card hides the reason or when Simple drops it.
fn no_solid(ctx: &mut Ctx<'_>) {
    if open_no_solid(ctx).is_none() {
        return;
    }
    expect_drawn(ctx, Some(NO_STONE), "Advanced, open");
    if set_card_folded(ctx, true) {
        expect_drawn(ctx, Some(NO_STONE), "Advanced, folded");
    }
    set_interface(ctx, true);
    expect_drawn(ctx, Some(NO_STONE), "Simple, folded");
    set_card_folded(ctx, false);
    expect_drawn(ctx, Some(NO_STONE), "Simple, open");
    set_interface(ctx, false);
    ctx.check_health("figures card of a design without a solid");
}

/// Expects the card to draw the design's figures with no change and no comparison title.
fn expect_alone(ctx: &mut Ctx<'_>, title: &str, step: &str) {
    let view = ctx.app.main_view();
    let rows: Vec<String> = view
        .labels()
        .into_iter()
        .filter(|label| label.starts_with("Brilliance "))
        .collect();
    let alone = !rows.is_empty() && rows.iter().all(|row| !row.contains("change"));
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        alone && view.has(title) && !view.has("VS BASELINE"),
        "card-figures-alone",
        format!(
            "{step}: rows {rows:?}, wanted them under {title:?} without a change; the sentence is \
             {:?}, the design is {:?} ({:?}), the toast reads {:?}",
            ui.global::<BaselineModel>().get_note(),
            editor.get_solve_state(),
            editor.get_status_text(),
            ui.get_toast_message()
        ),
    );
}

/// The design without a solid, repaired: its figures show although its Baseline has none.
/// Fails when the card keeps its dashes, claims a change or a comparison, or talks about the
/// Baseline in Simple.
fn repaired(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_no_solid(ctx) else {
        return;
    };
    ui.global::<EditorModel>().invoke_commit_preform(
        -1,
        "".into(),
        "".into(),
        "".into(),
        "0".into(),
    );
    ctx.wait_for("the repaired design is scored", WAIT, || {
        drawn(&ui).as_deref() == Some(BASELINE_NO_STONE)
    });
    expect_alone(ctx, "FIGURES", "Advanced");
    set_interface(ctx, true);
    expect_drawn(ctx, None, "Simple");
    expect_alone(ctx, "FACE-UP", "Simple");
    set_interface(ctx, false);
    ctx.check_health("figures card beside a Baseline without a stone");
}

/// A change of material re-scores the Baseline: said in Advanced, left out of Simple, gone
/// after six seconds. Fails when nothing is drawn, when Simple talks about the Baseline or
/// when the sentence stays.
fn rescored(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_card(ctx) else {
        return;
    };
    // The design and its Baseline are scored before the material changes.
    let baseline = ui.global::<BaselineModel>();
    ctx.wait_for("the card compares with the Baseline", WAIT, || {
        baseline.get_card_compared() && drawn(&ui).is_none()
    });
    ui.global::<EditorModel>()
        .invoke_set_material_from_guess("Quartz".into());
    ctx.wait_for("the Baseline is re-scored", WAIT, || {
        drawn(&ui).as_deref() == Some(RESCORED)
    });
    set_interface(ctx, true);
    expect_drawn(ctx, None, "Simple");
    set_interface(ctx, false);
    expect_drawn(ctx, Some(RESCORED), "Advanced, still within its time");
    ctx.wait_for("the sentence goes", Duration::from_secs(10), || {
        drawn(&ui).is_none()
    });
    expect_drawn(ctx, None, "after six seconds");
}

/// Presses Baseline > Measure Tilt and waits for the message with the refusal.
fn measure_tilt(ctx: &mut Ctx<'_>) {
    let mark = harness_support::message_mark();
    let menu = driving::press(ctx.app, Control::named("Baseline"));
    let pressed = menu.and_then(|credit| {
        credit.judge(ctx.app.main_view().has("Baseline Menu"));
        driving::press(ctx.app, Control::named("Measure Tilt"))
    });
    ctx.expect(
        pressed.is_ok(),
        "card-note",
        format!(
            "Baseline > Measure Tilt was not found: {:?}",
            pressed.as_ref().err()
        ),
    );
    let answered = ctx.expect_message(mark, "info", SOLVE_FIRST);
    if let Ok(credit) = pressed {
        credit.judge(answered);
    }
}

/// Measure Tilt on an unsolved design: on the card and as a toast, and the toast alone while
/// the card is folded. Fails when the press shows nothing or the sentence stays.
fn unsolved_tilt(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_card(ctx) else {
        return;
    };
    pump(1500);
    let editor = ui.global::<EditorModel>();
    editor.set_auto_solve_budget_ms(0);
    pump(100);
    editor.invoke_nudge_angle(0, 0.1);
    pump(300);
    measure_tilt(ctx);
    expect_drawn(ctx, Some(SOLVE_FIRST), "open");
    ctx.wait_for("the sentence goes", Duration::from_secs(10), || {
        drawn(&ui).is_none()
    });
    set_card_folded(ctx, true);
    measure_tilt(ctx);
    expect_drawn(ctx, None, "folded with figures: the toast answers");
    set_card_folded(ctx, false);
    ctx.check_health("figures card after a refused tilt measurement");
}
