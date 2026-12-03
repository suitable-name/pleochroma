//! Cards, badges, chips, weakness rows and the whole result.

use super::{culet_params, path_of, result_of};
use crate::explore_view::cards::{BadgeTone, RockLayer, card_view, result_view, weakness_rows};
use pleochroma_cut_core::explore::{
    Cost, GirdleState, GuardedFigure, MoveFamily, Region, ScoredOn, Weakness, WeaknessKind,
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
