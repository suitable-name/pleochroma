//! Cards, badges, chips, weakness rows and the whole result.

use super::{culet_params, figures, path_of, result_of, steps_path};
use crate::{
    explore_view::{
        cards::{
            BadgeTone, CardView, ChipView, RockLayer, StepRowView, base_only_result, base_tile,
            card_view, result_view, step_rows, weakness_rows,
        },
        text::BASE_TILE_TITLE,
    },
    live_deltas::DeltaTone,
};
use pleochroma_cut_core::{
    CutMeets, YieldReport,
    explore::{
        Cost, GirdleState, GuardedFigure, MaterialFacts, MoveFamily, Path, Region, ScoredOn,
        SenseInputs, SenseResult, Weakness, WeaknessKind, WeaknessValue,
    },
};

fn weakness(kind: WeaknessKind, severity: f32, values: Vec<(WeaknessValue, f32)>) -> Weakness {
    Weakness {
        kind,
        region: Region::Center,
        severity,
        values,
    }
}

/// A look without weaknesses at a stone of `brilliance_pct`, rated over 90 degrees.
fn look_of(brilliance_pct: f32) -> SenseResult {
    let mut rated = figures();
    rated.table_up.brilliance_pct = brilliance_pct;
    rated.tilt_rating_range_deg = 90;
    SenseResult {
        inputs: SenseInputs {
            figures: rated,
            warnings: Vec::new(),
            cut_meets: CutMeets {
                tiers: Vec::new(),
                size: 1.0,
                place: Vec::new(),
            },
            girdle_level: None,
            yield_report: YieldReport {
                volumetric_yield: None,
                mm_per_unit: None,
                finished_volume_mm3: None,
                specific_gravity_used: None,
                carat_weight: None,
                preform_fit: None,
            },
            material: MaterialFacts {
                name: "Diamond".to_owned(),
                refractive_index: 2.42,
                critical_angle_deg: 24.4,
                anisotropic: false,
                absorbs: false,
            },
            reference_fire_index: None,
            region_lightness: None,
        },
        weaknesses: Vec::new(),
    }
}

#[test]
fn the_titles_and_summaries_keep_their_words() {
    let result = base_only_result(&look_of(77.0));
    assert_eq!(result.paths, Vec::new());
    assert_eq!(result.tilt_rating_range_deg, 90);
    let tile = base_tile(&result, BASE_TILE_TITLE);
    let brilliance = tile
        .chips
        .iter()
        .find(|chip| chip.label == "Brilliance")
        .expect("the tile has a brilliance chip");
    assert_eq!(brilliance.value, "77.0");
}

