//! The pattern state the strip has with its rows, and what the "Rate the Pattern" row says.

use super::*;

/// Both texts of the row and the note under the sentences.
fn row_texts(metrics: &SessionMetrics) -> (String, String, String) {
    let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    (strip.pattern_missing, strip.pattern_missing_hint, strip.note)
}

/// Two rated sides with empty figures and maps.
fn rated() -> PatternOutcome {
    let side = || {
        let maps = || SideMaps {
            static_map: MapPixels { rgba: Vec::new() },
            reflection_map: MapPixels { rgba: Vec::new() },
        };
        RatedSide {
            figures: PatternFigures::default(),
            maps: PaletteMaps {
                standard: maps(),
                high_contrast: maps(),
            },
        }
    };
    PatternOutcome::Rated(Box::new([side(), side()]))
}

#[test]
fn a_strip_with_rows_always_has_a_pattern_state() {
    let solving = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&solving);
    let state = |metrics: &SessionMetrics| {
        let strip = metrics.strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
        assert_ne!(strip.rows, [] as [MetricRow; 0]);
        strip.pattern_state
    };
    assert_eq!(state(&metrics), PATTERN_UNRATED, "not started");
    let request = metrics.begin_pattern(&solving).expect("started");
    assert_eq!(state(&metrics), PATTERN_RATING);
    assert!(metrics.pattern_finished(request.run, PatternOutcome::Stopped));
    assert_eq!(state(&metrics), PATTERN_UNRATED, "stopped");
    let request = metrics.begin_pattern(&solving).expect("asked again");
    assert!(metrics.pattern_failed_to_start(request.run, "no thread".to_owned()));
    assert_eq!(state(&metrics), PATTERN_UNRATED, "not started thread");

    let one_solving = session(round_brilliant(), unsolvable());
    let strip = SessionMetrics::measure(&one_solving).strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert_eq!(strip.rows, [] as [MetricRow; 0]);
    assert_eq!(strip.pattern_state, PATTERN_NONE);
}

#[test]
fn the_rate_row_says_which_of_three_states_it_is_in() {
    let solving = session(round_brilliant(), steeper_crown());
    let mut metrics = SessionMetrics::measure(&solving);
    let owned = |row: &str, hint: &str, note: &str| {
        (row.to_owned(), hint.to_owned(), note.to_owned())
    };
    let not_rated = owned(
        "Pattern: not rated yet",
        "The rating of both stones starts by itself in a moment.",
        "",
    );
    assert_eq!(row_texts(&metrics), not_rated);

    let request = metrics.begin_pattern(&solving).expect("started");
    let measuring = owned(
        "Pattern: measuring",
        "The viewer's reflection, the static area and the light mix of both stones are being \
         measured.",
        "",
    );
    assert_eq!(row_texts(&metrics), measuring);

    let reason = "The pattern rating could not start: no thread.";
    assert!(metrics.pattern_failed_to_start(request.run, reason.to_owned()));
    let failed = owned("Pattern: rating failed", reason, reason);
    assert_eq!(row_texts(&metrics), failed);
    for (row, ..) in [&not_rated, &measuring, &failed] {
        assert!(row.chars().count() <= 28, "{row}");
    }

    let request = metrics.begin_pattern(&solving).expect("asked again");
    assert!(metrics.pattern_finished(request.run, rated()));
    assert_eq!(row_texts(&metrics), owned("", "", ""));

    let one_solving = session(round_brilliant(), unsolvable());
    let strip = SessionMetrics::measure(&one_solving).strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert_eq!(strip.pattern_missing, "");
    assert_eq!(strip.pattern_missing_hint, "");
}
