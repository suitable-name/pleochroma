//! Scenarios: the block "Where the light goes" on the two figures cards.
//!
//! The view card is fed the block the production bridge would build
//! (`pleochroma_editor::rating::figure_readout` and `gui::light_rows::pleo_light`); the
//! editor card shows what the app itself rates for a real design.

use super::{
    Scenario,
    aset_figures::{
        baseline_cells, feed_open, open_card_view, open_live_card, set_interface,
        show_baseline_cells,
    },
    editor::{Card, expect_template_replacement, show_edit_tab},
    existing_install,
    live_figures_caption::set_card_folded,
    main_window::{select_render_view, select_top_tab_model},
    tooltips,
};
use crate::support::{
    Ctx, ElementHandle, WindowView,
    app::{DEFAULT_SIZE, pump, settle, wait_until},
    driving,
};
use pleochroma::color::metrics::{ActiveEnergy, HeadLadder, LightBudget};
use pleochroma_cut::{
    BaselineModel, EditorModel, MainWindow, PleoLightState, ViewportModel,
    gui::light_rows::pleo_light,
    harness_effects::judges::{
        light_bar::{Span, bar_problems},
        light_block::absent_block_problem,
    },
    harness_routes::control::Control,
    harness_support,
};
use pleochroma_editor::rating::{LightBlock, MeasuredView, figure_readout};
use slint::{ComponentHandle, LogicalPosition, Model, platform::WindowEvent};
use std::time::Duration;
use uiprobe::AccessibleRole;

const HEADING: &str = "Where the light goes";
const ZONES_TITLE: &str = "ZONES (ASET-STYLE)";
const CARD_LABEL: &str = "Copy the Figures";
const UNFOLD_LABEL: &str = "Show Figures";
const FOLD_LABEL: &str = "Fold Figures";
const HELP_LABEL: &str = "How these figures are measured";
/// The mouse button at the bottom left of the picture.
const GESTURES_LABEL: &str = "Gestures";
/// The description of the marked cell of the distance row.
const MARKED: &str = "scored at this angle";
/// A window height at which the open view card shows all of its blocks.
const TALL: u32 = 1800;
const SHARES: [f32; 4] = [44.0, 19.0, 16.0, 21.0];
const SPLIT: &str = "Dark = Leak 9 % + Lost 12 %";
/// Six shares that add up to 100; the fifth rounds to 0.0, the sixth to 0.1.
const BUDGET: [f32; 6] = [40.0, 5.0, 20.0, 34.9, 0.04, 0.06];
const BAR_PARTS: [&str; 6] = [
    "LightBar::brilliance_part",
    "LightBar::glare_part",
    "LightBar::head_part",
    "LightBar::leak_part",
    "LightBar::dark_sky_part",
    "LightBar::unresolved_part",
];
/// The five cells of the ladder of [`ladder`], as their accessible labels read.
const CELLS: [&str; 5] = [
    "No head 50.0 %",
    "10\u{b0} \u{b7} 50 cm 47.5 %",
    "16\u{b0} \u{b7} 30 cm 44.0 %",
    "23\u{b0} \u{b7} 20 cm 40.0 %",
    "30\u{b0} \u{b7} 15 cm 33.0 %",
];

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let scenario = |name, run| Scenario {
        name,
        seed: existing_install,
        run,
    };
    vec![
        scenario("light_budget_segments_add_up_to_the_bar_width", segments),
        scenario("the_block_is_absent_from_the_cards_in_simple", simple),
        scenario("the_scored_angle_is_marked_in_the_distance_row", marked),
        scenario("the_distance_cells_have_their_labels", labels),
        scenario("the_block_stands_between_the_rows_and_the_zones", order),
        scenario("the_block_ends_the_editor_card", editor_card),
        scenario("budget_modes_are_disjoint", modes),
        scenario("the_view_card_shows_one_tooltip_at_a_time", card_tooltips),
        scenario(
            "the_mouse_button_gives_way_to_the_figures_card",
            button_beside_card,
        ),
        scenario("the_open_card_scrolls_in_a_short_view", short_view),
    ]
}

