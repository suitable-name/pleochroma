//! The other chapters' texts about the optical figures, compared with the app and the figure
//! model. The figures chapter is tested in `manual_figures.rs`.
//!
//! Each test reads a section by its heading or an entry by its term, never by a line range.


use pleochroma_cut::gui::help::manual;
use pleochroma_cut_core::explore::sense::{S5_TABLE_UP_LIMIT_PCT, S5_TILT_LIMIT_PCT};
use pleochroma_cut_test_support::markdown::{flat, glossary_entry, missing, section, section_lines};
use pleochroma::color::metrics::{
    FIRE_BLUE_NM, FIRE_RED_NM, FIRE_SPREAD_HI_MM, FIRE_SPREAD_LO_MM, PROFILE_AZIMUTHS_DEG,
    REFERENCE_DISTANCE_MM, ROCK_DEG, TILT_ANGLES_DEG,
};
use pleochroma_editor::{
    baseline_view::present::display_rank,
    figure_change::{
        ASET_NOISE_POINTS, BRILLIANCE_NOISE_POINTS, CONTRAST_NOISE_POINTS, EXTINCTION_NOISE_POINTS,
        FIRE_NOISE_FLOOR, FIRE_NOISE_RELATIVE, OPTIMIZE_PATTERN_ROW_NOISE_POINTS,
        PATTERN_NOISE_POINTS, SCINTILLATION_NOISE_POINTS, SHAPE_NOISE_POINTS, TILT_NOISE_POINTS,
        WINDOWING_NOISE_POINTS, YIELD_NOISE_POINTS,
    },
    figure_limits::{
        BRILLIANCE_CHECK_BELOW_PCT, BRILLIANCE_MARGIN_POINTS, BRILLIANCE_PROBLEM_BELOW_PCT,
        EXTINCTION_CHECK_PCT, EXTINCTION_FLAG_PCT, EXTINCTION_LIMIT_PCT, EXTINCTION_MARGIN_POINTS,
        EXTINCTION_PROBLEM_PCT, WINDOWING_CHECK_PCT, WINDOWING_CHECK_READS_TILT, WINDOWING_FLAG_PCT,
        WINDOWING_LIMIT_PCT, WINDOWING_MARGIN_POINTS, WINDOWING_PROBLEM_PCT, WINDOWING_TILT_CHECK_PCT,
        WINDOWING_TILT_PROBLEM_PCT,
    },
    live_deltas::DeltaFigure,
};

const TILT_GRAPH: &str = include_str!("../docs/manual/32-how-the-figures-are-measured.md");
const VIEWING: &str = include_str!("../docs/manual/02-catalogue-and-viewing.md");
const SOLVING: &str = include_str!("../docs/manual/05-solving.md");
const MATERIALS: &str = include_str!("../docs/manual/06-materials-and-refractive-index.md");
const OPTIMIZE: &str = include_str!("../docs/manual/08-deep-solve-optimize-adopt.md");
const HISTORY: &str = include_str!("../docs/manual/18-history-and-variants.md");
const RENDERING: &str = include_str!("../docs/manual/09-rendering-and-export.md");
const TROUBLE: &str = include_str!("../docs/manual/12-troubleshooting-and-limitations.md");
const COMPARE: &str = include_str!("../docs/manual/14-retarget-snapshot-compare-tilt-curves.md");
const SWEEP: &str = include_str!("../docs/manual/21-angle-sweeps.md");
const GLOSSARY: &str = include_str!("../docs/manual/appendix-a-glossary.md");
const PATHS: &str = include_str!("../docs/manual/31-design-paths.md");

const THRESHOLDS: &str = "Where the Thresholds Come From";
const BASELINE: &str = "The Figures Card: Your Figures and What Changed";
const TILT: &str = "Reading the Tilt Chart";
const SPEED: &str = "How Fast Is It";
const DIAGNOSTICS: &str = "Optical Diagnostics";
const UNDER_PICTURES: &str = "The Numbers Under the Pictures";

