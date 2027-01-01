//! `metrics`: the figures of the report, their columns and the grid of `--aset-grid`.

use super::{
    figure::Reading,
    tests::{args, built, figure},
    *,
};
use crate::{
    outcome::{EXIT_DESIGN, EXIT_OK, EXIT_USAGE},
    testing,
};
use pleochroma_cut_core::CANONICAL_LIGHTING_PRESET;

#[test]
fn the_table_up_figures_are_percentages_of_the_light() {
    let built = built(false);
    for key in [
        "table_up_brilliance_pct",
        "table_up_windowing_pct",
        "table_up_extinction_pct",
    ] {
        let value: f64 = figure(&built, key).value_text().parse().expect("a number");
        assert!((0.0..=100.0).contains(&value), "{key} = {value}");
    }
    assert!(
        built
            .figures
            .iter()
            .all(|figure| figure.group != GROUP_TILT)
    );
    assert_eq!(built.material, "refractive index 1.7600");
    assert!((built.n_d - 1.76).abs() < 1e-9);
}

#[test]
fn the_proportions_and_counts_describe_the_template() {
    let built = built(false);
    let tiers = figure(&built, "tiers").value_text();
    assert_eq!(tiers, testing::template().tiers.len().to_string());
    let facets: usize = figure(&built, "facets")
        .value_text()
        .parse()
        .expect("a count");
    assert!(facets > 8, "{facets}");
    let yield_pct: f64 = figure(&built, "yield_pct")
        .value_text()
        .parse()
        .expect("a number");
    assert!(yield_pct > 0.0 && yield_pct <= 100.0, "{yield_pct}");
    let table: f64 = figure(&built, "table_pct_of_width")
        .value_text()
        .parse()
        .expect("a round brilliant has a table");
    assert!(table > 30.0 && table < 90.0, "{table}");
}

#[test]
fn the_text_report_groups_the_figures() {
    let text = text_report(&built(false));
    assert!(text.starts_with("Design:    "), "{text}");
    assert!(text.contains("\nOptics, table up:\n  Brilliance"), "{text}");
    assert!(text.contains("\nProportions:\n"), "{text}");
    assert!(text.contains("\nStone:\n"), "{text}");
    assert!(
        text.contains("Material:  refractive index 1.7600\n"),
        "{text}"
    );
    assert!(!text.contains("tilt average"), "{text}");
    assert!(text.ends_with('\n'));
}

#[test]
fn the_json_report_has_one_number_per_figure() {
    let built = built(false);
    let value: Value = serde_json::from_str(&json_report(&built)).expect("valid JSON");
    let figures = value["figures"].as_object().expect("a figures object");
    assert_eq!(
        figures.len(),
        built.figures.len() + built.model_figures.len()
    );
    assert!(figures["table_up_brilliance_pct"].is_number());
    assert!(figures["facets"].is_u64());
    assert_eq!(value["lighting"], lighting_name(CANONICAL_LIGHTING_PRESET));
    assert_eq!(value["refractive_index"], 1.76);
    assert!(figures.get("tilt_brilliance_pct").is_none());
}

#[test]
fn the_csv_report_is_a_header_and_one_row_of_the_same_width() {
    let text = csv_report(&built(false));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    let header: Vec<&str> = lines[0].split(',').collect();
    let row: Vec<&str> = lines[1].split(',').collect();
    assert_eq!(header.len(), row.len());
    assert_eq!(
        &header[..4],
        ["design", "material", "refractive_index", "lighting"]
    );
    assert_eq!(row[2], "1.7600");
    assert_eq!(row[3], lighting_name(CANONICAL_LIGHTING_PRESET));
    assert!(header.contains(&"table_up_brilliance_pct"));
}

fn built_from(loaded: &Loaded) -> Built {
    build(
        loaded,
        &Catalogue::default(),
        &args(false, ReportFormat::Text),
    )
    .expect("measures")
}

fn number(built: &Built, key: &str) -> Option<f64> {
    match figure(built, key).reading {
        Reading::Number { value, .. } => value,
        Reading::Count(_) | Reading::Word(_) => None,
    }
}