const fn ladder() -> HeadLadder {
    HeadLadder {
        brilliance: [50.0, 47.5, 44.0, 40.0, 33.0],
        glare: [4.0; 5],
        sky_brightness: [0.0; 3],
    }
}

const fn active(brilliance_pct: f32, glare_pct: f32, brightness_pct: f32) -> ActiveEnergy {
    ActiveEnergy {
        brilliance_pct,
        glare_pct,
        brightness_pct,
        head_shadow_pct: 0.0,
        unresolved_pct: 0.0,
        samples: 1,
        unresolved_bounds_error: false,
    }
}

/// The block of a uniform sky with [`BUDGET`] and a ladder, scored at `head_deg`.
fn uniform(head_deg: f32) -> LightBlock {
    let [brilliance, glare, head, leak, dark_sky, unresolved] = BUDGET;
    let budget = LightBudget {
        brilliance_pct: brilliance,
        glare_pct: glare,
        head_shadow_pct: head,
        leak_pct: leak,
        dark_sky_pct: dark_sky,
        unresolved_pct: unresolved,
        samples: 1,
    };
    figure_readout(&MeasuredView {
        active: Some(&active(brilliance, glare, brilliance + glare)),
        budget: Some(&budget),
        ladder: Some(&ladder()),
        head_deg: Some(head_deg),
        ..MeasuredView::default()
    })
    .light
}

/// The view card of a library picture, open in a tall window.
fn live(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    if !open_live_card(ctx) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.app.set_size(DEFAULT_SIZE.0, TALL);
    pump(200);
    feed_open(ctx, &ui, Some((27.3, &SHARES, SPLIT)));
    Some(ui)
}

/// Writes `block` to the view card until it stays: a late measurement of the app would
/// replace it. A block that never stays is a finding, and the answer is `false`.
#[must_use]
fn feed(ctx: &mut Ctx<'_>, ui: &MainWindow, block: &LightBlock) -> bool {
    let viewport = ui.global::<ViewportModel>();
    let wanted = pleo_light(block);
    for _ in 0..10 {
        viewport.set_view_owner(2);
        viewport.set_shows_editor_design(false);
        viewport.set_figures_light(pleo_light(block));
        pump(250);
        settle(300);
        let shown = viewport.get_figures_light();
        if shown.state == wanted.state
            && shown.line == wanted.line
            && shown.keys.row_count() == wanted.keys.row_count()
            && shown.ladder.iter().eq(wanted.ladder.iter())
        {
            return true;
        }
    }
    let shown = viewport.get_figures_light().state;
    ctx.expect(
        false,
        "light-block-not-held",
        format!(
            "the app replaced the block ten times: shown {shown:?}, wanted {:?}",
            wanted.state
        ),
    )
}

/// A finding unless the card `view` shows no block although it has one to hide.
fn expect_absent(
    ctx: &mut Ctx<'_>,
    state: &str,
    data_ready: bool,
    kept: Option<&str>,
    view: &WindowView,
) {
    if let Some((check, why)) = absent_block_problem(state, data_ready, kept, &view.labels()) {
        ctx.expect(false, check, why);
    }
}

/// The top edge of the first element whose label starts with `start`.
fn top_of(ctx: &Ctx<'_>, start: &str) -> Option<f32> {
    let view = ctx.app.main_view();
    let label = view
        .labels()
        .into_iter()
        .find(|label| label.starts_with(start))?;
    view.by_label(&label)
        .first()
        .map(|element| element.absolute_position().y)
}