/// The entry of `term` in the manual's glossary.
fn entry(term: &str) -> Option<String> {
    glossary_entry(GLOSSARY, term)
}

/// The verdict's figures are said to be rated under the Grading tray.
///
/// Fails on "under the viewport's lighting".
#[test]
fn chapter_five_names_the_grading_tray_for_the_verdict() {
    let text = section(SOLVING, THRESHOLDS);
    assert!(text.contains("under the Grading tray"), "{text}");
    assert!(!text.contains("under the viewport's lighting"), "{text}");
}

const LIMIT_TABLE: [&str; 5] = [
    "| Figure | Check | Problem |",
    "|---|---|---|",
    "| Windowing (part of the face that is see-through) | above 15 % | above 28 % |",
    "| Extinction (part of the face that reads dark) | above 33 % | above 53 % |",
    "| Brilliance (light back through the stone to the eye, table up) | below 27 % | below 12 % |",
];

const BAND_TABLE: [&str; 10] = [
    "| Figure | Reads \"same\" when it moved by no more than |",
    "| --- | --- |",
    "| Brilliance | 6 points |",
    "| Windowing | 6 points |",
    "| Extinction | 7.2 points |",
    "| Scintillation | 5.3 points |",
    "| Contrast | 5 points |",
    "| Fire | the larger of 3.3 percentage points and 46 % of the before value |",
    "| Yield | 0.1 percentage points |",
    "| Tilt averages and windowing at small tilts | 2.6 points |",
];

fn table_at<'a>(chapter: &'a str, heading: &str, header: &str) -> Vec<&'a str> {
    section_lines(chapter, heading)
        .into_iter()
        .map(str::trim)
        .skip_while(|line| *line != header)
        .take_while(|line| line.starts_with('|'))
        .collect()
}

const TILT_LIMIT_CLAUSE: &str = "The separate 10\u{b0} tilt windowing limits are above 16 % for \
    Check and above 31 % for Problem. Tilt windowing does not feed the verdict.";

#[test]
fn the_manual_limits_equal_figure_limits() {
    assert_eq!(
        [
            WINDOWING_CHECK_PCT, WINDOWING_PROBLEM_PCT, EXTINCTION_CHECK_PCT,
            EXTINCTION_PROBLEM_PCT, BRILLIANCE_CHECK_BELOW_PCT, BRILLIANCE_PROBLEM_BELOW_PCT,
            WINDOWING_TILT_CHECK_PCT, WINDOWING_TILT_PROBLEM_PCT, WINDOWING_FLAG_PCT,
            EXTINCTION_FLAG_PCT,
        ].map(f32::to_bits),
        [15.0_f32, 28.0, 33.0, 53.0, 27.0, 12.0, 16.0, 31.0, 10.0, 9.0].map(f32::to_bits)
    );
    assert_eq!(table_at(SOLVING, THRESHOLDS, LIMIT_TABLE[0]), LIMIT_TABLE);
    assert!(section(SOLVING, THRESHOLDS).contains(TILT_LIMIT_CLAUSE));
}

const FLAG_CLAUSES: [&str; 2] = [
    "Windowing (percentage of the face that is see-through, amber above 10 %)",
    "Extinction (percentage of the face that reads dark and is not a window, amber above 9 %)",
];

const BASELINE_BANDS: &str = "The thresholds are 6 points for Brilliance, 6 for Windowing, \
    7.2 for Extinction, 5.3 for Scintillation, 5 for Contrast, 2.6 for tilt averages and \
    0.1 percentage points for Yield. For Fire, use the larger of 3.3 percentage points \
    and 46 % of the before value.";

const GLOSSARY_BANDS: &str = "Brilliance and Windowing each use 6 points, Extinction 7.2, \
    Scintillation 5.3, Contrast 5 and tilt readings 2.6. For Fire, use the larger of 3.3 \
    percentage points and 46 % of the before value. Yield uses 0.1 percentage points.";

