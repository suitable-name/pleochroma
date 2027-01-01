use super::*;
use crate::{
    figure_change::signed,
    metric_deltas::test_support::{standard_shares, tilt},
};

fn metrics() -> RowMetrics {
    RowMetrics {
        brilliance_pct: 20.0,
        windowing_pct: 60.0,
        extinction_pct: 20.0,
        fire_index: 10.0,
        scintillation_pct: 30.0,
        yield_pct: Some(40.0),
        warning_count: 0,
        has_girdle: true,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        tilt: None,
        aset: None,
    }
}

fn row(rows: &[FigureDelta], figure: DeltaFigure) -> Option<&FigureDelta> {
    rows.iter().find(|row| row.figure == figure)
}

fn tone(rows: &[FigureDelta], figure: DeltaFigure) -> DeltaTone {
    row(rows, figure).expect("the figure has a row").tone
}

#[test]
fn identical_metrics_are_all_the_same() {
    let rows = figure_deltas(&metrics(), &metrics());
    assert_eq!(rows.len(), 7);
    assert!(rows.iter().all(|row| row.tone == DeltaTone::Same));
    assert!(rows.iter().all(|row| row.change == 0.0));
}

#[test]
fn a_change_under_each_threshold_is_the_same() {
    let mut now = metrics();
    now.brilliance_pct += 5.5;
    now.windowing_pct -= 5.5;
    now.extinction_pct += 6.9;
    now.scintillation_pct += 5.0;
    now.fire_index += 4.4;
    now.yield_pct = Some(YIELD_NOISE_POINTS.mul_add(0.5, 40.0));
    let rows = figure_deltas(&metrics(), &now);
    for figure in [
        DeltaFigure::Brilliance,
        DeltaFigure::Windowing,
        DeltaFigure::Extinction,
        DeltaFigure::Fire,
        DeltaFigure::Scintillation,
        DeltaFigure::Yield,
    ] {
        assert_eq!(tone(&rows, figure), DeltaTone::Same, "{figure:?}");
    }
    let brilliance = row(&rows, DeltaFigure::Brilliance).expect("row");
    assert_eq!(
        brilliance.tooltip,
        "Within the noise threshold, about the same."
    );
}

/// The yield band of 0.1 points just below, on and just above it (it is compared in
/// double precision). Fails when the band moves or turns exclusive.
#[test]
fn the_yield_band_is_a_tenth_of_a_point_inclusive() {
    let yields = |value: f64| RowMetrics {
        yield_pct: Some(value),
        ..metrics()
    };
    for (after, expected) in [
        (0.1_f64.next_down(), DeltaTone::Same),
        (0.1, DeltaTone::Same),
        (0.1_f64.next_up(), DeltaTone::Better),
    ] {
        let rows = figure_deltas(&yields(0.0), &yields(after));
        assert_eq!(tone(&rows, DeltaFigure::Yield), expected, "{after}");
        let rows = figure_deltas(&yields(after), &yields(0.0));
        let fallen = match expected {
            DeltaTone::Better => DeltaTone::Worse,
            same => same,
        };
        assert_eq!(tone(&rows, DeltaFigure::Yield), fallen, "{after} falling");
    }
}

#[test]
fn a_change_over_the_threshold_goes_the_right_way_per_figure() {
    let mut now = metrics();
    now.brilliance_pct += 7.0; // higher is better
    now.windowing_pct += 7.0; // lower is better
    now.extinction_pct -= 8.0; // lower is better
    now.fire_index += 5.0; // higher is better
    now.scintillation_pct -= 6.0; // higher is better
    now.yield_pct = Some(41.0); // higher is better
    let rows = figure_deltas(&metrics(), &now);
    assert_eq!(tone(&rows, DeltaFigure::Brilliance), DeltaTone::Better);
    assert_eq!(tone(&rows, DeltaFigure::Windowing), DeltaTone::Worse);
    assert_eq!(tone(&rows, DeltaFigure::Extinction), DeltaTone::Better);
    assert_eq!(tone(&rows, DeltaFigure::Fire), DeltaTone::Better);
    assert_eq!(tone(&rows, DeltaFigure::Scintillation), DeltaTone::Worse);
    assert_eq!(tone(&rows, DeltaFigure::Yield), DeltaTone::Better);
    let mut worse_yield = metrics();
    worse_yield.yield_pct = Some(39.0);
    let rows = figure_deltas(&metrics(), &worse_yield);
    assert_eq!(tone(&rows, DeltaFigure::Yield), DeltaTone::Worse);
}

