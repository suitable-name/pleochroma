//! Tests of the compare window's optical figures and sentences.

pub(super) use super::test_support::tilt;
use super::*;
use crate::figure_change::signed;

pub(super) fn figures(
    brilliance: f32,
    windowing: f32,
    extinction: f32,
    fire: f32,
    scint: f32,
) -> OpticalFigures {
    OpticalFigures {
        brilliance_pct: brilliance,
        windowing_pct: windowing,
        extinction_pct: extinction,
        fire_index: fire,
        scintillation_pct: scint,
        aset: None,
    }
}

pub(super) fn base() -> OpticalFigures {
    figures(60.0, 20.0, 20.0, 20.0, 50.0)
}

#[test]
fn the_same_stone_twice_has_no_clear_difference() {
    assert_eq!(
        describe_metric_deltas(&base(), &base(), None),
        vec!["No clear optical difference."]
    );
}

#[test]
fn a_brighter_stone_with_less_windowing_reads_like_the_example() {
    let after = figures(68.0, 12.0, 20.0, 20.0, 50.0);
    assert_eq!(
        describe_metric_deltas(&base(), &after, None),
        vec![
            "The after design is brighter face-up (+8 %) and shows less windowing (\u{2212}8 %).",
            "Extinction, fire and scintillation are about the same.",
        ]
    );
}

#[test]
fn a_change_exactly_at_the_threshold_is_noise_and_just_over_it_is_not() {
    let at = figures(66.0, 26.0, 13.0, 20.0, 55.25);
    assert_eq!(
        describe_metric_deltas(&base(), &at, None),
        vec!["No clear optical difference."],
        "six points of Brilliance and Windowing are noise, as are these Extinction and Scintillation changes"
    );
    let over = figures(66.0_f32.next_up(), 20.0, 20.0, 20.0, 50.0);
    let lines = describe_metric_deltas(&base(), &over, None);
    assert!(lines[0].starts_with("The after design is brighter face-up (+6 %)"));
}

#[test]
fn every_figure_has_its_own_direction_and_words() {
    let after = figures(52.0, 28.0, 29.0, 9.0, 40.0);
    assert_eq!(
        describe_metric_deltas(&base(), &after, None),
        vec![
            "The after design is less bright face-up (\u{2212}8 %), shows more windowing (+8 %) and has more extinction (+9 %).",
            "It also shows less fire (\u{2212}11.0 %) and sparkles less (\u{2212}10 %).",
        ]
    );
}

#[test]
fn the_changes_are_ordered_by_importance_not_by_size() {
    // Windowing moves most, but brilliance still leads.
    let after = figures(67.0, 10.0, 20.0, 20.0, 50.0);
    let lines = describe_metric_deltas(&base(), &after, None);
    assert!(lines[0].contains("brighter face-up (+7 %) and shows less windowing (\u{2212}10 %)"));
}

#[test]
fn fire_is_judged_by_a_relative_threshold_with_a_floor() {
    // A baseline of 20 has a 9.2-point band. The 9-point rise is inside and 10.2 is outside.
    assert_eq!(
        judge(DeltaMetric::Fire, 20.0, 29.0, false).map(|c| c.tone),
        Some(Tone::Same)
    );
    let over = judge(DeltaMetric::Fire, 20.0, 30.2, false).expect("finite");
    assert_eq!(over.tone, Tone::Better);
    assert!((over.change - 10.2).abs() < 1e-3, "{}", over.change);
    // A stone with next to no fire: a 3-point rise is inside the 3.3 floor.
    assert_eq!(
        judge(DeltaMetric::Fire, 0.1, 3.1, false).map(|c| c.tone),
        Some(Tone::Same)
    );
    // Less fire is worse.
    assert_eq!(
        judge(DeltaMetric::Fire, 20.0, 9.0, false).map(|c| c.tone),
        Some(Tone::Worse)
    );
}