/// The band runs the full height of the girdle faces; the line is where the editor and the
/// cutting sheet read the girdle. Pentalume's tiny P3 and C3 thin its line at the corners of
/// the clipped pentagon; Cam's Portuguese has a level line of about 2.9 %.
#[test]
fn the_girdle_is_read_at_its_line_beside_the_band() {
    let pentalume = built_from(&testing::asc("pentalume.asc", testing::PENTALUME_ASC));
    let line = number(&pentalume, GIRDLE_LINE_KEY).expect("Pentalume has a girdle line");
    let band = number(&pentalume, "girdle_pct_of_width").expect("and a band");
    assert!(
        (2.0..3.0).contains(&line),
        "the thinnest end of the line: {line}"
    );
    assert!(line < band, "line {line}, band {band}");
    // Cam's Portuguese comes from the design library; without it this part is skipped.
    if let Some(text) = testing::cams_asc() {
        let cams = built_from(&testing::asc("cams.asc", &text));
        let level = number(&cams, GIRDLE_LINE_KEY).expect("Cam's Portuguese has a girdle line");
        assert!((2.85..2.95).contains(&level), "{level}");
    }
}

#[test]
fn the_girdle_line_figure_is_empty_without_a_girdle_line() {
    assert_eq!(girdle_line_percent(None), None);
    assert_eq!(
        girdle_line_percent(Some(GirdleReading::Band {
            thickness: 0.1,
            percent: 5.0
        })),
        None,
        "the band fallback is not a line"
    );
    let line = girdle_line_percent(Some(GirdleReading::Line {
        thinnest: 0.05,
        thickest: 0.08,
        width: 2.0,
        level: false,
    }))
    .expect("a line");
    assert!((line - 2.5).abs() < 1e-12, "the thinnest end: {line}");
    let missing = Figure::percent(GROUP_PROPORTIONS, GIRDLE_LINE_KEY, "Girdle line", None);
    assert_eq!(missing.csv(), "");
    assert_eq!(missing.json(), Value::Null);
}

/// Scripts that read the CSV by position keep working: the appended columns follow the older
/// ones, the figure model follows them, and every older column keeps its place. Text keeps the
/// girdle line beside the band.
#[test]
fn the_appended_columns_follow_the_older_ones_and_the_girdle_line_sits_beside_the_band_in_text() {
    let built = built(false);
    let text = csv_report(&built);
    let lines: Vec<&str> = text.lines().collect();
    let header: Vec<&str> = lines[0].split(',').collect();
    assert_eq!(header.len(), lines[1].split(',').count(), "{text}");
    let at = |key: &str| {
        header
            .iter()
            .position(|column| *column == key)
            .unwrap_or_else(|| panic!("no column {key}: {text}"))
    };
    assert_eq!(
        at("total_depth_pct_of_width"),
        at("girdle_pct_of_width") + 1
    );
    assert_eq!(at(GIRDLE_LINE_KEY), at("warnings") + 1);
    assert_eq!(
        at("figure_model"),
        at(APPENDED_CSV_KEYS[APPENDED_CSV_KEYS.len() - 1]) + 1
    );
    assert_eq!(
        header
            .iter()
            .filter(|column| **column == GIRDLE_LINE_KEY)
            .count(),
        1
    );

    let report = text_report(&built);
    let position = |label: &str| {
        report
            .find(label)
            .unwrap_or_else(|| panic!("no {label}: {report}"))
    };
    assert!(position("Girdle thickness, of width") < position("Girdle line, of width"));
    assert!(position("Girdle line, of width") < position("Total depth, of width"));

    let value: Value = serde_json::from_str(&json_report(&built)).expect("valid JSON");
    let figure = &value["figures"][GIRDLE_LINE_KEY];
    assert!(figure.is_number() || figure.is_null(), "{figure}");
}

#[test]
fn the_report_is_the_same_every_time() {
    assert_eq!(text_report(&built(false)), text_report(&built(false)));
    assert_eq!(json_report(&built(false)), json_report(&built(false)));
}

fn built_with_grid() -> Built {
    let mut design = testing::template();
    design.meta.headers = vec!["Round".to_string()];
    let loaded = Loaded::in_memory(design, "round.psdd");
    let grid_args = MetricsArgs {
        aset_grid: true,
        ..args(false, ReportFormat::Text)
    };
    build(&loaded, &Catalogue::default(), &grid_args).expect("measures")
}

fn reading(built: &Built, key: &str) -> f64 {
    figure(built, key).value_text().parse().expect("a number")
}

