//! Tests of the compare window's zone (ASET) figures, contrast and pattern rows.

use super::{
    test_support::{shares, standard_shares},
    tests::{base, figures, tilt},
    *,
};
use pleochroma::{geometry::cuts::StandardGemCuts, optics::materials::GemMaterial};

fn with_contrast(mut figures: OpticalFigures, contrast: f32) -> OpticalFigures {
    figures.aset = Some(standard_shares(contrast));
    figures
}

#[test]
fn contrast_is_judged_with_a_five_point_threshold_and_higher_is_better() {
    assert!((CONTRAST_NOISE_POINTS - 5.0).abs() < f64::EPSILON);
    assert!((ASET_NOISE_POINTS - 6.8).abs() < f64::EPSILON);
    assert!(DeltaMetric::Contrast.higher_is_better());
    assert!(!DeltaMetric::Contrast.is_main());
    assert_eq!(DeltaMetric::ALL[5], DeltaMetric::Contrast);
    let tone = |before, after| judge(DeltaMetric::Contrast, before, after, false).map(|c| c.tone);
    assert_eq!(tone(20.0, 25.0), Some(Tone::Same), "five points are noise");
    assert_eq!(tone(20.0, 15.0), Some(Tone::Same));
    assert_eq!(tone(20.0, 25.5), Some(Tone::Better));
    assert_eq!(tone(20.0, 14.5), Some(Tone::Worse));
    let moved = judge(DeltaMetric::Contrast, 20.0, 29.0, false).expect("finite");
    assert!(
        (moved.change - 9.0).abs() < 1e-4,
        "points, not a relative change"
    );
}

#[test]
fn contrast_value_is_not_a_number_without_zone_figures() {
    assert!(DeltaMetric::Contrast.value(&base()).is_nan());
    let measured = with_contrast(base(), 27.5);
    assert!((DeltaMetric::Contrast.value(&measured) - 27.5).abs() < 1e-6);
    assert_eq!(judge(DeltaMetric::Contrast, f32::NAN, 20.0, false), None);
}

#[test]
fn a_contrast_change_reads_in_the_it_also_sentence_without_a_percent_sign() {
    let before = with_contrast(base(), 20.0);
    let after = with_contrast(figures(68.0, 20.0, 20.0, 20.0, 50.0), 29.0);
    assert_eq!(
        describe_metric_deltas(&before, &after, None),
        vec![
            "The after design is brighter face-up (+8 %).",
            "It also has more contrast (+9).",
            "Windowing, extinction, fire and scintillation are about the same.",
        ]
    );
    let less = with_contrast(base(), 8.0);
    let lines = describe_metric_deltas(&before, &less, None);
    assert_eq!(lines[0], "The after design has less contrast (\u{2212}12).");
}

#[test]
fn contrast_inside_the_noise_joins_the_same_list_as_the_lower_case_word() {
    let before = with_contrast(base(), 20.0);
    let after = with_contrast(figures(68.0, 20.0, 20.0, 20.0, 50.0), 23.0);
    assert_eq!(
        describe_metric_deltas(&before, &after, None),
        vec![
            "The after design is brighter face-up (+8 %).",
            "Windowing, extinction, fire, scintillation and contrast are about the same.",
        ]
    );
    assert_eq!(
        describe_metric_deltas(&before, &before, None),
        vec!["No clear optical difference."]
    );
}

#[test]
fn a_stone_without_zone_figures_adds_nothing_about_contrast() {
    let measured = with_contrast(base(), 20.0);
    let after = figures(64.0, 17.0, 20.0, 20.0, 50.0);
    for lines in [
        describe_metric_deltas(&measured, &after, None),
        describe_metric_deltas(&after, &measured, None),
    ] {
        assert!(
            lines.iter().all(|line| !line.contains("contrast")),
            "{lines:?}"
        );
    }
    assert_eq!(metric_rows(&measured, &after, None).len(), 5);
    assert_eq!(metric_rows(&after, &measured, None).len(), 5);
}