#[test]
fn the_manual_bands_and_flags_equal_the_code() {
    assert_eq!(
        [
            BRILLIANCE_NOISE_POINTS, WINDOWING_NOISE_POINTS, EXTINCTION_NOISE_POINTS,
            SCINTILLATION_NOISE_POINTS, CONTRAST_NOISE_POINTS, FIRE_NOISE_FLOOR,
            FIRE_NOISE_RELATIVE, YIELD_NOISE_POINTS, TILT_NOISE_POINTS, ASET_NOISE_POINTS,
            PATTERN_NOISE_POINTS, OPTIMIZE_PATTERN_ROW_NOISE_POINTS, SHAPE_NOISE_POINTS,
        ].map(f64::to_bits),
        [6.0_f64, 6.0, 7.2, 5.3, 5.0, 3.3, 0.46, 0.1, 2.6, 6.8, 29.1, 30.0, 0.2]
            .map(f64::to_bits)
    );
    assert_eq!(table_at(COMPARE, UNDER_PICTURES, BAND_TABLE[0]), BAND_TABLE);
    let compare = section(COMPARE, UNDER_PICTURES);
    assert!(compare.contains(
        "Dark is the sum of Leak and Lost for each side. The words show up to two of the largest \
         moves, each greater than 6.8 percentage points in either direction"
    ));
    assert!(compare.contains("The tilt band applies to the reported averages and to windowing \
         readings at 5\u{b0}, 10\u{b0}, 15\u{b0} and 20\u{b0}."));
    for clause in FLAG_CLAUSES {
        assert!(section(VIEWING, "The Picture of the Stone").contains(clause), "{clause}");
    }
    assert!(flat(TILT_GRAPH).contains(
        "a *higher* Contrast is counted as better, and a change of no more than *5 points* reads"
    ));
    assert!(section(SOLVING, BASELINE).contains(
        "a dash in gray means at or below the threshold, which counts as the same"
    ));
    assert!(section(SOLVING, BASELINE).contains(BASELINE_BANDS));
    let glossary = entry("Noise threshold").expect("the glossary's entry");
    assert!(glossary.contains("A move at or below that threshold reads \"about the same\"."));
    assert!(glossary.contains(GLOSSARY_BANDS));
}

const RANGE_CLAUSES: [&str; 3] = [
    "An index fails if its table-up or tilted windowing is above 16 % and exceeds the design's \
         own value for that same reading by more than 8 percentage points.",
    "An index fails if tilted brilliance falls more than 8 percentage points below the design's \
         own tilted brilliance.",
    "It also fails if tilted extinction is above 32 % and exceeds the design's own tilted \
         extinction by more than 10 percentage points.",
];

const SMALL_TILT_CLAUSE: &str = "The table-up reading must be below 15 %, and at least one of the \
    readings at 5\u{b0}, 10\u{b0} or 15\u{b0} must be 16 % or higher. The 20\u{b0} reading is shown for reference.";

#[test]
fn the_manual_states_range_and_path_reading_rules() {
    assert_eq!(
        [
            WINDOWING_LIMIT_PCT, WINDOWING_MARGIN_POINTS, BRILLIANCE_MARGIN_POINTS,
            EXTINCTION_LIMIT_PCT, EXTINCTION_MARGIN_POINTS, S5_TABLE_UP_LIMIT_PCT,
            S5_TILT_LIMIT_PCT,
        ].map(f32::to_bits),
        [16.0_f32, 8.0, 8.0, 32.0, 10.0, 15.0, 16.0].map(f32::to_bits)
    );
    let range = section(MATERIALS, "The Traced RI Range");
    for clause in RANGE_CLAUSES {
        assert!(range.contains(clause), "{clause}");
    }
    assert!(section(PATHS, "What the App Sees").contains(SMALL_TILT_CLAUSE));
    assert!(section(COMPARE, UNDER_PICTURES).contains(
        "A move of 29.1 points or less in a pattern row reads \"same\"."
    ));
    assert!(flat(HISTORY).contains(
        "Contrast of the face. These four rows read \"same\" for changes of 29.1 points or less."
    ));
    let detail = section(PATHS, "The Detail Page");
    assert!(detail.contains(
        "Rocked pattern rows use 29.1 in the figure's displayed units, including degrees for \
         direction spread. The proportions of the stone use 0.2 points."
    ));
    assert!(section(OPTIMIZE, "Pattern Rows").contains(
        "Each value is rounded to whole points before the change is worked out. A change of 30 \
         points or less reads \"same\" on these four result rows."
    ));
}

