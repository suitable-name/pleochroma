//! The candidate cards show every figure at the narrow and the default dock widths.

use super::{OPTIMIZE_TAB, check, resize};
use super::super::editor::{Card, show_edit_tab, template_design};
use crate::support::{
    Ctx,
    app::{MINIMUM_SIZE, pump},
};
use pleochroma_cut::{EditorModel, OptimizeCandidateRow, OptimizeModel};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// A window wide enough for the dock beside the library and the 3D view at every dock width
/// below: a narrower one draws the dock narrower than chosen, to keep the picture.
const WIDE_WIDTH: u32 = 1920;
/// The default and a widened `EditorModel.dock_width`.
const DEFAULT_DOCK: f32 = 640.0;
const WIDE_DOCK: f32 = 900.0;
/// How the chips of a candidate card begin, in the order the card shows them.
const CHIPS: [&str; 7] = [
    "Score ", "Look ", "Bril. ", "Wind. ", "Ext. ", "Yield ", "Tone ",
];

/// A card or a chip: its label, left and top edge, width and height.
struct Placed {
    label: String,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

/// The elements of `role` whose label starts with one of `starts`.
fn placed(ctx: &Ctx<'_>, role: AccessibleRole, starts: &[&str]) -> Vec<Placed> {
    ctx.app
        .main_view()
        .elements()
        .into_iter()
        .filter(|element| element.accessible_role() == Some(role))
        .filter_map(|element| {
            let label = element.accessible_label()?.to_string();
            let (at, size) = (element.absolute_position(), element.size());
            starts
                .iter()
                .any(|start| label.starts_with(start))
                .then_some(Placed {
                    label,
                    x: at.x,
                    y: at.y,
                    width: size.width,
                    height: size.height,
                })
        })
        .collect()
}

/// The candidate cards, each with its chips. The text inside a chip that carries the same label
/// as the chip (the look badge) is not counted as a second chip.
fn cards_and_chips(ctx: &Ctx<'_>) -> Vec<(Placed, Vec<Placed>)> {
    let cards = placed(
        ctx,
        AccessibleRole::ListItem,
        &["Starting Stone, ", "Candidate "],
    );
    cards
        .into_iter()
        .map(|card| {
            let mut chips: Vec<Placed> = Vec::new();
            for chip in placed(ctx, AccessibleRole::Text, &CHIPS) {
                let middle = chip.y + chip.height / 2.0;
                let inside_card = middle > card.y && middle < card.y + card.height;
                let repeated = chips.iter().any(|seen| {
                    seen.label == chip.label
                        && chip.x >= seen.x
                        && chip.x + chip.width <= seen.x + seen.width
                        && (chip.y - seen.y).abs() < 0.5
                });
                if inside_card && chip.x >= card.x && !repeated {
                    chips.push(chip);
                }
            }
            (card, chips)
        })
        .collect()
}

/// A finished run with figures of full length, a changed look and a tone on every card.
fn full_row(rank: &str) -> OptimizeCandidateRow {
    OptimizeCandidateRow {
        rank: rank.into(),
        score: "100.0".into(),
        windowing: "12.34 %".into(),
        brilliance: "100.0 %".into(),
        extinction: "12.34 %".into(),
        yield_loss: "12.34 %".into(),
        changed: "3".into(),
        score_dir: 1,
        windowing_dir: 1,
        brilliance_dir: 1,
        extinction_dir: 1,
        yield_dir: 1,
        tone: "L* 62.3".into(),
        tone_dir: 1,
        has_tone: true,
        look_state: 2,
        look_label: "Look changed".into(),
        ..OptimizeCandidateRow::default()
    }
}

/// A design with the Optimize tab open, listing a starting stone and two candidates.
fn show_full_cards(ctx: &mut Ctx<'_>) -> bool {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return false;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    editor.set_inspector_tab(OPTIMIZE_TAB);
    editor.set_inspector_collapsed(false);
    let model = ui.global::<OptimizeModel>();
    model.set_baseline_row(full_row("Start"));
    model.set_candidate_rows(ModelRc::new(VecModel::from(vec![
        full_row("1"),
        full_row("2"),
    ])));
    model.set_has_results(true);
    pump(300);
    true
}

/// Sizes the window and the dock; `false` when the window did not get the keyboard back.
fn size_dock(ctx: &mut Ctx<'_>, width: u32, dock: f32) -> bool {
    if !resize(ctx, width) {
        return false;
    }
    ctx.app.ui().global::<EditorModel>().set_dock_width(dock);
    pump(400);
    true
}

/// Every chip of every card ends inside its card, and no two chips of one card overlap.
pub(super) fn no_figure_of_a_candidate_card_is_cut_off(ctx: &mut Ctx<'_>) {
    if !show_full_cards(ctx) {
        return;
    }
    let sizes = [
        (MINIMUM_SIZE.0, DEFAULT_DOCK),
        (WIDE_WIDTH, DEFAULT_DOCK),
        (WIDE_WIDTH, WIDE_DOCK),
    ];
    for (width, dock) in sizes {
        if !size_dock(ctx, width, dock) {
            return;
        }
        let cards = cards_and_chips(ctx);
        check(ctx, cards.len() == 3, width, "three cards are listed");
        for (card, chips) in &cards {
            let name = &card.label;
            check(
                ctx,
                chips.len() == CHIPS.len(),
                width,
                &format!("dock {dock}: {name} shows {} chips", chips.len()),
            );
            for (index, chip) in chips.iter().enumerate() {
                check(
                    ctx,
                    chip.x + chip.width <= card.x + card.width + 0.5,
                    width,
                    &format!("dock {dock}: {:?} is inside {name}", chip.label),
                );
                let free = chips.iter().skip(index + 1).all(|other| {
                    chip.x + chip.width <= other.x + 0.5
                        || other.x + other.width <= chip.x + 0.5
                        || chip.y + chip.height <= other.y + 0.5
                        || other.y + other.height <= chip.y + 0.5
                });
                check(
                    ctx,
                    free,
                    width,
                    &format!("dock {dock}: {:?} of {name} is not covered", chip.label),
                );
            }
        }
    }
    ctx.check_health("Candidate cards");
}

/// In a wide dock the seven chips of a card stand in one line and the card has its low height.
pub(super) fn a_wide_card_keeps_one_line(ctx: &mut Ctx<'_>) {
    if !show_full_cards(ctx) || !size_dock(ctx, WIDE_WIDTH, WIDE_DOCK) {
        return;
    }
    let cards = cards_and_chips(ctx);
    check(ctx, cards.len() == 3, WIDE_WIDTH, "three cards are listed");
    for (card, chips) in &cards {
        let name = &card.label;
        let one_line = chips.len() == CHIPS.len()
            && chips
                .iter()
                .all(|chip| chips.first().is_some_and(|first| (chip.y - first.y).abs() < 0.5));
        check(
            ctx,
            one_line,
            WIDE_WIDTH,
            &format!("{name} keeps its chips in one line"),
        );
        check(
            ctx,
            (card.height - 64.0).abs() < 0.5,
            WIDE_WIDTH,
            &format!("{name} is {} px high", card.height),
        );
    }
    ctx.check_health("Wide candidate cards");
}
