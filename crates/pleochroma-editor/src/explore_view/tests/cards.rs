//! Cards, badges, chips, weakness rows and the whole result.

use super::{culet_params, path_of, result_of, steps_path};
use crate::{
    explore_view::cards::{
        BadgeTone, RockLayer, StepRowView, card_view, result_view, step_rows, weakness_rows,
    },
    live_deltas::DeltaTone,
};
use pleochroma_cut_core::explore::{
    Cost, GirdleState, GuardedFigure, MoveFamily, Path, Region, ScoredOn, Weakness, WeaknessKind,
    WeaknessValue,
};

fn weakness(kind: WeaknessKind, severity: f32, values: Vec<(WeaknessValue, f32)>) -> Weakness {
    Weakness {
        kind,
        region: Region::Center,
        severity,
        values,
    }
}

#[test]
fn weakness_rows_come_fired_first_then_reported_only() {
    let rows = weakness_rows(&[
        weakness(
            WeaknessKind::YieldOrDepth,
            0.0,
            vec![(WeaknessValue::DepthPct, 68.0)],
        ),
        weakness(WeaknessKind::Static, 0.2, Vec::new()),
        weakness(
            WeaknessKind::ViewerReflection,
            0.8,
            vec![(WeaknessValue::CenterObserverPct, 25.0)],
        ),
    ]);
    let codes: Vec<&str> = rows.iter().map(|row| row.code.as_str()).collect();
    assert_eq!(codes, vec!["S1", "S3", "S10"]);
    assert_eq!(rows[0].link, "Show in Live Render");
    assert_eq!(rows[0].layer, RockLayer::ViewerReflection);
    assert_eq!(rows[1].layer, RockLayer::StaticWhenRocked);
    assert!(rows[2].reported_only);
    assert_eq!(rows[2].link, "");
    assert_eq!(rows[2].sentence, "Depth is 68 % of the width.");
}

#[test]
fn a_card_has_four_chips_and_the_badges_of_a_clean_cut() {
    let mut path = path_of(3, culet_params(), WeaknessKind::ViewerReflection);
    path.base_figures.pattern.center.observer_pct = 27.0;
    path.figures.pattern.center.observer_pct = 6.0;
    path.figures.table_up.brilliance_pct = 84.2;
    path.base_figures.table_up.brilliance_pct = 85.0;
    path.figures.tilt_means.brilliance = 70.4;
    path.figures.shape.facet_count = 51;
    path.costs = vec![Cost {
        figure: GuardedFigure::FacetCount,
        worsening: 10.0,
        cost: 0.25,
    }];
    let result = result_of(vec![path.clone()], Vec::new());
    let card = card_view(&result, &path);
    assert_eq!(card.id, 3);
    assert_eq!(card.title, "Culet facets");
    assert_eq!(
        card.addresses,
        "Addresses: viewer's reflection in the center"
    );
    let chips: Vec<&str> = card.chips.iter().map(|chip| chip.text.as_str()).collect();
    assert_eq!(
        chips,
        vec![
            "Center reflection 6 % \u{2212}21",
            "Brilliance 84.2 \u{2212}0.8",
            "Rated tilt, to \u{b1}30\u{b0} 70.4 +0.4",
            "Facets 51 +10",
        ]
    );
    let badges: Vec<&str> = card
        .badges
        .iter()
        .map(|badge| badge.text.as_str())
        .collect();
    assert_eq!(badges, vec!["Meet-point", "Girdle level", "+10 facets"]);
    assert_eq!(
        card.status_line,
        "Cuts to meet points; the girdle stays level."
    );
    assert!(!card.has_warning);
    assert!(!card.angles_only);
}

#[test]
fn a_floating_tier_where_the_base_had_none_is_a_warning() {
    let mut path = path_of(1, culet_params(), WeaknessKind::Static);
    path.gated.floating = vec![0];
    path.gated.girdle = GirdleState::NotLevel;
    let result = result_of(vec![path.clone()], Vec::new());
    let card = card_view(&result, &path);
    assert_eq!(card.badges[0].text, "1 tier without a meet point");
    assert_eq!(card.badges[0].tone, BadgeTone::Warning);
    assert!(
        card.badges[0]
            .tooltip
            .contains("has no meet point on the stone as cut.")
    );
    assert!(card.has_warning);
    assert_eq!(
        card.status_line,
        "This path needs one depth set by measurement; the girdle is not level."
    );
}

#[test]
fn controls_carry_the_angles_only_flag_and_second_level_paths_a_chain_title() {
    let mut pavilion = path_of(
        2,
        pleochroma_cut_core::explore::MoveParams::new(MoveFamily::Pavilion),
        WeaknessKind::WeakFire,
    );
    let result = result_of(Vec::new(), Vec::new());
    assert!(card_view(&result, &pavilion).angles_only);
    pavilion.chain.push(culet_params());
    assert!(card_view(&result, &pavilion).title.contains(", then "));
}

