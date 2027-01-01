//! The text the two figures cards copy, from real results.
//!
//! The view card's text is copied through `ViewportModel.copy_metrics`: the picture is a
//! library design's, over an unsaved editor design, so the card has figures of its own. What
//! is written here by hand are the states no real stone gives (a group that was not measured,
//! the Center of the stone); each is written and copied in one turn of the UI thread, so no
//! result can land in between. The editor's card is pressed, on the editor's own picture.

use super::{
    Scenario,
    aset_figures::set_interface,
    editor::solved_template,
    existing_install,
    live_figures_caption::{library_view, set_card_folded, set_head, wait_caption},
    main_window::{select_render_view, select_top_tab_model},
};
use crate::support::{
    Ctx, WindowView,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    BaselineModel, MainWindow, PleoLightKey, ViewportModel,
    harness_effects::judges::cards::{copied_card_problem, figure_row},
    harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model, ModelRc};
use std::time::Duration;

/// How long one evaluation of the figures may take in a debug build.
const WAIT: Duration = Duration::from_secs(60);
/// `LightingPreset::ALL` positions of the Light Tent and the Grading tray.
const LIGHT_TENT: i32 = 0;
const GRADING_TRAY: i32 = 1;
/// `ViewportModel.set_view` pose from the top.
const TOP: i32 = 1;
const CAPTION: &str = "Under the grading tray, head shadow 16\u{b0}";
const SCORED: &str = "Scored under the grading tray, head shadow 16\u{b0}";
const CENTER: [&str; 3] = [
    "\u{2022} Center Reflection: 31%",
    "\u{2022} Center Static: 22%",
    "\u{2022} Center Light Mix: 58",
];
/// The accessible name of a figures card: the whole card is its copy button.
const CARD_LABEL: &str = "Copy the Figures";
/// The figures a card copies a line for; Contrast only where the card has its row.
const COPIED: [&str; 6] = [
    "Brilliance",
    "Fire",
    "Scintillation",
    "Windowing",
    "Extinction",
    "Contrast",
];
/// A window wide and tall enough for every row of the open card.
const TALL: (u32, u32) = (2560, 1440);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_cards_copy_the_result_they_show",
            seed: existing_install,
            run: copies_what_is_shown,
        },
        Scenario {
            name: "the_editor_card_copies_the_figures_it_shows",
            seed: existing_install,
            run: copies_the_editor_card,
        },
    ]
}

/// Presses the view card's copy callback and returns what reached the clipboard, `None` when
/// nothing did.
fn copy(viewport: &ViewportModel<'_>) -> Option<String> {
    let _ = harness_support::take_clipboard_writes();
    viewport.invoke_copy_metrics();
    let mut copied: Vec<String> = Vec::new();
    if !wait_until(Duration::from_secs(5), || {
        copied.extend(harness_support::take_clipboard_writes());
        !copied.is_empty()
    }) {
        return None;
    }
    copied.pop()
}

/// [`copy`], with the finding `copy-nothing` when nothing reached the clipboard.
pub(super) fn copy_or_report(ctx: &mut Ctx<'_>, viewport: &ViewportModel<'_>) -> Option<String> {
    let text = copy(viewport);
    ctx.expect(
        text.is_some(),
        "copy-nothing",
        "nothing reached the clipboard",
    );
    text
}

fn expect_text(ctx: &mut Ctx<'_>, check: &str, shown: &str, wanted: &str) {
    ctx.expect(
        shown == wanted,
        check,
        format!("copied {shown:?}, wanted {wanted:?}"),
    );
}

/// The start of the light line, from the legend cells a card draws.
fn light_start(keys: &ModelRc<PleoLightKey>) -> String {
    let value = |index| {
        keys.row_data(index)
            .map_or_else(String::new, |key| key.value.to_string())
    };
    format!(
        "Light: Brilliance {} % \u{b7} Glare {} % \u{b7} Head shadow {} % \u{b7} \
         Leak {} % \u{b7} Dark sky ",
        value(0),
        value(1),
        value(2),
        value(3),
    )
}