#[test]
fn the_contrast_row_follows_scintillation_and_has_no_unit() {
    let before = with_contrast(base(), 20.0);
    let after = with_contrast(base(), 29.0);
    let rows = metric_rows(&before, &after, None);
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[5].label, "Contrast");
    assert_eq!(rows[5].before, "20.0");
    assert_eq!(rows[5].after, "29.0");
    assert_eq!(rows[5].change, "+9.0");
    assert_eq!(rows[5].tone, Tone::Better);
    let worse = metric_rows(&after, &before, None);
    assert_eq!(worse[5].change, "\u{2212}9.0");
    assert_eq!(worse[5].tone, Tone::Worse);
    let same = metric_rows(&before, &with_contrast(base(), 22.0), None);
    assert_eq!(same[5].tone, Tone::Same);
}

#[test]
fn tilt_rows_follow_the_contrast_row() {
    let before = with_contrast(base(), 20.0);
    let rows = metric_rows(
        &before,
        &before,
        Some((&tilt(50.0, 20.0, 20.0), &tilt(52.0, 19.0, 20.0))),
    );
    assert_eq!(rows.len(), 9);
    assert_eq!(rows[5].label, "Contrast");
    assert_eq!(rows[6].label, "Tilt Brilliance");
    assert_eq!(rows[8].label, "Tilt Extinction");
}

#[test]
fn the_zone_change_names_the_two_largest_moves() {
    let before = standard_shares(20.0);
    let after = shares(44.0, 20.0, 3.0, 5.0, 0.0, 20.0);
    assert_eq!(
        aset_change_text(&before, &after),
        "Blue \u{2212}17, Dark \u{2212}15"
    );
    let swapped = aset_change_text(&after, &before);
    assert_eq!(swapped, "Blue +17, Dark +15");
}

#[test]
fn the_zone_change_ignores_small_moves_and_breaks_ties_in_zone_order() {
    let before = standard_shares(20.0);
    assert_eq!(aset_change_text(&before, &before), "about the same");
    let inside = shares(46.0, 14.0, 20.0, 13.0, 7.0, 20.0);
    assert_eq!(
        aset_change_text(&before, &inside),
        "about the same",
        "six points is noise, and Dark is the combined Leak and Lost share"
    );
    let over = shares(47.0, 16.0, 17.0, 10.0, 10.0, 20.0);
    assert_eq!(aset_change_text(&before, &over), "Red +7");
    let tied = shares(48.0, 12.0, 23.0, 9.0, 8.0, 20.0);
    assert_eq!(aset_change_text(&before, &tied), "Red +8, Green \u{2212}8");
}

#[test]
fn the_zone_change_counts_dark_as_leak_plus_lost() {
    let before = standard_shares(20.0);
    let after = shares(36.0, 18.0, 18.0, 14.0, 14.0, 20.0);
    assert_eq!(aset_change_text(&before, &after), "Dark +8");
    assert_eq!(aset_change_text(&after, &before), "Dark \u{2212}8");
}

#[test]
fn a_traced_stone_carries_zone_figures_and_a_contrast_in_range() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let figures = measure_table_up(&planes, &material);
    let aset = figures.aset.expect("a traced stone has zone figures");
    assert!((0.0..=100.0).contains(&aset.contrast), "{}", aset.contrast);
    assert!(
        (DeltaMetric::Contrast.value(&figures) - aset.contrast).abs() < f32::EPSILON,
        "the delta figure is the stone's Contrast"
    );
    let rows = metric_rows(&figures, &figures, None);
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[5].tone, Tone::Same);
}

fn pattern_with(observer: f32, static_pct: f32, evenness: f32) -> PatternFigures {
    let mut figures = PatternFigures::default();
    figures.center.observer_pct = observer;
    figures.center.static_pct = static_pct;
    figures.center.zone_evenness = evenness;
    figures
}

