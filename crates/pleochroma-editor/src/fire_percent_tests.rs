//! Fire is a percentage wherever this crate prints it.
//!
//! Fire rises from 6.1 % to 10.3 % across these views. The 4.2-point rise clears the band:
//! the 3.3-point floor is larger than 46 % of 6.1. The trials and sweep tables print bare numbers
//! in their cells, as for every other figure; their column titles and tooltips are what carry a
//! unit, so those are what is checked there.

use crate::{
    baseline_view::present::{card_of, cells_of},
    explore_view::{
        figures::{FigureInputs, figure_groups, target_figure},
        tests::figures,
        text::{effect_sentence, weakness_tooltip},
    },
    live_deltas::{DeltaFigure, figure_deltas},
    metric_deltas::{OpticalFigures, describe_metric_deltas, metric_rows},
    sweep::{
        RowMetrics, Sweep2dCell, Sweep2dOutcome, Sweep2dPlan, SweepMetric, SweepRow, column_views,
        dialog2d::readout, hover_text, legend_texts, legend_views, series_range_text,
    },
};
use pleochroma_cut_core::explore::{Region, Weakness, WeaknessKind, WeaknessValue};

const BEFORE: f32 = 6.1;
const AFTER: f32 = 10.3;

const fn row_figures(fire_index: f32) -> RowMetrics {
    RowMetrics {
        brilliance_pct: 60.0,
        windowing_pct: 20.0,
        extinction_pct: 20.0,
        fire_index,
        scintillation_pct: 50.0,
        yield_pct: None,
        warning_count: 0,
        has_girdle: true,
        tilt: None,
        aset: None,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
    }
}

const fn optical(fire_index: f32) -> OpticalFigures {
    OpticalFigures {
        brilliance_pct: 60.0,
        windowing_pct: 20.0,
        extinction_pct: 20.0,
        fire_index,
        scintillation_pct: 50.0,
        aset: None,
    }
}

/// Two pairs in one row: the first holds 6.1, the second 10.3.
fn pairs(first_is_own: bool) -> Sweep2dOutcome {
    let plan = Sweep2dPlan {
        tier_a: 2,
        tier_a_name: "Crown Main".to_owned(),
        current_a_deg: 34.5,
        angles_a: vec![34.5, 35.0],
        step_a_deg: 0.5,
        current_col: 0,
        tier_b: 5,
        tier_b_name: "Pavilion Main".to_owned(),
        current_b_deg: -41.0,
        angles_b: vec![-41.0],
        step_b_deg: 1.0,
        current_row: 0,
    };
    let cells = [BEFORE, AFTER]
        .into_iter()
        .enumerate()
        .map(|(col, fire)| Sweep2dCell {
            col,
            row: 0,
            angle_a: plan.angles_a[col],
            angle_b: plan.angles_b[0],
            metrics: Some(row_figures(fire)),
            notes: Vec::new(),
            is_current: first_is_own && col == 0,
        })
        .collect();
    Sweep2dOutcome {
        plan,
        requested: 2,
        cancelled: false,
        tilt_average: false,
        cells,
    }
}

fn sweep_rows() -> Vec<SweepRow> {
    [(41.0, BEFORE), (42.0, AFTER)]
        .into_iter()
        .map(|(angle_deg, fire)| SweepRow {
            angle_deg,
            is_current: false,
            metrics: Some(row_figures(fire)),
            notes: Vec::new(),
        })
        .collect()
}