/// Each segment takes its share of the bar, the tiny ones too, and together they fill it.
fn segments(ctx: &mut Ctx<'_>) {
    let Some(ui) = live(ctx) else {
        return;
    };
    if !feed(ctx, &ui, &uniform(16.0)) {
        return;
    }
    let view = ctx.app.main_view();
    let Ok(bar) = view.find_id("PleoLightBudget::bar") else {
        ctx.expect(false, "light-bar", "the card shows no bar");
        return;
    };
    let span = |element: &ElementHandle| Span {
        x: element.absolute_position().x,
        width: element.size().width,
    };
    let parts: Vec<(&str, Option<Span>, f32)> = BAR_PARTS
        .into_iter()
        .zip(BUDGET)
        .map(|(id, share)| (id, view.find_id(id).ok().map(|part| span(&part)), share))
        .collect();
    for (check, text) in bar_problems(span(&bar), &parts) {
        ctx.expect(false, check, text);
    }
    ctx.expect(
        view.has("Unresolved 0.1 %") && !view.labels().iter().any(|l| l.starts_with("Dark sky")),
        "light-bar-legend",
        "the legend keeps a share that rounds to 0.0 or drops one that rounds to 0.1",
    );
    ctx.check_health("face-up card with the light budget");
    ctx.sweep_main_at_sizes("Design place, face-up figures card with the light budget");
}

/// Simple shows no block on either card, and leaving Advanced takes it away.
fn simple(ctx: &mut Ctx<'_>) {
    let Some(ui) = live(ctx) else {
        return;
    };
    if !feed(ctx, &ui, &uniform(16.0)) {
        return;
    }
    ctx.expect(
        ctx.app.main_view().has(HEADING),
        "light-block-advanced",
        "the Advanced view card shows no block",
    );
    set_interface(ctx, true);
    feed_open(ctx, &ui, Some((27.3, &SHARES, SPLIT)));
    if !feed(ctx, &ui, &uniform(16.0)) {
        return;
    }
    let state = "the Simple view card";
    let Some(view) = open_card_view(ctx, state) else {
        return;
    };
    let data = ui.global::<ViewportModel>().get_figures_light().state == PleoLightState::Budget;
    // Simple keeps the Contrast row.
    expect_absent(ctx, state, data, Some("Contrast "), &view);
    let Some(ui) = open_editor_card(ctx) else {
        return;
    };
    let state = "the Simple editor card";
    let Some(view) = open_card_view(ctx, state) else {
        return;
    };
    let data = ui.global::<BaselineModel>().get_card_light().state == PleoLightState::Budget;
    expect_absent(ctx, state, data, None, &view);
    set_interface(ctx, false);
    set_card_folded(ctx, false);
    ctx.expect(
        ctx.app.main_view().has(HEADING)
            && ui.global::<BaselineModel>().get_card_light().state == PleoLightState::Budget,
        "light-block-editor-advanced",
        "the Advanced editor card shows no block",
    );
}

/// Only the rung that equals the scored head is marked.
fn marked(ctx: &mut Ctx<'_>) {
    let Some(ui) = live(ctx) else {
        return;
    };
    for (head, rung) in [(16.0, Some(2)), (13.0, None), (30.0, Some(4))] {
        if !feed(ctx, &ui, &uniform(head)) {
            return;
        }
        let view = ctx.app.main_view();
        for (index, label) in CELLS.into_iter().enumerate() {
            let said = view.by_label(label).first().map(|cell| {
                cell.accessible_description()
                    .is_some_and(|words| words == MARKED)
            });
            ctx.expect(
                said == Some(rung == Some(index)),
                "light-marked-rung",
                format!("head {head}: {label:?} marked {said:?}"),
            );
        }
    }
}

/// The five cells read as the ladder of the standard head names them, left to right.
fn labels(ctx: &mut Ctx<'_>) {
    let Some(ui) = live(ctx) else {
        return;
    };
    if !feed(ctx, &ui, &uniform(16.0)) {
        return;
    }
    let view = ctx.app.main_view();
    let lefts: Vec<Option<f32>> = CELLS
        .into_iter()
        .map(|label| {
            view.by_label(label)
                .first()
                .map(|cell| cell.absolute_position().x)
        })
        .collect();
    ctx.expect(
        lefts.iter().all(Option::is_some) && lefts.windows(2).all(|pair| pair[0] < pair[1]),
        "light-ladder-labels",
        format!("the cells {CELLS:?} stand at {lefts:?}"),
    );
    ctx.expect(
        view.has("Brilliance by distance") && view.has("% of the light on the face"),
        "light-ladder-title",
        "the block lacks its ladder title or the note under its bar",
    );
}