#[test]
fn fire_when_the_floor_controls_reports_the_plain_index_change() {
    let judged = judge(DeltaMetric::Fire, 0.1, 3.6, false).expect("finite");
    assert_eq!(judged.tone, Tone::Better);
    assert!(
        (judged.change - 3.5).abs() < 1e-6,
        "the plain difference, not a share of the floor: {}",
        judged.change
    );
    let before = figures(60.0, 20.0, 20.0, 0.1, 50.0);
    let after = figures(60.0, 20.0, 20.0, 3.6, 50.0);
    let lines = describe_metric_deltas_for(DEFAULT_SUBJECT, &before, &after, None);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("shows more fire (+3.5 %)")),
        "{lines:?}"
    );
}

#[test]
fn better_and_worse_follow_each_figures_direction() {
    let tone = |metric, before, after| judge(metric, before, after, false).map(|c| c.tone);
    assert_eq!(
        tone(DeltaMetric::Brilliance, 50.0, 60.0),
        Some(Tone::Better)
    );
    assert_eq!(tone(DeltaMetric::Brilliance, 60.0, 50.0), Some(Tone::Worse));
    assert_eq!(tone(DeltaMetric::Windowing, 20.0, 10.0), Some(Tone::Better));
    assert_eq!(tone(DeltaMetric::Windowing, 10.0, 20.0), Some(Tone::Worse));
    assert_eq!(
        tone(DeltaMetric::Extinction, 20.0, 10.0),
        Some(Tone::Better)
    );
    assert_eq!(
        tone(DeltaMetric::Scintillation, 40.0, 50.0),
        Some(Tone::Better)
    );
}

#[test]
fn the_tone_codes_are_zero_one_two() {
    assert_eq!(
        [Tone::Same, Tone::Better, Tone::Worse].map(Tone::code),
        [0, 1, 2]
    );
}

#[test]
fn a_figure_that_is_not_a_number_is_left_out_of_the_sentences() {
    let after = figures(f32::NAN, 12.0, 20.0, 20.0, 50.0);
    let lines = describe_metric_deltas(&base(), &after, None);
    assert_eq!(
        lines,
        vec![
            "The after design shows less windowing (\u{2212}8 %).",
            "Extinction, fire and scintillation are about the same.",
        ]
    );
    let all_nan = figures(f32::NAN, f32::NAN, f32::NAN, f32::NAN, f32::NAN);
    assert_eq!(
        describe_metric_deltas(&base(), &all_nan, None),
        vec!["The optical figures could not be compared."]
    );
}

#[test]
fn fire_and_scintillation_alone_lead_with_the_subject() {
    let after = figures(60.0, 20.0, 20.0, 30.0, 50.0);
    assert_eq!(
        describe_metric_deltas(&base(), &after, None),
        vec![
            "The after design shows more fire (+10.0 %).",
            "Brilliance, windowing, extinction and scintillation are about the same.",
        ]
    );
}

#[test]
fn another_subject_names_the_thing_that_changed() {
    let after = figures(68.0, 20.0, 20.0, 20.0, 50.0);
    let lines = describe_metric_deltas_for(
        "The current design",
        &base(),
        &after,
        Some((&tilt(50.0, 20.0, 20.0), &tilt(53.0, 20.0, 20.0))),
    );
    assert!(lines[0].starts_with("The current design is brighter face-up (+8 %)"));
    assert_eq!(
        lines.last().map(String::as_str),
        Some("Averaged over all tilts, the current design returns more light (+3 %).")
    );
}

#[test]
fn the_tilt_sentence_names_changes_over_2_6_points_and_otherwise_says_none() {
    let flat = describe_metric_deltas(
        &base(),
        &base(),
        Some((&tilt(50.0, 20.0, 20.0), &tilt(52.5, 17.5, 22.5))),
    );
    assert_eq!(
        flat.last().map(String::as_str),
        Some("Averaged over all tilts, there is no clear difference."),
        "2.5 points is inside the tilt band"
    );
    let moved = describe_metric_deltas(
        &base(),
        &base(),
        Some((&tilt(50.0, 20.0, 20.0), &tilt(47.0, 23.0, 20.0))),
    );
    assert_eq!(
        moved.last().map(String::as_str),
        Some(
            "Averaged over all tilts, the after design returns less light (\u{2212}3 %) and shows more windowing (+3 %)."
        )
    );
    assert_eq!(moved.len(), 2, "one table-up sentence plus the tilt one");
}