#[test]
fn manual_calibration_checks_reject_misplaced_and_wrong_values() {
    let bad_limits = SOLVING.replacen("| above 15 % | above 28 % |", "| above 28 % | above 15 % |", 1);
    assert_ne!(table_at(&bad_limits, THRESHOLDS, LIMIT_TABLE[0]), LIMIT_TABLE);
    let bad_bands = COMPARE.replacen("| Extinction | 7.2 points |", "| Extinction | 6 points |", 1);
    assert_ne!(table_at(&bad_bands, UNDER_PICTURES, BAND_TABLE[0]), BAND_TABLE);
    let bad_baseline = SOLVING.replacen("7.2 for Extinction", "6 for Extinction", 1);
    assert!(!section(&bad_baseline, BASELINE).contains(BASELINE_BANDS));
    let bad_glossary = GLOSSARY.replacen("46 % of the before", "5 % of the before", 1);
    let glossary = glossary_entry(&bad_glossary, "Noise threshold").expect("the glossary's entry");
    assert!(!glossary.contains(GLOSSARY_BANDS));
    let range = section(MATERIALS, "The Traced RI Range");
    let bad_range = range.replacen(
        "its table-up or tilted windowing is above 16 %",
        "its table-up or tilted windowing is at least 16 %",
        1,
    );
    assert_ne!(bad_range, range);
    assert!(!bad_range.contains(RANGE_CLAUSES[0]));
    assert!(bad_range.contains(RANGE_CLAUSES[1]));
    assert!(bad_range.contains(RANGE_CLAUSES[2]));

    let paths = section(PATHS, "What the App Sees");
    let bad_tilt = paths.replacen(
        "or 15\u{b0} must be 16 % or higher",
        "or 20\u{b0} must be 16 % or higher",
        1,
    );
    assert_ne!(bad_tilt, paths);
    assert!(!bad_tilt.contains(SMALL_TILT_CLAUSE));
}

/// The Baseline part keeps the zones' independence of the lighting and states the dimmed
/// figures as the app shows them.
///
/// Fails on "stay overhead" and on the quote of words the app draws nowhere.
#[test]
fn chapter_five_no_longer_says_the_zones_stay_overhead() {
    let text = section(SOLVING, BASELINE);
    assert!(
        text.contains("the Zones shares do not depend on the lighting"),
        "{text}"
    );
    for stale in ["stay overhead", "viewer's shadow", "Out of Date"] {
        assert!(!text.contains(stale), "still says {stale:?}");
    }
    let message = "The design changed since the last solve";
    assert!(include_str!("../ui/components/editor_status_strip.slint").contains(message));
    assert!(text.contains("changed since the last solve"), "{text}");
}

/// The words of `text` that place a strip of Baseline figures under the Inspector's tabs.
fn strip_claims(text: &str) -> Vec<&'static str> {
    let text = flat(text).to_lowercase();
    [
        concat!("strip under ", "the inspector's tabs"),
        concat!("strip under ", "the tabs"),
        concat!("strip** under ", "the tabs"),
        concat!("baseline ", "strip"),
        concat!("strip ", "headed"),
        concat!("baseline** on ", "the strip"),
    ]
    .into_iter()
    .filter(|needle| text.contains(needle))
    .collect()
}