/// View card: the figure rows, the block, the zones, then the center.
fn order(ctx: &mut Ctx<'_>) {
    let Some(ui) = live(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    for _ in 0..5 {
        if !feed(ctx, &ui, &uniform(16.0)) {
            return;
        }
        viewport.set_figures_stone("stone".into());
        viewport.set_center_stone("stone".into());
        viewport.set_center_reflection_pct(12.0);
        pump(250);
        if ctx.app.main_view().has("CENTER") {
            break;
        }
    }
    let tops = [
        top_of(ctx, "Contrast "),
        top_of(ctx, HEADING),
        top_of(ctx, ZONES_TITLE),
        top_of(ctx, "CENTER"),
    ];
    ctx.expect(
        tops.iter().all(Option::is_some) && tops.windows(2).all(|pair| pair[0] < pair[1]),
        "light-block-order",
        format!("Contrast, the block, the zones and CENTER stand at {tops:?}"),
    );
}

/// A real design's editor card with its figures measured, open in a tall window.
fn open_editor_card(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    // A scenario that showed the view card before has a template open already.
    if !expect_template_replacement(ctx, Card::First, "template-design") {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 1);
    ctx.app.set_size(DEFAULT_SIZE.0, TALL);
    pump(200);
    let baseline = ui.global::<BaselineModel>();
    ctx.wait_for(
        "the app pushes the card's light budget",
        Duration::from_secs(30),
        || baseline.get_card_light().state == PleoLightState::Budget,
    );
    set_card_folded(ctx, false);
    Some(ui)
}

/// Editor card: the block follows the tilt rows, lies inside the open card and marks the
/// standard's 16 degrees.
fn editor_card(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_editor_card(ctx) else {
        return;
    };
    show_baseline_cells(&ui, baseline_cells());
    let view = ctx.app.main_view();
    let tilt = top_of(ctx, "Extinction, tilt ");
    let heading = top_of(ctx, HEADING);
    ctx.expect(
        matches!((tilt, heading), (Some(tilt), Some(heading)) if tilt < heading),
        "light-block-last",
        format!("the last tilt row stands at {tilt:?}, the block at {heading:?}"),
    );
    let card_bottom = view
        .by_label(CARD_LABEL)
        .first()
        .map(|card| card.absolute_position().y + card.size().height);
    let standard = view
        .labels()
        .into_iter()
        .find(|label| label.starts_with("16\u{b0} \u{b7} 30 cm "));
    let cell = standard.and_then(|label| view.by_label(&label).into_iter().next());
    let Some(cell) = cell else {
        ctx.expect(
            false,
            "light-block-editor-ladder",
            "the card shows no ladder",
        );
        return;
    };
    let cell_bottom = cell.absolute_position().y + cell.size().height;
    ctx.expect(
        card_bottom.is_some_and(|bottom| cell_bottom <= bottom + 0.5),
        "light-block-inside",
        format!("the ladder ends at {cell_bottom}, the card at {card_bottom:?}"),
    );
    ctx.expect(
        cell.accessible_description()
            .is_some_and(|words| words == MARKED),
        "light-block-standard-rung",
        "the editor card does not mark the standard's head angle",
    );
    ctx.check_health("editor card with the light budget");
    ctx.sweep_main_at_sizes("Design place, Baseline figures card with the light budget");
}

/// Unmeasured: no block. A rig: the line of three figures, also past 100, and the ladder
/// without a mark. A uniform sky: the bar and its legend, no line.
fn modes(ctx: &mut Ctx<'_>) {
    let Some(ui) = live(ctx) else {
        return;
    };
    let line = "Brilliance 101.2 % + Glare 5.0 % = Brightness 106.2 %";
    let rig = figure_readout(&MeasuredView {
        active: Some(&active(101.2, 5.0, 106.2)),
        ladder: Some(&ladder()),
        head_deg: Some(13.0),
        ..MeasuredView::default()
    })
    .light;

    if !feed(ctx, &ui, &LightBlock::default()) {
        return;
    }
    let state = "a view without measured light";
    let Some(view) = open_card_view(ctx, state) else {
        return;
    };
    let data =
        ui.global::<ViewportModel>().get_figures_light().state == PleoLightState::Unavailable;
    expect_absent(ctx, state, data, Some("Contrast "), &view);
    ctx.expect(
        !view.has(line),
        "light-mode-unavailable",
        "a view without measured light shows the line of a rig",
    );

    if !feed(ctx, &ui, &rig) {
        return;
    }
    let view = ctx.app.main_view();
    let shares = view.has("Brilliance 40.0 %") || view.has("% of the light on the face");
    let marked = CELLS.into_iter().any(|label| {
        view.by_label(label).first().is_some_and(|cell| {
            cell.accessible_description()
                .is_some_and(|words| words == MARKED)
        })
    });
    ctx.expect(
        view.has(line) && view.has(CELLS[0]) && !shares && !marked,
        "light-mode-rig",
        format!("a rig's block: shares {shares}, a marked rung {marked}"),
    );

    if !feed(ctx, &ui, &uniform(16.0)) {
        return;
    }
    let view = ctx.app.main_view();
    ctx.expect(
        view.has("Brilliance 40.0 %") && view.has("Head shadow 20.0 %") && !view.has(line),
        "light-mode-uniform",
        "a uniform sky's block lacks its legend or keeps the line",
    );
    folded_and_dark(ctx, &ui);
    ctx.check_health("face-up card through the three states of the block");
}

/// The card, its distances and its "?" each have one tooltip, its fold button none, and a click
/// on the distances copies like one anywhere on the card. Fails when the card's click area
/// hides its tooltip or when it opens over another one.
fn card_tooltips(ctx: &mut Ctx<'_>) {
    let Some(ui) = live(ctx) else {
        return;
    };
    if !feed(ctx, &ui, &uniform(16.0)) {
        return;
    }
    let row = ctx
        .app
        .main_view()
        .labels()
        .into_iter()
        .find(|label| label.starts_with("Brilliance ") && label.ends_with(" %"));
    let row = row.unwrap_or_default();
    for (label, wanted) in [
        (row.as_str(), 1),
        (CELLS[2], 1),
        (HELP_LABEL, 1),
        (FOLD_LABEL, 0),
    ] {
        let element = ctx.app.main_view().by_label(label).into_iter().next();
        let shown = element.map(|element| tooltips::opened_over(&ui, &element));
        ctx.expect(
            shown == Some(wanted),
            "card-tooltip",
            format!("{label:?} opens {shown:?} tooltips, not {wanted}"),
        );
    }
    tooltips::leave(&ui);
    let _ = harness_support::take_clipboard_writes();
    let cell = Control::named(CELLS[2]).role(AccessibleRole::Text);
    let pressed = driving::pointer_press(ctx.app, cell);
    let mut copied = Vec::new();
    let arrived = wait_until(Duration::from_secs(5), || {
        copied.extend(harness_support::take_clipboard_writes());
        !copied.is_empty()
    });
    let missing = match pressed {
        Ok(credit) => {
            credit.judge(arrived);
            None
        }
        Err(why) => Some(why),
    };
    ctx.expect(
        missing.is_none() && arrived,
        "card-copies-from-the-distances",
        missing.unwrap_or_else(|| "a click on the distances copies no figures".to_owned()),
    );
}

/// Opened by hand in a view with less room than it takes, the card ends above the Cut slider and
/// the wheel brings its last block up. Fails when it runs over the slider or its end cannot be
/// reached.
fn short_view(ctx: &mut Ctx<'_>) {
    const STANDARD: &str = "16\u{b0} \u{b7} 30 cm ";
    let Some(ui) = open_editor_card(ctx) else {
        return;
    };
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    pump(300);
    set_card_folded(ctx, false);
    pump(100);
    let card = ctx.app.main_view().by_label(CARD_LABEL).into_iter().next();
    let Some(card) = card else {
        ctx.expect(false, "short-card", "a short view shows no figures card");
        return;
    };
    let (at, size) = (card.absolute_position(), card.size());
    let bottom = at.y + size.height;
    let slider = top_of(ctx, "Cut To");
    ctx.expect(
        slider.is_some_and(|slider| bottom <= slider),
        "short-card-over-slider",
        format!("the open card ends at {bottom}, the slider starts at {slider:?}"),
    );
    let hidden = top_of(ctx, STANDARD);
    ctx.expect(
        hidden.is_none(),
        "short-card-fits",
        format!("the ladder shows at {hidden:?} before any scrolling: the view is not short"),
    );
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(
            size.width.mul_add(0.5, at.x),
            size.height.mul_add(0.5, at.y),
        ),
        delta_x: 0.0,
        delta_y: -2000.0,
    });
    pump(500);
    let shown = top_of(ctx, STANDARD);
    ctx.expect(
        shown.is_some_and(|top| top < bottom),
        "short-card-scrolls",
        format!("scrolled to its end, the card ends at {bottom} and the ladder shows at {shown:?}"),
    );
}