#[test]
fn the_rows_show_the_figures_the_change_and_the_verdict() {
    let after = figures(68.0, 12.0, 20.2, 30.2, 50.0);
    let rows = metric_rows(&base(), &after, None);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].label, "Brilliance");
    assert_eq!(rows[0].before, "60.0 %");
    assert_eq!(rows[0].after, "68.0 %");
    assert_eq!(rows[0].change, "+8.0 %");
    assert_eq!(rows[0].tone, Tone::Better);
    assert_eq!(rows[1].change, "\u{2212}8.0 %");
    assert_eq!(rows[1].tone, Tone::Better, "less windowing is better");
    assert_eq!(rows[2].change, "+0.2 %");
    assert_eq!(rows[2].tone, Tone::Same);
    assert_eq!(rows[3].before, "20.0 %", "Fire is a percentage");
    assert_eq!(rows[3].after, "30.2 %");
    assert_eq!(rows[3].change, "+10.2 %");
    assert_eq!(rows[4].change, "0.0 %", "no sign on a zero change");
}

#[test]
fn a_change_that_rounds_to_zero_never_reads_minus_zero() {
    assert_eq!(signed(-0.04, 1), "0.0");
    assert_eq!(signed(0.04, 1), "0.0");
    assert_eq!(signed(-0.4, 0), "0");
    assert_eq!(signed(-3.04, 1), "\u{2212}3.0");
    assert_eq!(signed(2.96, 1), "+3.0");
}

#[test]
fn a_worse_change_prints_a_true_minus() {
    let after = figures(72.0, 20.0, 20.0, 20.0, 50.0);
    let rows = metric_rows(&figures(80.0, 20.0, 20.0, 20.0, 50.0), &after, None);
    assert_eq!(rows[0].label, "Brilliance");
    assert_eq!(rows[0].change, "\u{2212}8.0 %");
    assert!(!rows[0].change.contains('-'), "{}", rows[0].change);
    assert_eq!(rows[0].tone, Tone::Worse);
    // The pattern rows print the same true minus.
    let mut before = PatternFigures::default();
    before.center.observer_pct = 27.0;
    let mut after = PatternFigures::default();
    after.center.observer_pct = 6.0;
    let pattern = pattern_rows(&before, &after);
    assert_eq!(pattern[0].change, "\u{2212}21 %");
    assert!(!pattern[0].change.contains('-'), "{}", pattern[0].change);
    // The sentences and the zone text print the same true minus.
    let lines = describe_metric_deltas(
        &figures(80.0, 20.0, 20.0, 20.0, 50.0),
        &figures(72.0, 20.0, 20.0, 20.0, 50.0),
        None,
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("less bright face-up (\u{2212}8 %)")),
        "{lines:?}"
    );
    assert!(lines.iter().all(|line| !line.contains("-8")), "{lines:?}");
    let zone = |red: f32| AsetAreaShares {
        red_pct: red,
        green_pct: 20.0,
        blue_pct: 20.0,
        leak_pct: 10.0,
        lost_pct: 10.0,
        contrast: 0.0,
    };
    assert_eq!(aset_change_text(&zone(40.0), &zone(30.0)), "Red \u{2212}10");
}

#[test]
fn tilt_rows_follow_the_table_up_rows_with_their_own_labels() {
    let rows = metric_rows(
        &base(),
        &base(),
        Some((&tilt(50.0, 20.0, 20.0), &tilt(53.0, 19.0, 20.0))),
    );
    assert_eq!(rows.len(), 8);
    assert_eq!(rows[5].label, "Tilt Brilliance");
    assert_eq!(rows[5].change, "+3.0 %");
    assert_eq!(rows[5].tone, Tone::Better);
    assert_eq!(rows[6].label, "Tilt Windowing");
    assert_eq!(
        rows[6].tone,
        Tone::Same,
        "one point of windowing is inside the tilt band"
    );
    assert_eq!(rows[7].label, "Tilt Extinction");
}

#[test]
fn a_figure_that_is_not_a_number_shows_as_not_available() {
    let after = figures(f32::NAN, 20.0, 20.0, 20.0, 50.0);
    let rows = metric_rows(&base(), &after, None);
    assert_eq!(rows[0].after, "n/a");
    assert_eq!(rows[0].change, "n/a");
    assert_eq!(rows[0].tone, Tone::Same);
}

mod thresholds;