#[test]
fn the_warning_count_is_always_reported_and_any_change_counts() {
    let rows = figure_deltas(&metrics(), &metrics());
    let same = row(&rows, DeltaFigure::Warnings).expect("warnings row");
    assert_eq!(same.tone, DeltaTone::Same);
    assert_eq!(same.tooltip, "The same number of problem facets.");
    assert_eq!(DeltaFigure::Warnings.label(), "Problem Facets");
    assert_eq!(DeltaFigure::Warnings.short_label(), "Prob. Facets");

    let mut more = metrics();
    more.warning_count = 1;
    let rows = figure_deltas(&metrics(), &more);
    assert_eq!(tone(&rows, DeltaFigure::Warnings), DeltaTone::Worse);
    assert_eq!(row(&rows, DeltaFigure::Warnings).expect("row").text, "1 +1");

    let rows = figure_deltas(&more, &metrics());
    assert_eq!(tone(&rows, DeltaFigure::Warnings), DeltaTone::Better);
    assert_eq!(
        row(&rows, DeltaFigure::Warnings).expect("row").text,
        "0 \u{2212}1"
    );
}

#[test]
fn tilt_rows_need_both_sides_and_use_the_tilt_threshold() {
    let mut with_tilt = metrics();
    with_tilt.tilt = Some(tilt(0.0, 50.0, 20.0));
    // One side only: no tilt rows.
    let rows = figure_deltas(&metrics(), &with_tilt);
    assert!(rows.iter().all(|row| !row.figure.is_tilt()));
    let rows = figure_deltas(&with_tilt, &metrics());
    assert!(rows.iter().all(|row| !row.figure.is_tilt()));

    for (after, rise, fall) in [
        (2.6_f32.next_down(), DeltaTone::Same, DeltaTone::Same),
        (2.6, DeltaTone::Same, DeltaTone::Same),
        (2.6_f32.next_up(), DeltaTone::Better, DeltaTone::Worse),
    ] {
        let current = RowMetrics { tilt: Some(tilt(after, 50.0, 20.0)), ..metrics() };
        let rows = figure_deltas(&with_tilt, &current);
        assert_eq!(rows.len(), 10);
        assert_eq!(tone(&rows, DeltaFigure::TiltBrilliance), rise);
        let reversed = figure_deltas(&current, &with_tilt);
        assert_eq!(tone(&reversed, DeltaFigure::TiltBrilliance), fall);
    }
}

#[test]
fn a_missing_yield_leaves_the_yield_row_out() {
    let mut none = metrics();
    none.yield_pct = None;
    let rows = figure_deltas(&none, &metrics());
    assert!(row(&rows, DeltaFigure::Yield).is_none());
    let rows = figure_deltas(&metrics(), &none);
    assert!(row(&rows, DeltaFigure::Yield).is_none());
    assert_eq!(rows.len(), 6);
}

#[test]
fn the_text_carries_the_value_and_the_signed_change() {
    let mut now = metrics();
    now.brilliance_pct = 21.8;
    now.windowing_pct = 57.0;
    now.fire_index = 10.2;
    let rows = figure_deltas(&metrics(), &now);
    assert_eq!(
        row(&rows, DeltaFigure::Brilliance).expect("row").text,
        "21.8 % +1.8"
    );
    assert_eq!(
        row(&rows, DeltaFigure::Windowing).expect("row").text,
        "57.0 % \u{2212}3.0"
    );
    assert_eq!(
        row(&rows, DeltaFigure::Fire).expect("row").text,
        "10.2 % +0.2"
    );
    let windowing = row(&rows, DeltaFigure::Windowing).expect("row");
    assert_eq!(windowing.tone, DeltaTone::Same);
    assert_eq!(
        windowing.tooltip,
        "Within the noise threshold, about the same."
    );

    now.windowing_pct = 53.0;
    let rows = figure_deltas(&metrics(), &now);
    let windowing = row(&rows, DeltaFigure::Windowing).expect("row");
    assert_eq!(windowing.text, "53.0 % \u{2212}7.0");
    assert_eq!(windowing.tone, DeltaTone::Better);
    assert_eq!(windowing.tooltip, "Windowing: Baseline 60.0 %, now 53.0 %.");
}