/// Fails when the live strip, the figures card or its copied text prints Fire without `%`.
#[test]
fn the_strip_and_the_card_print_fire_as_a_percentage() {
    let deltas = figure_deltas(&row_figures(BEFORE), &row_figures(AFTER));
    let fire = deltas
        .iter()
        .find(|delta| delta.figure == DeltaFigure::Fire)
        .expect("a Fire row");
    assert_eq!(fire.text, "10.3 % +4.2");
    assert_eq!(fire.tooltip, "Fire: Baseline 6.1 %, now 10.3 %.");

    let cells = cells_of(&deltas);
    let cell = cells
        .iter()
        .find(|cell| cell.figure == DeltaFigure::Fire)
        .expect("a Fire cell");
    assert_eq!(
        (cell.value.as_str(), cell.delta.as_str()),
        ("10.3 %", "+4.2")
    );
    let card = card_of(&cells, "");
    for rows in [&card.open, &card.folded] {
        let row = rows.iter().find(|row| row.name == "Fire").expect("Fire");
        assert_eq!(row.value, "10.3 %");
    }
    assert!(
        card.copy_text.lines().any(|line| line == "Fire 10.3 %"),
        "{}",
        card.copy_text
    );
}

/// Fails when the compare table or its sentences print Fire without `%`.
#[test]
fn the_comparison_prints_fire_as_a_percentage() {
    let (before, after) = (optical(BEFORE), optical(AFTER));
    let rows = metric_rows(&before, &after, None);
    let row = rows.iter().find(|row| row.label == "Fire").expect("Fire");
    assert_eq!(row.before, "6.1 %");
    assert_eq!(row.after, "10.3 %");
    assert_eq!(row.change, "+4.2 %");
    let lines = describe_metric_deltas(&before, &after, None);
    assert_eq!(lines[0], "The after design shows more fire (+4.2 %).");
}

/// Fails when either angle sweep prints Fire without `%`.
#[test]
fn the_sweeps_print_fire_as_a_percentage() {
    let fire = SweepMetric::Fire;
    let rows = sweep_rows();
    assert_eq!(column_views(&[fire], &[])[0].title, "Fire %");
    assert_eq!(hover_text(&rows, 1, &[fire]), "42.00\u{b0}: Fire 10.30 %");
    assert_eq!(series_range_text(&rows, fire), "Fire 6.10 to 10.30 %");
    assert_eq!(legend_views(&rows, &[fire])[0].text, "Fire 6.10 to 10.30 %");
    assert_eq!(
        legend_texts(fire, Some((6.1, 10.3))),
        ("6.1 %".to_owned(), "10.3 %".to_owned())
    );
    for (first_is_own, expected) in [(true, "Fire 10.3 % (+4.2)"), (false, "Fire 10.3 %")] {
        let items = readout(&pairs(first_is_own), Some((1, 0)), false).items;
        assert!(
            items.iter().any(|(text, _)| text == expected),
            "{expected} in {items:?}"
        );
    }
}

/// Fails when a Design Paths row, chip, sentence or tooltip prints Fire without `%`.
#[test]
fn design_paths_print_fire_as_a_percentage() {
    let (mut base, mut path) = (figures(), figures());
    base.table_up.fire_index = BEFORE;
    path.table_up.fire_index = AFTER;
    let groups = figure_groups(&FigureInputs {
        base: &base,
        path: &path,
        display_range_deg: 30,
        base_wide: None,
        path_wide: None,
    });
    let row = groups[0]
        .rows
        .iter()
        .find(|row| row.label == "Fire")
        .expect("a Fire row");
    assert_eq!(row.base, "6.1 %");
    assert_eq!(row.path, "10.3 %");
    assert_eq!(row.change, "+4.2");
    assert_eq!(row.tooltip, "Fire: 6.1 % before, 10.3 % after.");

    let chip = target_figure(WeaknessKind::WeakFire, Region::Face, &base, &path).expect("Fire");
    assert_eq!(chip.value_text(chip.path), "10.3 %");
    assert_eq!(
        effect_sentence(WeaknessKind::WeakFire, Region::Face, &base, &path),
        "fire rises from 6.1 % to 10.3 %"
    );
    let weak = Weakness {
        kind: WeaknessKind::WeakFire,
        region: Region::Face,
        severity: 0.5,
        values: vec![
            (WeaknessValue::FireIndex, 0.4),
            (WeaknessValue::FireFloor, 1.2),
        ],
    };
    assert_eq!(weakness_tooltip(&weak), "Fire: 0.4 %\nFire floor: 1.2 %");
}