/// Whether the mouse button is there and where the card ends and the button starts.
fn button_and_card(ctx: &Ctx<'_>) -> (Option<f32>, Option<f32>) {
    let view = ctx.app.main_view();
    let button = view.by_label(GESTURES_LABEL).into_iter().next();
    let card = view.by_label(CARD_LABEL).into_iter().next();
    (
        button.map(|button| button.absolute_position().y),
        card.map(|card| card.absolute_position().y + card.size().height),
    )
}

/// The mouse button shows only where the figures card ends above it: beside the open card of a
/// tall window and the folded one of a usual window, not under a card opened by hand that
/// reaches the bottom row. Fails when the button lies on the card or never shows.
fn button_beside_card(ctx: &mut Ctx<'_>) {
    if open_editor_card(ctx).is_none() {
        return;
    }
    let (tall, _) = button_and_card(ctx);
    ctx.expect(
        tall.is_some(),
        "mouse-button-tall",
        "a tall window with an open card shows no mouse button",
    );
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    pump(300);
    // Opened by hand in the tall window, the card may still be open.
    if !set_card_folded(ctx, true) {
        return;
    }
    pump(300);
    let mut bottoms = Vec::new();
    for (turn, folded) in [(UNFOLD_LABEL, false), (FOLD_LABEL, true)] {
        let (button, card) = button_and_card(ctx);
        ctx.expect(
            card.is_some_and(|card| button.is_none_or(|button| button >= card)),
            "mouse-button-clear-of-card",
            format!("before {turn:?} the card ends at {card:?}, the button starts at {button:?}"),
        );
        bottoms.extend(card);
        if !set_card_folded(ctx, folded) {
            return;
        }
        pump(300);
    }
    let (button, card) = button_and_card(ctx);
    ctx.expect(
        button.is_some() && card.is_some_and(|card| button.is_some_and(|button| button >= card)),
        "mouse-button-folded",
        format!("with a folded card ending at {card:?} the button starts at {button:?}"),
    );
    ctx.expect(
        matches!(bottoms[..], [folded, open] if open > folded + 100.0),
        "mouse-button-states",
        format!("the card was not seen folded and open: it ends at {bottoms:?}"),
    );
}

/// The folded card and a card without light draw no block; both bring it back.
fn folded_and_dark(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    if !set_card_folded(ctx, true) {
        return;
    }
    ctx.expect(
        !ctx.app.main_view().has(HEADING),
        "light-block-folded",
        "the folded card draws the block",
    );
    set_card_folded(ctx, false);
    let viewport = ui.global::<ViewportModel>();
    if !feed(ctx, ui, &uniform(16.0)) {
        return;
    }
    viewport.set_figures_no_light(true);
    pump(200);
    ctx.expect(
        !ctx.app.main_view().has(HEADING),
        "light-block-dark",
        "a view without light draws the block",
    );
    viewport.set_figures_no_light(false);
    pump(200);
    ctx.expect(
        ctx.app.main_view().has(HEADING),
        "light-block-restored",
        "the block does not come back with the light",
    );
}
