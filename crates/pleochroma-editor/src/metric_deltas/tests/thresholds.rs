//! Every noise band of the compare window just below, on and just above
//! it, in both directions. The bands are written here as numbers: they are what the screen must
//! do, and a band that moves shows up as a failure.
//!
//! The "before" figure is 0, or one where the difference to "after" is the band itself in
//! `f32`, so "on the band" is exact.

use super::*;

/// The tone of a change of `metric` from `before` to `after`.
fn tone(metric: DeltaMetric, before: f32, after: f32, tilt: bool) -> Tone {
    judge(metric, before, after, tilt)
        .expect("finite figures")
        .tone
}

/// Checks a band of `band` points around 0: up to it "same", past it a change, both ways.
fn assert_band(metric: DeltaMetric, band: f32, tilt: bool) {
    let rise = if metric.higher_is_better() {
        Tone::Better
    } else {
        Tone::Worse
    };
    let fall = if metric.higher_is_better() {
        Tone::Worse
    } else {
        Tone::Better
    };
    for (after, expected) in [
        (band.next_down(), Tone::Same),
        (band, Tone::Same),
        (band.next_up(), rise),
    ] {
        assert_eq!(
            tone(metric, 0.0, after, tilt),
            expected,
            "{metric:?} {after}"
        );
    }
    for (before, expected) in [
        (band.next_down(), Tone::Same),
        (band, Tone::Same),
        (band.next_up(), fall),
    ] {
        assert_eq!(
            tone(metric, before, 0.0, tilt),
            expected,
            "{metric:?} {before}"
        );
    }
}

/// The table-up bands include equality at the f32 cutoff, in both directions.
#[test]
fn every_table_up_band_is_inclusive() {
    assert_band(DeltaMetric::Brilliance, 6.0, false);
    assert_band(DeltaMetric::Windowing, 6.0, false);
    assert_band(DeltaMetric::Extinction, 7.2, false);
    assert_band(DeltaMetric::Scintillation, 5.3, false);
    assert_band(DeltaMetric::Contrast, 5.0, false);
}

/// The tilt averages share a 2.6-point band, independent of the table-up bands.
#[test]
fn the_tilt_band_is_2_6_points_inclusive() {
    assert_band(DeltaMetric::Brilliance, 2.6, true);
    assert_band(DeltaMetric::Windowing, 2.6, true);
    assert_band(DeltaMetric::Extinction, 2.6, true);
}

/// Fire uses a floor of 3.3 and a relative band of 23 at a baseline of 50.
#[test]
fn fire_has_a_relative_band_with_a_floor() {
    for (after, expected) in [
        (73.0_f32.next_down(), Tone::Same),
        (73.0, Tone::Same),
        (73.0_f32.next_up(), Tone::Better),
        (27.0_f32.next_up(), Tone::Same),
        (27.0, Tone::Same),
        (27.0_f32.next_down(), Tone::Worse),
    ] {
        assert_eq!(
            tone(DeltaMetric::Fire, 50.0, after, false),
            expected,
            "{after}"
        );
    }
    assert_band(DeltaMetric::Fire, 3.3, false);
}

/// Dark is the combined Leak and Lost share. Compare its difference to the f32 cutoff.
#[test]
fn a_zone_share_is_named_strictly_past_6_8_points() {
    let zones = |red, leak_pct, lost_pct| AsetAreaShares {
        red_pct: red,
        green_pct: 20.0,
        blue_pct: 20.0,
        leak_pct,
        lost_pct,
        contrast: 0.0,
    };
    let before = zones(0.0, 0.0, 0.0);
    for value in [6.8_f32.next_down(), 6.8] {
        let after = zones(value, 1.0, value - 1.0);
        assert_eq!(aset_change_text(&before, &after), "about the same");
        assert_eq!(aset_change_text(&after, &before), "about the same");
    }
    let outside = 6.8_f32.next_up();
    let after = zones(outside, 1.0, outside - 1.0);
    assert_eq!(aset_change_text(&before, &after), "Red +7, Dark +7");
    assert_eq!(aset_change_text(&after, &before), "Red \u{2212}7, Dark \u{2212}7");
}

/// Pattern compares the f32 difference against the f64 band. The reflection leaves below 5 %.
#[test]
fn the_pattern_sentence_and_rows_sit_on_their_limits() {
    let pattern = |observer: f32| {
        let mut figures = PatternFigures::default();
        figures.center.observer_pct = observer;
        figures
    };
    let outside = 29.1_f32;
    let inside = outside.next_down();
    assert!(f64::from(inside) < 29.1 && f64::from(outside) > 29.1);
    for (value, rise, fall) in [
        (inside, Tone::Same, Tone::Same),
        (outside, Tone::Worse, Tone::Better),
    ] {
        assert_eq!(pattern_rows(&pattern(0.0), &pattern(value))[0].tone, rise);
        assert_eq!(pattern_rows(&pattern(value), &pattern(0.0))[0].tone, fall);
    }

    let sentence = |after: f32| pattern_sentence(&pattern(40.0), &pattern(after));
    let leaves = "The viewer's reflection leaves the center.";
    let shrinks = "The viewer's reflection shrinks in the center.";
    assert_eq!(sentence(5.0_f32.next_down()), leaves);
    assert_eq!(sentence(5.0), shrinks);
    assert_eq!(sentence(5.0_f32.next_up()), shrinks);
}