#[test]
fn weakness_rows_come_fired_first_then_reported_only() {
    let rows = weakness_rows(&[
        weakness(
            WeaknessKind::YieldOrDepth,
            0.0,
            vec![(WeaknessValue::DepthPct, 85.0)],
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
    assert_eq!(rows[0].link, "Show in Path-Traced");
    assert_eq!(rows[0].layer, RockLayer::ViewerReflection);
    assert_eq!(rows[1].layer, RockLayer::StaticWhenRocked);
    assert!(rows[2].reported_only);
    assert_eq!(rows[2].link, "");
    assert_eq!(rows[2].sentence, "Depth is 85 % of the width.");
}

/// No chip prints the placeholder brilliance or rated tilt of a stone with no geometry, on a
/// card, on the base tile or on a step, and no change is formed against such a stone.
#[test]
fn every_link_names_a_layer_that_exists() {
    use crate::explore_view::RockLayer;

    assert_eq!(RockLayer::from_code(1), Some(RockLayer::ViewerReflection));
    assert_eq!(RockLayer::from_code(2), Some(RockLayer::StaticWhenRocked));
    for code in [0, 3, -1] {
        assert_eq!(RockLayer::from_code(code), None, "{code}");
    }
    for layer in [RockLayer::ViewerReflection, RockLayer::StaticWhenRocked] {
        assert_eq!(RockLayer::from_code(layer.code()), Some(layer));
    }
}

#[test]
fn placeholder_figures_get_no_chip() {
    let mut path = path_of(3, culet_params(), WeaknessKind::ViewerReflection);
    path.figures.table_up.measured = false;
    path.figures.table_up.fire_and_scintillation_measured = false;
    let result = result_of(vec![path.clone()], Vec::new());
    let card = card_view(&result, &path);
    let labels: Vec<&str> = card.chips.iter().map(|chip| chip.label.as_str()).collect();
    assert!(!labels.contains(&"Brilliance"), "{labels:?}");
    assert!(
        labels.iter().all(|label| !label.starts_with("Rated tilt")),
        "{labels:?}"
    );

    let mut unmeasured_base = result_of(Vec::new(), Vec::new());
    unmeasured_base.base.figures.table_up.measured = false;
    let tile = base_tile(&unmeasured_base, BASE_TILE_TITLE);
    assert!(
        tile.chips
            .iter()
            .all(|chip| chip.label != "Brilliance" && !chip.label.starts_with("Rated tilt")),
        "the base tile shows no placeholder"
    );

    let measured = result_of(Vec::new(), Vec::new());
    let tile = base_tile(&measured, BASE_TILE_TITLE);
    assert!(tile.chips.iter().any(|chip| chip.label == "Brilliance"));
    let tile = base_tile(&measured, "The path before: Culet facets");
    assert_eq!(tile.title, "The path before: Culet facets");
}

#[test]
fn a_card_has_four_chips_and_the_badges_of_a_clean_cut() {
    let mut path = path_of(3, culet_params(), WeaknessKind::ViewerReflection);
    path.base_figures.pattern.center.observer_pct = 37.0;
    path.figures.pattern.center.observer_pct = 6.0;
    path.figures.table_up.brilliance_pct = 78.0;
    path.base_figures.table_up.brilliance_pct = 85.0;
    path.figures.tilt_means.brilliance = 74.0;
    path.figures.shape.facet_count = 51;
    path.costs = vec![Cost {
        figure: GuardedFigure::FacetCount,
        worsening: 10.0,
        cost: 0.25,
    }];
    let mut result = result_of(vec![path.clone()], Vec::new());
    result.weaknesses = vec![weakness(
        WeaknessKind::ViewerReflection,
        0.5,
        vec![(WeaknessValue::CenterObserverPct, 37.0)],
    )];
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
            "Center reflection 6 % \u{2212}31",
            "Brilliance 78.0 \u{2212}7.0",
            "Rated tilt, to \u{b1}30\u{b0} 74.0 +4.0",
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

/// The reflection falls from 80 to 48, 45, then 3. Brilliance dips to 78 at the second step
/// before returning to 85.
fn path_with_figures() -> Path {
    let mut path = steps_path();
    path.addresses = WeaknessKind::ViewerReflection;
    path.base_figures.pattern.center.observer_pct = 80.0;
    set_step(&mut path, 0, 48.0, 85.0);
    set_step(&mut path, 1, 45.0, 78.0);
    set_step(&mut path, 2, 3.0, 85.0);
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
        vec!["Center reflection 48 % \u{2212}32"]
    );
    // The reflection's second change stays within its band, while the Brilliance loss qualifies.
    assert_eq!(chip_texts(&rows[1]), vec!["Brilliance 78.0 \u{2212}7.0"]);
    assert_eq!(rows[1].chips[0].tone, DeltaTone::Worse);
    // Brilliance improves on the last step. The reflection still wins the main chip.
    assert_eq!(chip_texts(&rows[2]), vec!["Center reflection 3 % \u{2212}42"]);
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
    let view = result_view(&result, "Standard", BASE_TILE_TITLE);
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

#[test]
fn result_views_hide_missing_base_figures_and_keep_measured_siblings() {
    use pleochroma::observation::{ObservationReason, ObservationStatus};
    use pleochroma_cut_core::explore::FinalistObservationBatch;

    let mut result = result_of(
        vec![path_of(1, culet_params(), WeaknessKind::Static)],
        Vec::new(),
    );
    result
        .observations
        .finalist_batches
        .push(FinalistObservationBatch {
            step: 1,
            scored_on: ScoredOn::ThisComputer,
            statuses: vec![
                ObservationStatus::Measured,
                ObservationStatus::Failed(ObservationReason::NonFinite),
            ],
        });
    let measured = result_view(&result, "Quick", BASE_TILE_TITLE);
    assert_eq!(measured.cards.len(), 1);
    assert_ne!(measured.base_tile.chips, [] as [ChipView; 0]);
    assert!(measured.notice.contains("measured 1 of 2 finalists."));
    assert!(
        measured
            .notice
            .contains("1 failed (a value was non-finite).")
    );

    result.observations.base = ObservationStatus::Cancelled(ObservationReason::CallerStopped);
    let unavailable = result_view(&result, "Quick", BASE_TILE_TITLE);
    assert_eq!(unavailable.base_tile.chips, [] as [ChipView; 0]);
    assert_eq!(unavailable.no_weakness_text, "");
    assert_eq!(unavailable.cards, [] as [CardView; 0]);
    assert!(
        unavailable
            .notice
            .contains("Base observation cancelled (the run was stopped).")
    );
}

#[test]
fn a_path_whose_target_did_not_fire_has_no_addresses_line() {
    let mut path = path_of(1, culet_params(), WeaknessKind::WeakSparkle);
    path.base_figures.pattern.face.edge_pct = 31.0;
    path.figures.pattern.face.edge_pct = 31.0;
    path.base_figures.pattern.center.observer_pct = 55.0;
    path.figures.pattern.center.observer_pct = 20.0;
    let result = result_of(vec![path.clone()], Vec::new());
    let card = card_view(&result, &path);
    assert_eq!(card.addresses, "");
    assert!(
        card.sentence
            .contains("the viewer's reflection in the center shrinks from 55 % to 20 %"),
        "{}",
        card.sentence
    );
}

#[test]
fn the_cost_chip_uses_the_region_of_the_fired_weakness() {
    let mut path = path_of(1, culet_params(), WeaknessKind::ViewerReflection);
    path.base_figures.pattern.center.observer_pct = 55.0;
    path.figures.pattern.center.observer_pct = 20.0;
    path.base_figures.pattern.face.static_pct = 20.0;
    path.figures.pattern.face.static_pct = 54.0;
    path.base_figures.pattern.center.static_pct = 10.0;
    path.figures.pattern.center.static_pct = 14.0;
    path.costs = vec![Cost {
        figure: GuardedFigure::OtherWeakness(WeaknessKind::Static),
        worsening: 34.0,
        cost: 0.5,
    }];
    let mut result = result_of(vec![path.clone()], Vec::new());
    result.weaknesses = vec![Weakness {
        kind: WeaknessKind::Static,
        region: Region::Face,
        severity: 0.4,
        values: Vec::new(),
    }];
    let card = card_view(&result, &path);
    let labels: Vec<&str> = card.chips.iter().map(|chip| chip.label.as_str()).collect();
    assert_eq!(
        labels,
        vec![
            "Center reflection",
            "Brilliance",
            "Rated tilt, to \u{b1}30\u{b0}",
            "Static area"
        ]
    );
    assert_eq!(card.chips[3].text, "Static area 54 % +34");
    assert_eq!(card.chips[3].tone, DeltaTone::Worse);
}

#[test]
fn a_gain_in_brilliance_is_one_chip_not_two() {
    let mut path = path_of(1, culet_params(), WeaknessKind::WeakSparkle);
    path.base_figures.pattern.face.edge_pct = 31.0;
    path.figures.pattern.face.edge_pct = 31.0;
    path.base_figures.table_up.brilliance_pct = 85.0;
    path.figures.table_up.brilliance_pct = 92.5;
    let result = result_of(vec![path.clone()], Vec::new());
    let card = card_view(&result, &path);
    let labels: Vec<&str> = card.chips.iter().map(|chip| chip.label.as_str()).collect();
    assert_eq!(labels, vec!["Brilliance", "Rated tilt, to \u{b1}30\u{b0}"]);
    assert!(
        card.sentence.contains("brilliance rises from 85.0 to 92.5"),
        "{}",
        card.sentence
    );
}

#[test]
fn the_floating_tooltip_names_tiers_as_the_user_wrote_them() {
    let mut path = path_of(1, culet_params(), WeaknessKind::Static);
    let crown = path
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Crown Main")
        .expect("the brilliant has a Crown Main");
    path.gated.floating = vec![crown];
    let result = result_of(vec![path.clone()], Vec::new());
    let code = path.design.tier_codes().flat[crown].code.clone();
    assert!(code.starts_with('C'), "{code}");
    let tooltip = card_view(&result, &path).badges[0].tooltip.clone();
    assert!(tooltip.starts_with(&format!("{code} (")), "{tooltip}");
    assert!(tooltip.contains("(Crown Main, 34.5\u{b0})"), "{tooltip}");
    assert!(
        tooltip.contains(
            "has no meet point on the stone as cut. Its depth is set by measurement on the sheet."
        ),
        "{tooltip}"
    );
    // A tier with no name is named by its code and angle only.
    path.design.tiers[crown].name = "  ".to_owned();
    let result = result_of(vec![path.clone()], Vec::new());
    let tooltip = card_view(&result, &path).badges[0].tooltip.clone();
    assert!(
        tooltip.starts_with(&format!("{code} (34.5\u{b0})")),
        "{tooltip}"
    );
    assert!(!tooltip.contains("(,"), "{tooltip}");
}

#[test]
fn the_smallest_facet_badge_and_row_agree() {
    let mut path = path_of(1, culet_params(), WeaknessKind::Static);
    path.base_figures.shape.smallest_facet_mm = Some(0.04);
    path.figures.shape.smallest_facet_mm = Some(0.04);
    let result = result_of(vec![path.clone()], Vec::new());
    let card = card_view(&result, &path);
    let badge = card
        .badges
        .iter()
        .find(|badge| badge.text.starts_with("Smallest facet"))
        .expect("the card shows the smallest facet badge");
    assert_eq!(badge.text, "Smallest facet 0.04 mm");
    let groups =
        crate::explore_view::figures::figure_groups(&crate::explore_view::figures::FigureInputs {
            base: &path.base_figures,
            path: &path.figures,
            display_range_deg: 90,
            base_wide: None,
            path_wide: None,
        });
    let stone = groups
        .iter()
        .find(|group| group.title == "Stone")
        .expect("the stone group is shown");
    let row = stone
        .rows
        .iter()
        .find(|row| row.label == "Smallest facet")
        .expect("the stone group has the smallest facet row");
    assert_eq!(row.path, "0.04 mm");
}

#[test]
fn the_status_line_of_a_floating_base() {
    let mut path = path_of(1, culet_params(), WeaknessKind::Static);
    path.gated.floating = vec![4];
    let mut result = result_of(vec![path.clone()], Vec::new());
    result.base.floating = vec![4];
    let card = card_view(&result, &path);
    assert_eq!(card.badges[0].text, "1 tier without a meet point");
    assert_eq!(card.badges[0].tone, BadgeTone::Neutral);
    assert_eq!(
        card.status_line,
        "One tier is without a meet point, as before; the girdle stays level."
    );
    // A girdle that was already not level in the base reads the same way, in the neutral tone.
    path.gated.girdle = GirdleState::NotLevel;
    result.base.girdle = GirdleState::NotLevel;
    let card = card_view(&result, &path);
    assert_eq!(
        card.status_line,
        "One tier is without a meet point, as before; the girdle is not level, as before."
    );
    let girdle = card
        .badges
        .iter()
        .find(|badge| badge.text == "Girdle not level")
        .expect("the card shows the girdle badge");
    assert_eq!(girdle.tone, BadgeTone::Neutral);
}