/// The first lines of `text`: the heading, the scored line and Brilliance as the card holds
/// it; and the light line right after Contrast.
fn expect_head(ctx: &mut Ctx<'_>, viewport: &ViewportModel<'_>, text: &str, scored: &str) {
    let lines: Vec<&str> = text.lines().collect();
    let brilliance = format!("\u{2022} Brilliance: {:.1}%", viewport.get_brilliance_pct());
    let wanted = [
        "Optical Metrics:".to_owned(),
        format!("\u{2022} {scored}"),
        brilliance,
    ];
    ctx.expect(
        lines.len() > 3 && lines[..3] == wanted,
        "copy-head",
        format!("copied {text:?}, wanted to start with {wanted:?}"),
    );
    let light = format!(
        "\u{2022} {}",
        light_start(&viewport.get_figures_light().keys)
    );
    let at = lines.iter().position(|line| line.starts_with(&light));
    ctx.expect(
        at.and_then(|at| at.checked_sub(1))
            .is_some_and(|at| lines[at].starts_with("\u{2022} Contrast: ")),
        "copy-light",
        format!("no line {light:?} after Contrast in {text:?}"),
    );
}

fn copies_what_is_shown(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_lighting_changed(GRADING_TRAY);
    set_head(&ui, 16.0);
    viewport.invoke_set_view(TOP);
    ctx.wait_for("the table-up figures", WAIT, || {
        viewport.get_figures_table_up()
    });
    if !wait_caption(ctx, &ui, CAPTION) {
        return;
    }
    set_interface(ctx, false);
    center_and_interface(ctx, &viewport);
    other_material(ctx, &ui);
    missing_groups(ctx, &viewport);
}

/// Advanced copies the three Center lines last; Simple copies the same text without them.
fn center_and_interface(ctx: &mut Ctx<'_>, viewport: &ViewportModel<'_>) {
    viewport.set_center_stone(viewport.get_figures_stone());
    viewport.set_center_reflection_pct(31.0);
    viewport.set_center_static_pct(22.0);
    viewport.set_center_light_mix(58.0);
    let Some(advanced) = copy_or_report(ctx, viewport) else {
        return;
    };
    expect_head(ctx, viewport, &advanced, SCORED);
    let lines: Vec<&str> = advanced.lines().collect();
    ctx.expect(
        lines.ends_with(&CENTER),
        "copy-center",
        format!("the Center lines are not last in {advanced:?}"),
    );
    set_interface(ctx, true);
    let without = lines[..lines.len().saturating_sub(CENTER.len())].join("\n");
    if let Some(simple) = copy_or_report(ctx, viewport) {
        expect_text(ctx, "copy-simple", &simple, &without);
    }
    set_interface(ctx, false);
}

/// A press on the editor's card copies the standard's line, every figure the card shows, in
/// its order, and the light of its budget.
fn copies_the_editor_card(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 1);
    ctx.app.set_size(TALL.0, TALL.1);
    pump(300);
    let baseline = ui.global::<BaselineModel>();
    if !ctx.wait_for("the editor card has figures", WAIT, || {
        !baseline.get_card_copy().is_empty() && pleochroma_cut::gui::harness_baseline_at_rest()
    }) {
        return;
    }
    set_card_folded(ctx, false);
    let view = ctx.app.main_view();
    let Some(card) = view.by_label(CARD_LABEL).into_iter().next() else {
        ctx.expect(false, "editor-copy-card", "the editor's card is not on screen");
        return;
    };
    let labels = WindowView::subtree("EditFigures", card, view.size).labels();
    let Some(rows) = shown_rows(ctx, &baseline, &labels) else {
        return;
    };
    press_and_compare(ctx, &baseline, &rows);
}