#[test]
fn a_card_counts_the_steps_of_its_path() {
    let result = result_of(Vec::new(), Vec::new());
    let one = path_of(1, culet_params(), WeaknessKind::Static);
    assert_eq!(card_view(&result, &one).steps, 1);
    let mut none = one;
    none.steps.clear();
    assert_eq!(card_view(&result, &none).steps, 1, "at least one");
    let three = steps_path();
    let card = card_view(&result, &three);
    assert_eq!(card.steps, 3);
    assert_eq!(
        card.title,
        "Culet facets, then smaller table, then deeper pavilion"
    );
    assert!(
        card.sentence
            .starts_with("3 steps: culet facets, smaller table, deeper pavilion: ")
    );
}

/// Sets the figures of step `index` of `path`: the center's viewer reflection and brilliance.
fn set_step(path: &mut Path, index: usize, observer_pct: f32, brilliance_pct: f32) {
    let figures = path.steps[index]
        .figures
        .as_mut()
        .expect("the steps carry figures");
    figures.pattern.center.observer_pct = observer_pct;
    figures.table_up.brilliance_pct = brilliance_pct;
}

/// The three-step path with a figure per step: the reflection falls 27, 20, 12, 6 and brilliance
/// dips to 84 at the second step before it comes back to 84.5.
fn path_with_figures() -> Path {
    let mut path = steps_path();
    path.addresses = WeaknessKind::ViewerReflection;
    path.base_figures.pattern.center.observer_pct = 27.0;
    set_step(&mut path, 0, 20.0, 85.0);
    set_step(&mut path, 1, 12.0, 84.0);
    set_step(&mut path, 2, 6.0, 84.5);
    path
}

#[test]
fn the_step_rows_show_what_each_step_changed() {
    let path = path_with_figures();
    let result = result_of(vec![path.clone()], Vec::new());
    let rows = step_rows(&result, &path);
    assert_eq!(rows.len(), 3);
    let numbers: Vec<u32> = rows.iter().map(|row| row.number).collect();
    assert_eq!(numbers, vec![1, 2, 3]);
    let phrases: Vec<&str> = rows.iter().map(|row| row.phrase.as_str()).collect();
    assert_eq!(
        phrases,
        vec!["Culet facets", "Smaller table", "Deeper pavilion"]
    );
    let lasts: Vec<bool> = rows.iter().map(|row| row.last).collect();
    assert_eq!(lasts, vec![false, false, true]);
    // Each row compares with the step before it; the first with the base.
    assert_eq!(
        chip_texts(&rows[0]),
        vec!["Center reflection 20 % \u{2212}7"]
    );
    // The dip: brilliance fell by a whole point at the second step, so it joins the row.
    assert_eq!(
        chip_texts(&rows[1]),
        vec![
            "Center reflection 12 % \u{2212}8",
            "Brilliance 84.0 \u{2212}1.0"
        ]
    );
    assert_eq!(rows[1].chips[1].tone, DeltaTone::Worse);
    // Brilliance came back up at the third step: a better figure adds no chip.
    assert_eq!(
        chip_texts(&rows[2]),
        vec!["Center reflection 6 % \u{2212}6"]
    );
}

/// The chips of a step row as their texts.
fn chip_texts(row: &StepRowView) -> Vec<&str> {
    row.chips.iter().map(|chip| chip.text.as_str()).collect()
}

#[test]
fn a_step_without_figures_has_no_chips() {
    let mut path = path_with_figures();
    path.steps[1].figures = None;
    let result = result_of(vec![path.clone()], Vec::new());
    let rows = step_rows(&result, &path);
    assert_eq!(rows.len(), 3, "one row per step all the same");
    assert_eq!(rows[0].chips.len(), 1);
    assert!(rows[1].chips.is_empty(), "no figures after the step");
    assert!(rows[2].chips.is_empty(), "no figures before the step");
    // A one-step path has one row, and it is the last.
    let one = path_of(1, culet_params(), WeaknessKind::Static);
    let single = step_rows(&result, &one);
    assert_eq!(single.len(), 1);
    assert!(single[0].last);
    assert_eq!(single[0].number, 1);
}

#[test]
fn the_result_view_gathers_the_texts() {
    let mut result = result_of(
        vec![path_of(1, culet_params(), WeaknessKind::Static)],
        Vec::new(),
    );
    result.scored_on = ScoredOn::Worker("server".to_owned());
    result.stopped_early = true;
    let view = result_view(&result, "Standard");
    assert_eq!(view.cards.len(), 1);
    assert_eq!(view.base_tile.title, "Your design now");
    assert_eq!(
        view.no_weakness_text,
        "No weakness found. Explore anyway to see what else this design could be."
    );
    assert!(view.notice.starts_with("One path found."));
    assert_eq!(
        view.summary,
        "1 path \u{b7} Standard run \u{b7} figures under the grading tray \u{b7} Stopped early"
    );
    assert_eq!(view.scored_on, "Scored on Render Server");
    assert_eq!(view.rated_tilt, "Rated tilt, to \u{b1}30\u{b0}");
    assert_eq!(view.held_back, "");
    assert_eq!(view.held_back_link, "");
}
