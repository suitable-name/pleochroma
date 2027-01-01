//! The CSV columns of `--pattern`, by name and order, against a header written down here.

use crate::{outcome::EXIT_OK, testing};

/// The column the pattern columns follow.
const LAST_COLUMN_BEFORE: &str = "table_up_aset_lost_pct";

/// The figures of one region, in print order.
const REGION_FIGURES: [&str; 14] = [
    "lit_pct",
    "observer_pct",
    "dark_pct",
    "zone_high_pct",
    "zone_low_pct",
    "zone_overhead_pct",
    "light_mix",
    "static_pct",
    "flip_pct",
    "grain_pct",
    "edge_pct",
    "direction_spread_deg",
    "virtual_facets",
    "overhead_contrast",
];

/// The columns between the two grids.
const BETWEEN: [&str; 9] = [
    "pattern_dark_pocket_pct",
    "pattern_center_lightness",
    "pattern_mid_lightness",
    "pattern_rim_lightness",
    "pattern_window_tilt_5_pct",
    "pattern_window_tilt_10_pct",
    "pattern_window_tilt_15_pct",
    "pattern_window_tilt_20_pct",
    "pattern_model_version",
];

/// The columns of the four regions of one grid.
fn regions(prefix: &str) -> Vec<String> {
    ["center", "mid", "rim", "face"]
        .iter()
        .flat_map(|region| {
            REGION_FIGURES
                .iter()
                .map(move |figure| format!("{prefix}{region}_{figure}"))
        })
        .collect()
}

/// The columns of `--pattern` are those of the report before the two Scintillation
/// comparison columns were taken out, without them: the same names in the same order, and the
/// row is as wide as the header. Fails when a column is lost, renamed, moved or added.
#[test]
fn the_pattern_columns_keep_their_names_and_order() {
    let input = testing::write_design("metrics-pattern-columns.psdd", &testing::template());
    let csv = testing::run(&["metrics", &input, "--ri", "1.76", "--pattern", "--csv"]);
    assert_eq!(csv.exit, EXIT_OK, "{}", csv.stderr);
    let mut lines = csv.stdout.lines();
    let header: Vec<&str> = lines.next().expect("a header").split(',').collect();
    let row_width = lines.next().expect("a row").split(',').count();
    assert_eq!(header.len(), row_width);

    let mut expected = regions("pattern_");
    expected.extend(BETWEEN.map(str::to_owned));
    expected.extend(regions("pattern_grid2_"));
    let after = header
        .iter()
        .position(|column| *column == LAST_COLUMN_BEFORE)
        .expect("the column before the pattern columns");
    let end = after + 1 + expected.len();
    assert_eq!(header[after + 1..end], expected);
    assert_eq!(header[end], "figure_model");

    // Without the flag the columns of the figure model follow where the pattern columns began.
    let plain = testing::run(&["metrics", &input, "--ri", "1.76", "--csv"]);
    assert_eq!(plain.exit, EXIT_OK, "{}", plain.stderr);
    let plain_header = plain.stdout.lines().next().expect("a header");
    let without: Vec<&str> = header[..=after]
        .iter()
        .chain(&header[end..])
        .copied()
        .collect();
    assert_eq!(plain_header.split(',').collect::<Vec<_>>(), without);
}