#[test]
fn a_zero_change_carries_no_sign() {
    assert_eq!(signed(0.0, 1), "0.0");
    assert_eq!(signed(-0.01, 1), "0.0");
    assert_eq!(signed(1.84, 1), "+1.8");
    assert_eq!(signed(-3.0, 1), "\u{2212}3.0");
}

fn with_contrast(contrast: f32) -> RowMetrics {
    RowMetrics {
        aset: Some(standard_shares(contrast)),
        ..metrics()
    }
}

#[test]
fn every_figures_index_is_its_position_in_all_and_contrast_comes_last() {
    for (position, figure) in DeltaFigure::ALL.iter().enumerate() {
        assert_eq!(figure.index(), position, "{figure:?}");
    }
    assert_eq!(DeltaFigure::ALL.len(), 11);
    assert_eq!(DeltaFigure::ALL[10], DeltaFigure::Contrast);
    assert_eq!(DeltaFigure::Contrast.index(), 10);
}

#[test]
fn contrast_has_its_names_is_no_percentage_and_higher_is_better() {
    assert_eq!(DeltaFigure::Contrast.label(), "Contrast");
    assert_eq!(DeltaFigure::Contrast.short_label(), "Contr.");
    assert!(!DeltaFigure::Contrast.is_percent());
    assert!(!DeltaFigure::Contrast.is_tilt());
    assert!(DeltaFigure::Contrast.higher_is_better());
    assert_eq!(DeltaFigure::Contrast.value(&metrics()), None);
    assert_eq!(
        DeltaFigure::Contrast.value(&with_contrast(27.5)),
        Some(27.5)
    );
}

#[test]
fn the_contrast_row_needs_both_sides_and_uses_the_five_point_threshold() {
    let rows = figure_deltas(&metrics(), &with_contrast(20.0));
    assert!(row(&rows, DeltaFigure::Contrast).is_none());
    let rows = figure_deltas(&with_contrast(20.0), &metrics());
    assert!(row(&rows, DeltaFigure::Contrast).is_none());

    let baseline = with_contrast(20.0);
    for (after, rise, fall) in [
        (25.0_f32.next_down(), DeltaTone::Same, DeltaTone::Same),
        (25.0, DeltaTone::Same, DeltaTone::Same),
        (25.0_f32.next_up(), DeltaTone::Better, DeltaTone::Worse),
    ] {
        let current = with_contrast(after);
        assert_eq!(tone(&figure_deltas(&baseline, &current), DeltaFigure::Contrast), rise);
        assert_eq!(tone(&figure_deltas(&current, &baseline), DeltaFigure::Contrast), fall);
    }
    let rows = figure_deltas(&baseline, &with_contrast(26.0));
    let contrast = row(&rows, DeltaFigure::Contrast).expect("row");
    assert_eq!(contrast.text, "26.0 +6.0");
    assert_eq!(contrast.tooltip, "Contrast: Baseline 20.0, now 26.0.");
}

#[test]
fn the_contrast_row_follows_the_tilt_rows() {
    let mut before = with_contrast(20.0);
    let mut after = with_contrast(30.0);
    before.tilt = Some(tilt(30.0, 50.0, 20.0));
    after.tilt = Some(tilt(30.0, 50.0, 20.0));
    let rows = figure_deltas(&before, &after);
    let order: Vec<usize> = rows.iter().map(|row| row.figure.index()).collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
    assert_eq!(order.last(), Some(&10));
}