/// The app has no strip under the Inspector's tabs, so the manual names none,
/// and the Baseline section quotes the card's titles, the menu's entries and the card's rows as
/// the interface writes them.
///
/// Fails when a chapter speaks of such a strip again, when the section or an interface file
/// drops one of the quoted words, and when the section lists the rows in another order than the
/// card draws them.
#[test]
fn the_manual_names_no_strip_under_the_tabs() {
    for chapter in manual::CHAPTERS {
        assert_eq!(
            strip_claims(chapter.source),
            [] as [&str; 0],
            "{}",
            chapter.stem
        );
    }
    let pages = manual::CHAPTERS.len();
    assert!(pages > 30, "the manual chapters were read ({pages})");
    let wrapped = concat!("Under them sits the strip under\n", "the Inspector's tabs.");
    assert_eq!(
        strip_claims(wrapped),
        [concat!("strip under ", "the inspector's tabs")]
    );

    let card = include_str!("../ui/components/solid_viewport/edit_figures.slint");
    let menu = include_str!("../ui/components/editor_command_bar/analysis_groups.slint");
    let tune = include_str!("../ui/components/editor_inspector/tune_tab.slint");
    let text = section(SOLVING, BASELINE);
    for (quoted, source, written) in [
        ("**VS BASELINE**", card, "\"VS BASELINE\""),
        ("**FIGURES**", card, "\"FIGURES\""),
        ("**FACE-UP**", card, "\"FACE-UP\""),
        ("**Keep as Trial**", card, "\"Keep as Trial\""),
        ("**Baseline** menu", menu, "text: \"Baseline\";"),
        ("**Set as Baseline**", menu, "text: \"Set as Baseline\";"),
        ("**Compare...**", menu, "text: \"Compare...\";"),
        ("**Measure Tilt**", menu, "\"Measure Tilt\""),
        ("**Stop Measuring**", menu, "\"Stop Measuring\""),
        ("\"No Baseline yet\"", menu, "\"No Baseline yet\""),
        ("\"against:\"", tune, "\"against: \""),
    ] {
        assert!(
            source.contains(written),
            "the interface does not write {written}"
        );
        assert!(text.contains(quoted), "the section does not quote {quoted}");
    }

    let mut figures: Vec<DeltaFigure> = DeltaFigure::ALL
        .into_iter()
        .filter(|figure| !figure.is_tilt())
        .collect();
    figures.sort_by_key(|figure| display_rank(*figure));
    let names: Vec<&str> = figures.iter().map(|figure| figure.label()).collect();
    let (last, first) = names.split_last().expect("figures");
    let rows = format!("{} and {last}", first.join(", "));
    assert!(text.contains(&rows), "the section does not list {rows:?}");
}

/// The diagnostics section describes the layers of the optical model.
///
/// Fails on a statement of another model.
#[test]
fn chapter_nine_states_model_two() {
    let text = section(RENDERING, DIAGNOSTICS);
    for stale in [
        "side exit",
        "ten-bounce",
        "weighted degrees",
        "blended 60/40",
        "girdle-scaled disc",
    ] {
        assert!(!text.contains(stale), "still says {stale:?}");
    }
    let followed = "Each light path is followed until less than a thousandth of its light is left.";
    assert!(text.contains(followed), "{text}");
}

/// The troubleshooting table quotes the windowing reason the verdict writes.
///
/// Fails on the sentence about light that leaks straight out of the bottom, and when the table
/// quotes the reason of the tilted reading while the verdict does not judge that reading, or
/// lacks it while the verdict does.
#[test]
fn chapter_twelve_quotes_the_windowing_reason() {
    let table: Vec<&str> = TROUBLE
        .lines()
        .filter(|line| line.starts_with('|'))
        .collect();
    let table = flat(&table.join("\n"));
    let table_up = "% of the face is a window: you look straight through it (windowing).";
    let tilted = "% of the face is a window when the stone is tilted by";
    assert!(
        table.contains(&format!("About 22 {table_up}")),
        "{table_up}"
    );
    assert!(!table.contains("leaks light straight out of the bottom"));
    assert_eq!(table.contains(tilted), WINDOWING_CHECK_READS_TILT);
    let source = include_str!("../../../crates/pleochroma-editor/src/verdict/measured.rs");
    for part in [table_up, tilted] {
        assert!(source.contains(part), "the verdict does not write {part:?}");
    }
}