#[test]
fn the_pattern_rows_follow_contrast_and_come_before_the_tilt_rows() {
    let (was, now) = (
        pattern_with(37.0, 11.0, 0.22),
        pattern_with(6.0, 41.0, 0.55),
    );
    let (tilt_was, tilt_now) = (tilt(70.0, 10.0, 10.0), tilt(71.0, 9.0, 9.0));
    let optical = with_contrast(base(), 20.0);
    let rows = metric_rows_with_pattern(
        &optical,
        &optical,
        Some((&was, &now)),
        Some((&tilt_was, &tilt_now)),
    );
    assert_eq!(rows.len(), 6 + PATTERN_ROW_COUNT + 3);
    assert_eq!(rows[5].label, "Contrast");
    assert_eq!(rows[6].label, PATTERN_REFLECTION_LABEL);
    assert_eq!(rows[8].label, PATTERN_LIGHT_MIX_LABEL);
    assert_eq!(rows[9].label, "Tilt Brilliance");
    assert_eq!(rows[6].before, "37 %");
    assert_eq!(rows[6].after, "6 %");
    assert_eq!(rows[6].tone, Tone::Better);
    assert_eq!(rows[7].tone, Tone::Worse);
    assert_eq!(rows[8].after, "55");
    assert_eq!(rows[8].tone, Tone::Better);
}

#[test]
fn a_pattern_change_inside_the_band_is_the_same() {
    let rows = pattern_rows(
        &pattern_with(20.0, 30.0, 0.5),
        &pattern_with(20.5, 29.0, 0.5),
    );
    assert!(rows.iter().all(|row| row.tone == Tone::Same));
}

#[test]
fn metric_rows_has_no_pattern_rows() {
    assert_eq!(metric_rows(&base(), &base(), None).len(), 5);
}

#[test]
fn the_pattern_sentence_names_what_moved() {
    let was = pattern_with(39.0, 11.0, 0.42);
    let now = pattern_with(3.0, 41.0, 0.42);
    assert_eq!(
        pattern_sentence(&was, &now),
        "The viewer's reflection leaves the center; the center turns calmer when rocked."
    );
    assert_eq!(
        pattern_sentence(&was, &was),
        "The pattern of the center is about the same."
    );
}

#[test]
fn a_reflection_under_five_percent_leaves_the_center() {
    let was = pattern_with(40.0, 30.0, 0.5);
    assert_eq!(
        pattern_sentence(&was, &pattern_with(4.9, 30.0, 0.5)),
        "The viewer's reflection leaves the center."
    );
    assert_eq!(
        pattern_sentence(&was, &pattern_with(5.0, 30.0, 0.5)),
        "The viewer's reflection shrinks in the center."
    );
}

#[test]
fn every_pattern_sentence_phrase_is_reachable() {
    let still = pattern_with(40.0, 50.0, 0.50);
    assert_eq!(
        pattern_sentence(&still, &pattern_with(71.0, 50.0, 0.50)),
        "The viewer's reflection grows in the center."
    );
    assert_eq!(
        pattern_sentence(&pattern_with(71.0, 50.0, 0.50), &still),
        "The viewer's reflection shrinks in the center."
    );
    assert_eq!(
        pattern_sentence(&still, &pattern_with(3.0, 50.0, 0.50)),
        "The viewer's reflection leaves the center."
    );
    assert_eq!(
        pattern_sentence(&pattern_with(40.0, 18.0, 0.50), &still),
        "The center turns calmer when rocked."
    );
    assert_eq!(
        pattern_sentence(&still, &pattern_with(40.0, 18.0, 0.50)),
        "The center turns livelier when rocked."
    );
    assert_eq!(
        pattern_sentence(&pattern_with(40.0, 50.0, 0.19), &still),
        "The center shows more kinds of light."
    );
    assert_eq!(
        pattern_sentence(&still, &pattern_with(40.0, 50.0, 0.19)),
        "The center shows fewer kinds of light."
    );
    assert_eq!(
        pattern_sentence(&still, &still),
        "The pattern of the center is about the same."
    );
}

#[test]
fn a_pattern_row_with_a_value_that_is_not_a_number_reads_not_available() {
    let measured = pattern_with(20.0, 30.0, 0.5);
    let missing = pattern_with(f32::NAN, 30.0, 0.5);
    for (was, now) in [(&missing, &measured), (&measured, &missing)] {
        let rows = pattern_rows(was, now);
        assert_eq!(rows[0].label, PATTERN_REFLECTION_LABEL);
        assert_eq!(rows[0].before, "n/a");
        assert_eq!(rows[0].after, "n/a");
        assert_eq!(rows[0].change, "n/a");
        assert_eq!(rows[0].tone, Tone::Same);
        assert_eq!(
            rows[1].tone,
            Tone::Same,
            "the other rows are still measured"
        );
    }
}