#[test]
fn contrast_and_the_zone_shares_follow_scintillation_in_the_text_report() {
    let text = text_report(&built(false));
    let labels = [
        "Scintillation",
        "Contrast",
        "Zone red, 45-75 deg",
        "Zone green, 0-45 deg",
        "Zone blue, 75-90 deg",
        "Zone dark",
        "Zone dark: leak",
        "Zone dark: lost",
    ];
    let positions: Vec<usize> = labels
        .iter()
        .map(|label| {
            text.find(label)
                .unwrap_or_else(|| panic!("no {label}: {text}"))
        })
        .collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    assert!(
        text.find("Contrast").expect("contrast") < text.find("\nProportions:").expect("group"),
        "{text}"
    );
    assert!(!text.contains("ASET Zones"), "{text}");
    assert!(!text.contains(GRID_CAPTION_START), "{text}");
}

#[test]
fn the_json_report_carries_contrast_and_the_zone_shares() {
    let value: Value = serde_json::from_str(&json_report(&built(false))).expect("valid JSON");
    for key in APPENDED_CSV_KEYS.iter().skip(1) {
        assert!(value["figures"][*key].is_number(), "{key}");
    }
    let contrast = value["figures"][CONTRAST_KEY].as_f64().expect("a number");
    assert!((0.0..=100.0).contains(&contrast), "{contrast}");
}

#[test]
fn the_zone_shares_add_up_and_dark_is_leak_plus_lost() {
    let built = built(false);
    let share = |name: &str| reading(&built, &format!("table_up_aset_{name}_pct"));
    let total = share("red") + share("green") + share("blue") + share("leak") + share("lost");
    assert!((99.0..=100.05).contains(&total), "{total}");
    assert!(
        (share("dark") - (share("leak") + share("lost"))).abs() < 0.02,
        "dark {} leak {} lost {}",
        share("dark"),
        share("leak"),
        share("lost")
    );
}

#[test]
fn the_contrast_and_zone_columns_are_appended_after_the_girdle_line_in_the_csv() {
    let text = csv_report(&built(false));
    let header: Vec<&str> = text.lines().next().expect("a header").split(',').collect();
    let first = header
        .iter()
        .position(|column| *column == GIRDLE_LINE_KEY)
        .expect("the girdle line column");
    let tail = &header[first..first + APPENDED_CSV_KEYS.len()];
    assert_eq!(tail, APPENDED_CSV_KEYS, "{text}");
    assert_eq!(tail[0], GIRDLE_LINE_KEY);
    assert_eq!(tail[1], CONTRAST_KEY);
    let position = |key: &str| header.iter().position(|column| *column == key);
    assert_eq!(
        position(GIRDLE_LINE_KEY),
        position("warnings").map(|at| at + 1),
        "the older columns keep their place"
    );
}

/// A grid of the command's size, 48 x 48, with two cells of the top row on the stone, 0.2 and
/// 0 light: one pair differing by 0.2. Contrast is scaled by grid / 48, which is 1 here, so
/// it is 100 x 0.2 = 20, the plain mean the printed line states.
#[test]
fn the_grid_text_has_a_line_per_row_with_dots_off_the_stone_and_percent_on_it() {
    let mut values = vec![None; 48 * 48];
    values[1] = Some(0.2);
    values[2] = Some(0.0);
    let grid = LightnessGrid::new(48, values).expect("48 x 48 lightness values");
    let text = aset_grid_text(&grid);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], grid_caption(48));
    assert_eq!(lines.len(), 50, "{text}");
    let top: Vec<&str> = lines[1].split_whitespace().collect();
    let mut expected = ["."; 48];
    expected[1] = "20.0";
    expected[2] = "0.0";
    assert_eq!(top, expected, "{text}");
    assert!(
        lines[2..=48]
            .iter()
            .all(|row| row.split_whitespace().eq(["."; 48]))
    );
    assert_eq!(
        lines[49],
        "Contrast = 100 x mean |difference| over the 1 left-right and up-down pairs = 20.00"
    );
}