/// The Compare table is said to be rated under the Grading tray, with the window's own
/// footnote.
///
/// Fails on the viewport's lighting, on the arithmetic of another grid and on a footnote
/// that differs from the window's.
#[test]
fn chapter_fourteen_names_the_grading_tray_for_compare() {
    let text = section(COMPARE, UNDER_PICTURES);
    assert!(text.contains("Grading tray"), "{text}");
    for stale in [
        "viewport's lighting",
        "viewport lighting",
        "lost or trapped",
        "shadow is broken up",
        "724 poses",
        "180 spots",
    ] {
        assert!(!text.contains(stale), "still says {stale:?}");
    }
    let window = include_str!("../ui/components/compare_metrics_strip.slint");
    for words in [
        "Table up under the grading tray, head shadow 16",
        "The zones do not depend on the lighting.",
    ] {
        assert!(window.contains(words), "the window does not say {words:?}");
        assert!(text.contains(words), "the section does not say {words:?}");
    }
}

/// A sweep measures the table-up view once: 4 axes of 181 tilts are 721 views.
///
/// Fails on 724 views.
#[test]
fn a_sweep_measures_721_views() {
    // Four axes of 181 tilts, the table-up view shared by all four: 4 * 180 + 1.
    assert_eq!(
        PROFILE_AZIMUTHS_DEG.len() * (TILT_ANGLES_DEG.len() - 1) + 1,
        721
    );
    assert!(section(TILT_GRAPH, TILT).contains("721"));
    let speed = section(OPTIMIZE, SPEED);
    assert!(speed.contains("721") && !speed.contains("724"), "{speed}");
}

/// The manual states no run time for the tilt curves, a sweep or an Optimize run.
///
/// Fails on each of three such times.
#[test]
fn the_old_times_are_out_of_the_manual() {
    for (name, text) in [
        ("the tilt section", section(TILT_GRAPH, TILT)),
        ("chapter 21", flat(SWEEP)),
        (SPEED, section(OPTIMIZE, SPEED)),
    ] {
        for time in ["second and a half", "over a second on its own", "7 ms"] {
            assert!(!text.contains(time), "{name} still says {time:?}");
        }
    }
}

/// The glossary defines the figures of the optical model.
///
/// Fails on a definition of another model and on a missing entry.
#[test]
fn the_glossary_states_model_two() {
    for (term, stale) in [
        ("Lost", "10 bounces"),
        ("Scintillation", "blended"),
        ("Contrast", "Blue share"),
        ("Fire", "unitless"),
    ] {
        let text = entry(term).unwrap_or_else(|| panic!("no entry {term}"));
        assert!(!text.contains(stale), "{term} still says {stale:?}");
    }
    for term in ["Glare", "Brightness", "Light budget"] {
        assert!(entry(term).is_some(), "no entry {term}");
    }
}

/// An index override moves the material's curve.
///
/// Fails when the part on the RI Override does not say so.
#[test]
fn chapter_six_says_an_override_keeps_the_dispersion() {
    let text = section(MATERIALS, "RI Override vs. Material");
    assert!(text.contains("keeps its own dispersion"), "{text}");
}

/// The sweep's table defines Contrast as the card's tooltip does.
///
/// Fails on the viewer's shadow.
#[test]
fn chapter_twenty_one_defines_contrast_as_the_cards_do() {
    let text = section(SWEEP, "Reading the Table");
    assert!(!text.contains("shadow is broken up"), "{text}");
    let words = "neighboring spots differ in lightness";
    let card = include_str!("../ui/components/solid_viewport/edit_figures.slint");
    assert!(card.contains(words) && text.contains(words), "{text}");
}