/// The labels of the card's rows that are copied, in the card's order. A finding for each one
/// that is missing, and `None` then.
fn shown_rows<'a>(
    ctx: &mut Ctx<'_>,
    baseline: &BaselineModel<'_>,
    labels: &'a [String],
) -> Option<Vec<&'a str>> {
    let names: Vec<String> = baseline
        .get_card_open()
        .iter()
        .map(|row| row.name.to_string())
        .collect();
    let mut complete = true;
    for name in COPIED {
        complete &= ctx.expect(
            name == "Contrast" || names.iter().any(|shown| shown == name),
            "editor-copy-row",
            format!("the card has no {name} row: {names:?}"),
        );
    }
    let mut rows = Vec::new();
    for name in names.iter().filter(|name| COPIED.contains(&name.as_str())) {
        let row = figure_row(labels, name);
        complete &= ctx.expect(
            row.is_some(),
            "editor-copy-row",
            format!("no label gives the {name} row a value: {labels:?}"),
        );
        rows.extend(row);
    }
    complete.then_some(rows)
}

/// Presses the card and compares what reached the clipboard with what it shows.
fn press_and_compare(ctx: &mut Ctx<'_>, baseline: &BaselineModel<'_>, rows: &[&str]) {
    let light = light_start(&baseline.get_card_light().keys);
    let _ = harness_support::take_clipboard_writes();
    let credit = match driving::press(ctx.app, Control::named(CARD_LABEL)) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            return;
        }
    };
    let mut copied: Vec<String> = Vec::new();
    if !ctx.wait_for("the clipboard has a text", Duration::from_secs(5), || {
        copied.extend(harness_support::take_clipboard_writes());
        !copied.is_empty()
    }) {
        credit.failed();
        return;
    }
    let text = copied.pop().unwrap_or_default();
    let problem = copied_card_problem(&text, SCORED, rows, &light);
    let seen = problem.is_none();
    if let Some(problem) = problem {
        ctx.expect(false, "editor-copy", problem);
    }
    credit.judge(seen);
}

/// A lighting that has no result yet changes nothing in the text; another material names
/// itself and brings its own light.
fn other_material(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    let Some(before) = copy_or_report(ctx, &viewport) else {
        return;
    };
    // Chosen, and no turn of the event loop in between: the card still shows the tray's result.
    let _ = harness_support::take_clipboard_writes();
    viewport.invoke_lighting_changed(LIGHT_TENT);
    if let Some(held) = copy_or_report(ctx, &viewport) {
        expect_text(ctx, "copy-of-the-shown-result", &held, &before);
    }
    viewport.invoke_lighting_changed(GRADING_TRAY);
    pump(300);
    let own = viewport.get_traced_material_name().to_string();
    let other = if own == "Ruby" { "Spinel" } else { "Ruby" };
    let ending = format!(", shown as {other}");
    viewport.invoke_library_material_chosen(other.into());
    if !wait_caption(ctx, ui, &format!("{CAPTION}{ending}")) {
        return;
    }
    if let Some(text) = copy_or_report(ctx, &viewport) {
        expect_head(ctx, &viewport, &text, &format!("{SCORED}{ending}"));
    }
}

/// What was not measured gets no line, a measured zero gets one, and a card without a
/// measurement copies nothing.
fn missing_groups(ctx: &mut Ctx<'_>, viewport: &ViewportModel<'_>) {
    viewport.set_brilliance_pct(0.0);
    viewport.set_figures_fire_measured(false);
    viewport.set_figures_scintillation_measured(false);
    viewport.set_contrast(-1.0);
    viewport.set_figures_light_line("".into());
    viewport.set_aset_copy_text("".into());
    viewport.set_center_stone("".into());
    let text = copy_or_report(ctx, viewport);
    let wanted = format!(
        "Optical Metrics:\n\u{2022} {}\n\u{2022} Brilliance: 0.0%\n\u{2022} Windowing: {:.1}%\n\
         \u{2022} Extinction: {:.1}%",
        viewport.get_figures_scored_line(),
        viewport.get_windowing_pct(),
        viewport.get_extinction_pct(),
    );
    if let Some(text) = text {
        expect_text(ctx, "copy-without-groups", &text, &wanted);
    }
    viewport.set_figures_measured(false);
    let _ = harness_support::take_clipboard_writes();
    viewport.invoke_copy_metrics();
    pump(300);
    ctx.expect(
        harness_support::take_clipboard_writes().is_empty(),
        "copy-unmeasured",
        "figures were copied from a card without a measurement",
    );
}