#[test]
fn the_aset_grid_prints_one_line_per_row_and_a_contrast_line_equal_to_the_figure() {
    let with_grid = built_with_grid();
    let grid = with_grid
        .aset_grid
        .as_ref()
        .expect("the grid was asked for");
    let side = usize::from(grid.grid());
    assert_eq!(side, 48);
    let text = text_report(&with_grid);
    let caption = grid_caption(48);
    assert!(caption.starts_with("Lightness per cell, percent (48 x 48,"));
    let start = text.find(&caption).expect("the caption");
    let block: Vec<&str> = text[start..].lines().collect();
    assert_eq!(block[0], caption);
    assert!(
        block[1..=side]
            .iter()
            .all(|row| row.split_whitespace().count() == side),
        "{text}"
    );
    let contrast = figure(&with_grid, CONTRAST_KEY).value_text();
    assert_eq!(
        block[side + 1],
        format!(
            "Contrast = 100 x mean |difference| over the {} left-right and up-down pairs = {contrast}",
            grid.pairs()
        ),
        "{text}"
    );
    // The grid sits between the figures and the notes, never in JSON or CSV.
    assert!(start > text.find("\nStone:\n").expect("the stone group"));
    assert!(!json_report(&with_grid).contains(GRID_CAPTION_START));
    assert!(!csv_report(&with_grid).contains(GRID_CAPTION_START));
    assert!(built(false).aset_grid.is_none());
}

#[test]
fn end_to_end_the_aset_grid_flag_prints_the_grid_and_refuses_json_and_csv() {
    let input = testing::write_design("metrics-e2e-grid.psdd", &testing::template());
    let outcome = testing::run(&["metrics", &input, "--ri", "1.76", "--aset-grid"]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert!(
        outcome.stdout.contains(&grid_caption(48)),
        "{}",
        outcome.stdout
    );
    let json = testing::run(&["metrics", &input, "--ri", "1.76", "--aset-grid", "--json"]);
    assert_eq!(json.exit, EXIT_USAGE, "{}", json.stderr);
    let plain = testing::run(&["metrics", &input, "--ri", "1.76"]);
    assert_eq!(plain.exit, EXIT_OK, "{}", plain.stderr);
    assert!(!plain.stdout.contains(GRID_CAPTION_START));
}

#[test]
fn a_figure_with_no_value_reads_n_a_in_text_null_in_json_and_empty_in_csv() {
    let missing = Figure::percent(GROUP_PROPORTIONS, "girdle_pct_of_width", "Girdle", None);
    assert_eq!(missing.text(), "n/a %");
    assert_eq!(missing.json(), Value::Null);
    assert_eq!(missing.csv(), "");
    let count = Figure::count(GROUP_STONE, "facets", "Facets", 12);
    assert_eq!(count.text(), "12");
    assert_eq!(count.json(), Value::from(12_usize));
    assert_eq!(count.csv(), "12");
}

#[test]
fn end_to_end_metrics_prints_json() {
    let input = testing::write_design("metrics-e2e.psdd", &testing::template());
    let outcome = testing::run(&["metrics", &input, "--ri", "1.76", "--json"]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert_eq!(outcome.files.len(), 0);
    let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
    assert!(value["figures"]["table_up_windowing_pct"].is_number());
}

#[test]
fn end_to_end_metrics_writes_csv_to_a_file() {
    let input = testing::write_design("metrics-e2e-csv.psdd", &testing::template());
    let target = testing::temp_path("metrics-e2e.csv")
        .to_string_lossy()
        .into_owned();
    let outcome = testing::run(&["metrics", &input, "--ri", "1.76", "--csv", "--out", &target]);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    assert_eq!(outcome.stdout, "");
    let csv = testing::file_text(&outcome, &target).expect("the CSV is written");
    assert_eq!(csv.lines().count(), 2);
}

#[test]
fn an_unknown_material_is_a_usage_error() {
    let input = testing::write_design("metrics-e2e-unknown.psdd", &testing::template());
    let outcome = testing::run(&["metrics", &input, "--material", "Unobtainium"]);
    assert_eq!(outcome.exit, EXIT_USAGE);
    assert!(
        outcome.stderr.contains("unknown material"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_missing_file_is_an_io_error_and_an_empty_design_a_design_error() {
    let outcome = testing::run(&["metrics", "no-such-file.psdd", "--ri", "1.76"]);
    assert_eq!(outcome.exit, crate::outcome::EXIT_IO, "{}", outcome.stderr);
    let design = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 4.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    );
    let input = testing::write_design("metrics-e2e-empty.psdd", &design);
    let outcome = testing::run(&["metrics", &input, "--ri", "1.76"]);
    assert_eq!(outcome.exit, EXIT_DESIGN, "{}", outcome.stderr);
    assert_eq!(outcome.stdout, "");
}