/// The passages that state counts, weights, spreads and the override rule state each
/// number with its unit, under their own heading.
///
/// Fails when a passage lacks a claim, when a nearby number stands in its place and when the
/// claim stands under another heading only.
#[test]
fn model_claims_have_the_right_units_and_context() {
    // A view tilted by 60 degrees: cos(60)^2 = 0.5^2, a quarter.
    let weight = 60.0_f64.to_radians().cos().powi(2);
    assert!((weight - 0.25).abs() < 1.0e-12, "{weight}");
    // The spread at the eye of a fan 2.0 mm and 6.4 mm wide at 300 mm.
    let spread = |width_mm: f32| {
        f64::from(width_mm / REFERENCE_DISTANCE_MM)
            .atan()
            .to_degrees()
    };
    assert!((spread(FIRE_SPREAD_LO_MM) - 0.382).abs() < 5.0e-4);
    assert!((spread(FIRE_SPREAD_HI_MM) - 1.222).abs() < 5.0e-4);
    let wavelengths = format!("at {FIRE_BLUE_NM} nm and at {FIRE_RED_NM} nm");
    let rock = format!("rock of {ROCK_DEG}\u{b0} to four sides");

    let objective = [
        "square of the cosine of its tilt",
        "tilted by 60\u{b0} counts a quarter of the face-up view",
        "plain mean, in which every tilt counts the same",
    ];
    let speed = ["721 views, all tilts to \u{b1}90\u{b0}"];
    let graph = ["holds 724 values", "so 721 views are measured"];
    let numbers = [
        "the comparison measures 181 tilt angles along each of four axes.",
        "It traces the shared face-up view once, for a total of 721 views for each stone.",
        "The full-range mean uses 724 equally weighted readings.",
        "It counts the shared face-up reading once per axis.",
        "At \u{b1}30\u{b0}, the mean uses 61 readings per axis, or 244 in all.",
    ];
    let layers = [
        wavelengths.as_str(),
        "starts at a spread of 0.38\u{b0}",
        "full at 1.222\u{b0}",
        rock.as_str(),
        "darkest of the five",
    ];
    let fallback = [
        "keeps its own dispersion",
        "a flat curve at your number is used instead",
        "is not applied",
    ];
    for (chapter, heading, claims) in [
        (OPTIMIZE, "Objective", &objective[..]),
        (OPTIMIZE, SPEED, &speed[..]),
        (TILT_GRAPH, TILT, &graph[..]),
        (COMPARE, UNDER_PICTURES, &numbers[..]),
        (RENDERING, DIAGNOSTICS, &layers[..]),
        (MATERIALS, "RI Override vs. Material", &fallback[..]),
    ] {
        let text = section(chapter, heading);
        assert_eq!(missing(&text, claims), [] as [&str; 0], "{heading}");
        let bare = format!("## {heading}\n\n## Next\n\n{text}\n");
        assert_eq!(
            missing(&section(&bare, heading), claims),
            claims,
            "{heading}"
        );
    }

    for (chapter, heading, right, wrong, claim) in [
        (OPTIMIZE, SPEED, "721", "724", speed[0]),
        (TILT_GRAPH, TILT, "721 views are", "724 views are", graph[1]),
        (RENDERING, DIAGNOSTICS, "1.222", "1.22", layers[2]),
        (
            OPTIMIZE,
            "Objective",
            "a quarter of",
            "a half of",
            objective[1],
        ),
    ] {
        let changed = section(chapter, heading).replace(right, wrong);
        assert_eq!(missing(&changed, &[claim]), [claim], "{right} as {wrong}");
    }

    let compare = section(COMPARE, UNDER_PICTURES);
    for (claim, right, wrong) in [
        (numbers[2], "724 equally weighted readings", "721 equally weighted readings"),
        (numbers[3], "once per axis", "once in the whole mean"),
    ] {
        let changed = compare.replacen(right, wrong, 1);
        assert_ne!(changed, compare);
        assert_eq!(missing(&changed, &numbers), [claim], "{right} as {wrong}");
    }

    assert!(entry("Tilt average").is_some_and(|text| text.contains("724 entries")));
    let averaging = section(SWEEP, "Averaging the Tilt Performance");
    assert!(averaging.contains("It is a plain mean"), "{averaging}");
}
