//! `metrics --tilt`, `--tilt-range` and `--pattern`.

use super::{
    tests::{args, built, figure},
    *,
};
use crate::{
    outcome::{EXIT_OK, EXIT_USAGE},
    testing,
};

#[test]
fn end_to_end_metrics_with_tilt_adds_the_tilt_averages() {
    let input = testing::write_design("metrics-e2e-tilt.psdd", &testing::template());
    let outcome = testing::run(&["metrics", &input, "--ri", "1.76", "--tilt", "--json"]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
    let figures = &value["figures"];
    for key in [
        "tilt_brilliance_pct",
        "tilt_windowing_pct",
        "tilt_extinction_pct",
    ] {
        let reading = figures[key].as_f64().unwrap_or(-1.0);
        assert!((0.0..=100.0).contains(&reading), "{key} = {reading}");
    }
    let text = testing::run(&["metrics", &input, "--ri", "1.76", "--tilt"]);
    assert_eq!(text.exit, EXIT_OK, "{}", text.stderr);
    assert!(
        text.stdout
            .contains("\nOptics, tilt average over 4 axes and 181 angles:\n  Brilliance"),
        "{}",
        text.stdout
    );
    assert!(
        !value
            .as_object()
            .is_some_and(|map| map.contains_key("tilt_range_deg"))
    );
}

#[test]
fn the_tilt_heading_is_the_old_one_at_ninety_and_names_a_narrower_range() {
    assert_eq!(DEFAULT_DISPLAY_TILT_WINDOW_DEG, 90);
    assert_eq!(
        tilt_group(90),
        "Optics, tilt average over 4 axes and 181 angles"
    );
    assert_eq!(tilt_group(90), GROUP_TILT);
    for (range, angles) in [(15_u8, 31), (20, 41), (30, 61), (45, 91), (60, 121)] {
        assert_eq!(
            tilt_group(range),
            format!("Optics, tilt average to ±{range}° over 4 axes and {angles} angles"),
            "{range}"
        );
        assert_eq!(
            u16::try_from(angles).expect("small"),
            pleochroma_editor::metric_deltas::tilt_angles_within(range)
        );
    }
    assert_eq!(
        tilt_group(0),
        GROUP_TILT,
        "an unlisted value reads as every tilt"
    );
}

#[test]
fn a_narrower_range_names_itself_in_the_report_and_gives_other_figures() {
    let input = testing::write_design("metrics-e2e-tilt-range.psdd", &testing::template());
    let narrow = testing::run(&[
        "metrics",
        &input,
        "--ri",
        "1.76",
        "--tilt",
        "--tilt-range",
        "30",
        "--json",
    ]);
    assert_eq!(narrow.exit, EXIT_OK, "{}", narrow.stderr);
    let narrow: Value = serde_json::from_str(&narrow.stdout).expect("valid JSON");
    assert_eq!(narrow["tilt_range_deg"], 30);
    let full = testing::run(&["metrics", &input, "--ri", "1.76", "--tilt", "--json"]);
    assert_eq!(full.exit, EXIT_OK, "{}", full.stderr);
    let full: Value = serde_json::from_str(&full.stdout).expect("valid JSON");
    assert_ne!(
        narrow["figures"]["tilt_brilliance_pct"], full["figures"]["tilt_brilliance_pct"],
        "a window of 30 degrees reads other means than every tilt"
    );
    assert_eq!(
        narrow["figures"]["table_up_brilliance_pct"], full["figures"]["table_up_brilliance_pct"],
        "the table-up figures never follow the range"
    );
    let text = testing::run(&[
        "metrics",
        &input,
        "--ri",
        "1.76",
        "--tilt",
        "--tilt-range",
        "30",
    ]);
    assert_eq!(text.exit, EXIT_OK, "{}", text.stderr);
    assert!(
        text.stdout
            .contains("\nOptics, tilt average to ±30° over 4 axes and 61 angles:\n  Brilliance"),
        "{}",
        text.stdout
    );
    let csv = testing::run(&[
        "metrics",
        &input,
        "--ri",
        "1.76",
        "--tilt",
        "--tilt-range",
        "45",
        "--csv",
    ]);
    assert_eq!(csv.exit, EXIT_OK, "{}", csv.stderr);
    let lines: Vec<&str> = csv.stdout.lines().collect();
    let header: Vec<&str> = lines[0].split(',').collect();
    let at = header
        .iter()
        .position(|column| *column == "tilt_range_deg")
        .expect("the range column");
    assert_eq!(header[at + 1], "figure_model", "{}", csv.stdout);
    assert_eq!(lines[1].split(',').nth(at), Some("45"), "{}", csv.stdout);
}

#[test]
fn the_tilt_range_with_ninety_still_names_the_range_in_json_only_when_given() {
    let input = testing::write_design("metrics-e2e-tilt-90.psdd", &testing::template());
    let given = testing::run(&[
        "metrics",
        &input,
        "--ri",
        "1.76",
        "--tilt",
        "--tilt-range",
        "90",
        "--json",
    ]);
    assert_eq!(given.exit, EXIT_OK, "{}", given.stderr);
    let given: Value = serde_json::from_str(&given.stdout).expect("valid JSON");
    assert_eq!(given["tilt_range_deg"], 90);
    let plain = testing::run(&["metrics", &input, "--ri", "1.76", "--tilt", "--json"]);
    let plain: Value = serde_json::from_str(&plain.stdout).expect("valid JSON");
    assert_eq!(
        given["figures"], plain["figures"],
        "the flag at 90 is the default figures, bit for bit"
    );
}

#[test]
fn the_range_flag_needs_the_tilt_flag_and_a_listed_value() {
    let input = testing::write_design("metrics-e2e-tilt-usage.psdd", &testing::template());
    let alone = testing::run(&["metrics", &input, "--ri", "1.76", "--tilt-range", "30"]);
    assert_eq!(alone.exit, EXIT_USAGE, "{}", alone.stdout);
    assert!(
        alone.stderr.contains("--tilt-range needs --tilt"),
        "{}",
        alone.stderr
    );
    let odd = testing::run(&[
        "metrics",
        &input,
        "--ri",
        "1.76",
        "--tilt",
        "--tilt-range",
        "25",
    ]);
    assert_eq!(odd.exit, EXIT_USAGE, "{}", odd.stdout);
    assert!(
        odd.stderr.contains("15, 20, 30, 45, 60 or 90"),
        "{}",
        odd.stderr
    );
}

#[test]
fn without_the_pattern_flag_the_report_has_no_pattern_figures() {
    let built = built(false);
    assert!(built.pattern.is_empty());
    let text = text_report(&built);
    assert!(!text.contains("Pattern, "), "{text}");
    assert!(!csv_report(&built).contains("pattern_"));
    assert!(!json_report(&built).contains("pattern_"));
}

fn pattern_args(format: ReportFormat) -> MetricsArgs {
    MetricsArgs {
        pattern: true,
        ..args(false, format)
    }
}

fn built_with_pattern(format: ReportFormat) -> Built {
    let mut design = testing::template();
    design.meta.headers = vec!["Round".to_string()];
    let loaded = Loaded::in_memory(design, "round.psdd");
    build(&loaded, &Catalogue::default(), &pattern_args(format)).expect("measures")
}

#[test]
fn the_pattern_flag_adds_the_regions_and_the_dark_pocket() {
    let built = built_with_pattern(ReportFormat::Text);
    let text = text_report(&built);
    for heading in [
        "\nPattern, center:\n",
        "\nPattern, mid ring:\n",
        "\nPattern, rim:\n",
        "\nPattern, whole face:\n",
        "\nPattern, face-wide:\n",
        "\nSecond grid, shifted by half a cell (calibration): whole face:\n",
    ] {
        assert!(text.contains(heading), "{heading} in {text}");
    }
    for key in [
        "pattern_center_lit_pct",
        "pattern_face_static_pct",
        "pattern_dark_pocket_pct",
        "pattern_grid2_center_lit_pct",
        "pattern_grid2_face_lit_pct",
        "pattern_window_tilt_10_pct",
        "pattern_model_version",
    ] {
        assert!(
            built.pattern.iter().any(|figure| figure.key == key),
            "{key}"
        );
    }
    for report in [text, csv_report(&built), json_report(&built)] {
        for gone in ["scintillation_rock", "scintillation_yaw"] {
            assert!(!report.contains(gone), "{gone} in {report}");
        }
    }
    for gone in ["scintillation_rock", "scintillation_yaw"] {
        assert!(
            built
                .pattern
                .iter()
                .all(|figure| !figure.key.contains(gone)),
            "{gone}"
        );
    }
    assert_ne!(
        figure(&built, "table_up_scintillation_pct")
            .value_text()
            .len(),
        0
    );
    let lit: f64 = built
        .pattern
        .iter()
        .find(|figure| figure.key == "pattern_face_lit_pct")
        .expect("the face figure")
        .value_text()
        .parse()
        .expect("a number");
    assert!((0.0..=100.0).contains(&lit), "{lit}");
}

#[test]
fn the_pattern_columns_follow_the_appended_ones_in_the_csv_and_the_json_keys_are_sorted() {
    let text = csv_report(&built_with_pattern(ReportFormat::Csv));
    let header: Vec<&str> = text.lines().next().expect("a header").split(',').collect();
    let row_width = text.lines().nth(1).expect("a row").split(',').count();
    assert_eq!(header.len(), row_width, "{text}");
    let position = |key: &str| header.iter().position(|column| *column == key);
    let last_appended = position(APPENDED_CSV_KEYS[APPENDED_CSV_KEYS.len() - 1]);
    let first_pattern = position("pattern_center_lit_pct");
    assert_eq!(first_pattern, last_appended.map(|at| at + 1), "{text}");
    let json = json_report(&built_with_pattern(ReportFormat::Json));
    let value: Value = serde_json::from_str(&json).expect("valid JSON");
    let keys: Vec<&String> = value["figures"]
        .as_object()
        .expect("figures")
        .keys()
        .collect();
    assert!(keys.windows(2).all(|pair| pair[0] < pair[1]), "{json}");
    assert!(value["figures"]["pattern_center_lit_pct"].is_number());
}

#[test]
fn end_to_end_the_pattern_flag_prints_the_figures_in_text_json_and_csv() {
    let input = testing::write_design("metrics-e2e-pattern.psdd", &testing::template());
    let json = testing::run(&["metrics", &input, "--ri", "1.76", "--pattern", "--json"]);
    assert_eq!(json.exit, EXIT_OK, "{}", json.stderr);
    let value: Value = serde_json::from_str(&json.stdout).expect("valid JSON");
    assert!(value["figures"]["pattern_rim_edge_pct"].is_number());
    for key in ["pattern_face_lit_pct", "pattern_grid2_face_lit_pct"] {
        let lit = value["figures"][key].as_f64().expect("a number");
        assert!((0.0..=100.0).contains(&lit), "{key} = {lit}");
    }
    assert!(value["figures"]["pattern_grid2_rim_edge_pct"].is_number());
    assert!(
        value["figures"]
            .get("pattern_grid2_dark_pocket_pct")
            .is_none()
    );
    let csv = testing::run(&["metrics", &input, "--ri", "1.76", "--pattern", "--csv"]);
    assert_eq!(csv.exit, EXIT_OK, "{}", csv.stderr);
    assert_eq!(csv.stdout.lines().count(), 2);
    let text = testing::run(&["metrics", &input, "--ri", "1.76", "--pattern"]);
    assert_eq!(text.exit, EXIT_OK, "{}", text.stderr);
    assert!(
        text.stdout.contains("\nPattern, center:\n  Bright"),
        "{}",
        text.stdout
    );
}

#[test]
fn end_to_end_the_region_lightness_is_traced_for_a_colored_stone_only() {
    let input = testing::write_design("metrics-e2e-lightness.psdd", &testing::template());
    let keys = [
        "pattern_center_lightness",
        "pattern_mid_lightness",
        "pattern_rim_lightness",
    ];
    let colored = testing::run(&[
        "metrics",
        &input,
        "--material",
        "Ruby",
        "--pattern",
        "--json",
    ]);
    assert_eq!(colored.exit, EXIT_OK, "{}", colored.stderr);
    let value: Value = serde_json::from_str(&colored.stdout).expect("valid JSON");
    for key in keys {
        let tone = value["figures"][key].as_f64().expect("a number");
        assert!((0.0..=100.0).contains(&tone), "{key} = {tone}");
    }
    let plain = testing::run(&["metrics", &input, "--ri", "1.76", "--pattern", "--json"]);
    assert_eq!(plain.exit, EXIT_OK, "{}", plain.stderr);
    let value: Value = serde_json::from_str(&plain.stdout).expect("valid JSON");
    for key in keys {
        assert!(value["figures"][key].is_null(), "{key}");
    }
    let csv = testing::run(&["metrics", &input, "--ri", "1.76", "--pattern", "--csv"]);
    let header: Vec<&str> = csv
        .stdout
        .lines()
        .next()
        .expect("a header")
        .split(',')
        .collect();
    let pocket = header
        .iter()
        .position(|column| *column == "pattern_dark_pocket_pct");
    let center = header.iter().position(|column| *column == keys[0]);
    assert_eq!(center, pocket.map(|at| at + 1), "{}", csv.stdout);
}
