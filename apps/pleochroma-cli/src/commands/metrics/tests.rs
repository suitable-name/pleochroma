//! `metrics`: the figure model, the chosen sky and head, the tilt to window and
//! `--precision`; also the helpers the other test files of the report share.

use super::*;
use crate::{
    args::MaterialArg,
    outcome::{EXIT_OK, EXIT_USAGE},
    testing,
};
use pleochroma::{
    color::metrics::{
        CellOverlap, FACE_GRID, Head, MetricsWanted, Sky, WINDOW_ONSET_PCT, evaluate_pose_figures,
        metric_sky, sum_pose_figures, trace_pose_set,
    },
    optics::LightingPreset,
};
use pleochroma_cut_core::CANONICAL_LIGHTING_PRESET;
use std::path::PathBuf;

pub(super) fn args(tilt: bool, format: ReportFormat) -> MetricsArgs {
    MetricsArgs {
        design: PathBuf::new(),
        material: Some(MaterialArg::Ri(1.76)),
        tilt,
        tilt_range_deg: None,
        aset_grid: false,
        ri_range: false,
        pattern: false,
        sky: None,
        precision: false,
        format,
        lighting: CANONICAL_LIGHTING_PRESET,
        out: None,
        db: None,
    }
}

/// The template under the name `Round`.
fn round() -> Loaded {
    let mut design = testing::template();
    design.meta.headers = vec!["Round".to_string()];
    Loaded::in_memory(design, "round.psdd")
}

pub(super) fn built(tilt: bool) -> Built {
    build(
        &round(),
        &Catalogue::default(),
        &args(tilt, ReportFormat::Text),
    )
    .expect("measures")
}

pub(super) fn figure<'a>(built: &'a Built, key: &str) -> &'a Figure {
    built
        .figures
        .iter()
        .find(|figure| figure.key == key)
        .unwrap_or_else(|| panic!("no figure {key}"))
}

/// The traced stone of the template.
fn template_stone() -> ScoredStone {
    let loaded = round();
    let scoring = resolve_scoring(
        &loaded.design,
        &Catalogue::default(),
        Some(&MaterialArg::Ri(1.76)),
    )
    .expect("scoring");
    let analysis = analyze(&loaded.design);
    let solved = analysis.require_stone(&loaded.design).expect("a stone");
    ScoredStone::of(&loaded.design, solved, &scoring).expect("the stone")
}

/// The standard output of `metrics` on the template in a stone of index 1.76.
fn report_of(test: &str, flags: &[&str]) -> String {
    let input = testing::write_design(&format!("metrics-c13-{test}.psdd"), &testing::template());
    let mut argv = vec!["metrics", &input, "--ri", "1.76"];
    argv.extend_from_slice(flags);
    let outcome = testing::run(&argv);
    assert_eq!(outcome.exit, EXIT_OK, "{flags:?}: {}", outcome.stderr);
    outcome.stdout
}

fn parsed_json(test: &str, flags: &[&str]) -> Value {
    let mut flags = flags.to_vec();
    flags.push("--json");
    serde_json::from_str(&report_of(test, &flags)).expect("valid JSON")
}

/// The header and the rows of a CSV whose cells hold no comma.
fn csv_table(text: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let mut lines = text
        .lines()
        .map(|line| line.split(',').map(str::to_owned).collect::<Vec<_>>());
    let header = lines.next().expect("a header");
    let rows: Vec<Vec<String>> = lines.collect();
    assert!(rows.iter().all(|row| row.len() == header.len()), "{text}");
    (header, rows)
}

fn cell<'a>(header: &[String], row: &'a [String], name: &str) -> &'a str {
    let at = header
        .iter()
        .position(|column| column == name)
        .unwrap_or_else(|| panic!("no column {name}: {header:?}"));
    &row[at]
}

/// C13/02: fails when the text, the JSON or the CSV does not say which figure model it holds.
#[test]
fn the_report_names_the_figure_model() {
    let text = report_of("model", &[]);
    assert!(text.contains("\nFigure model 2\n"), "{text}");
    assert_eq!(parsed_json("model", &[])["figure_model"], 2);
    let (header, rows) = csv_table(&report_of("model", &["--csv"]));
    assert_eq!(cell(&header, &rows[0], "figure_model"), "2");
    assert_eq!(cell(&header, &rows[0], "table_up_rating"), "standard");
}

/// C13/02: fails when a column that was there before the figure model moves under any of the
/// options, or a column of the figure model does not follow `tilt_range_deg`.
///
/// The older row holds 4 leading columns, 19 older figures, 8 appended ones, 121 pattern
/// columns (two grids of 4 regions of 14, and 9 between them) and the range: the range is
/// column 152, and the model's number follows it.
#[test]
fn the_old_csv_columns_keep_their_positions() {
    const LEADING: [&str; 12] = [
        "design",
        "material",
        "refractive_index",
        "lighting",
        "table_up_brilliance_pct",
        "table_up_windowing_pct",
        "table_up_extinction_pct",
        "table_up_fire_index",
        "table_up_scintillation_pct",
        "tilt_brilliance_pct",
        "tilt_windowing_pct",
        "tilt_extinction_pct",
    ];
    let flags = ["--csv", "--pattern", "--tilt", "--tilt-range", "45"];
    let (header, rows) = csv_table(&report_of("columns", &flags));
    assert_eq!(header[..12], LEADING);
    assert_eq!(header[22], "warnings");
    assert_eq!(header[23], GIRDLE_LINE_KEY);
    assert_eq!(header[30], "table_up_aset_lost_pct");
    assert_eq!(header[31], "pattern_center_lit_pct");
    assert_eq!(header[152], "tilt_range_deg");
    assert_eq!(rows[0][152], "45");
    let added = [
        "figure_model",
        "table_up_glare_pct",
        "table_up_head_shadow_pct",
        "table_up_leak_pct",
        "table_up_dark_sky_pct",
        "table_up_unresolved_pct",
        "table_up_lit_pct",
        "table_up_extinct_by_head_pct",
        "table_up_brilliance_no_head_pct",
        "table_up_brilliance_head_10_pct",
        "table_up_brilliance_head_23_pct",
        "table_up_brilliance_head_30_pct",
        "tilt_to_window_state",
        "tilt_to_window_deg",
        "tilt_motion",
        "table_up_rating",
        "table_up_fire_unpaired_pct",
        "table_up_fire_spread_deg",
        "table_up_rock_difference",
    ];
    assert_eq!(header[153..], added);
    assert_eq!(cell(&header, &rows[0], "tilt_motion"), "rocked");

    let mut with_sky = flags.to_vec();
    with_sky.extend(["--sky", "mid-dome", "--precision"]);
    let (longer, longer_rows) = csv_table(&report_of("columns", &with_sky));
    assert_eq!(longer[..header.len()], header[..]);
    assert_eq!(longer[header.len()], "sky");
    assert_eq!(longer.last().map(String::as_str), Some("precision_status"));
    assert!(
        longer_rows
            .iter()
            .all(|row| row[..header.len()] == rows[0][..])
    );
}

/// The keys of the figures that are shown for comparison.
const COMPARISON_KEYS: [&str; 3] = [
    "table_up_fire_unpaired_pct",
    "table_up_fire_spread_deg",
    "table_up_rock_difference",
];

/// Fails when the three keys are not the last of the figure model's group, move a column
/// that was there before under `--pattern` or `--tilt-range`, or a cell holds another value.
///
/// The columns before them: 4 leading, 16 older figures (19 with the tilts), 8 appended, 121
/// of `--pattern`, `tilt_range_deg`, then 13 keys of the model's group (16 with the tilts).
/// So `figure_model` stands at 28, at 28 + 121 = 149, at 28 + 3 + 1 = 32 and at
/// 32 + 121 = 153.
#[test]
fn the_fire_and_rock_keys_are_appended_last() {
    let keys = model_report::FIGURE_MODEL_CSV_KEYS;
    assert_eq!(keys[keys.len() - 4], "table_up_rating");
    assert_eq!(keys[keys.len() - 3..], COMPARISON_KEYS);

    let range = ["--tilt", "--tilt-range", "15"];
    let mut values: Option<Vec<String>> = None;
    for (pattern, tilted, model_at, group) in [
        (false, false, 28, 13),
        (true, false, 149, 13),
        (false, true, 32, 16),
        (true, true, 153, 16),
    ] {
        let mut flags = vec!["--csv"];
        if pattern {
            flags.push("--pattern");
        }
        if tilted {
            flags.extend(range);
        }
        let (header, rows) = csv_table(&report_of("fire-columns", &flags));
        assert_eq!(header[model_at], "figure_model", "{flags:?}");
        assert_eq!(header[model_at + group - 1], "table_up_rating", "{flags:?}");
        assert_eq!(header[model_at + group..], COMPARISON_KEYS, "{flags:?}");
        // Table-up figures: neither option moves them.
        let read = rows[0][model_at + group..].to_vec();
        assert_eq!(
            *values.get_or_insert_with(|| read.clone()),
            read,
            "{flags:?}"
        );
    }
}

/// Fails when the text, the JSON or the CSV prints another value or unit than the
/// table-up measurement holds, takes one figure for another, or writes an absent figure as a
/// number or a measured zero as absent.
///
/// The expected values are those of the kernel's table-up evaluation of the template in
/// diamond, not read from the report.
#[test]
fn the_fire_and_rock_figures_keep_their_values_units_and_absences() {
    let loaded = round();
    let diamond = MaterialArg::Named("Diamond".to_string());
    let scoring =
        resolve_scoring(&loaded.design, &Catalogue::default(), Some(&diamond)).expect("scoring");
    let analysis = analyze(&loaded.design);
    let solved = analysis.require_stone(&loaded.design).expect("a stone");
    let stone = ScoredStone::of(&loaded.design, solved, &scoring).expect("the stone");
    let table = evaluate_gem_optical_metrics_finished(
        stone.finished(),
        &stone.gem,
        0.0,
        FACE_UP_PITCH,
        canonical_environment(),
    );
    let expected = [
        table.fire_unpaired_pct,
        table.fire_spread_deg,
        table.rock_difference,
    ]
    .map(|value| format!("{:.2}", value.expect("measured")));
    assert!(
        expected[0] != expected[1] && expected[1] != expected[2] && expected[0] != expected[2],
        "premise: a swap shows: {expected:?}"
    );

    let input = testing::write_design("metrics-f7-values.psdd", &testing::template());
    let run = |format: &[&str]| {
        let mut argv = vec!["metrics", input.as_str(), "--material", "Diamond"];
        argv.extend_from_slice(format);
        let outcome = testing::run(&argv);
        assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
        outcome.stdout
    };
    let (header, rows) = csv_table(&run(&["--csv"]));
    let report: Value = serde_json::from_str(&run(&["--json"])).expect("valid JSON");
    let text = run(&[]);
    let printed = |label: &str| {
        let line = text
            .lines()
            .find_map(|line| line.trim_start().strip_prefix(label))
            .unwrap_or_else(|| panic!("no line {label}: {text}"));
        line.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    for ((key, label, unit), value) in [
        (COMPARISON_KEYS[0], "Fire not judged", " %"),
        (COMPARISON_KEYS[1], "Mean color spread", ""),
        (COMPARISON_KEYS[2], "Rock difference", ""),
    ]
    .into_iter()
    .zip(&expected)
    {
        assert_eq!(cell(&header, &rows[0], key), value, "{key}");
        let number: f64 = value.parse().expect("a number");
        let read = report["figures"][key].as_f64().expect(key);
        assert!((read - number).abs() < 0.006, "{key}: {read} {number}");
        assert_eq!(printed(label), format!("{value}{unit}"), "{key}");
    }
}

/// Fails when one figure is filled from another, a measured zero reads as absent or an
/// absent figure as a number.
#[test]
fn the_fire_and_rock_figures_tell_zero_from_absent() {
    let stone = template_stone();
    let table = evaluate_gem_optical_metrics_finished(
        stone.finished(),
        &stone.gem,
        0.0,
        FACE_UP_PITCH,
        canonical_environment(),
    );
    for at in 0..3 {
        let only = |value: Option<f32>| {
            let mut three = [None; 3];
            three[at] = value;
            let [fire_unpaired_pct, fire_spread_deg, rock_difference] = three;
            model_report::comparison_figures(&GemOpticalMetrics {
                fire_unpaired_pct,
                fire_spread_deg,
                rock_difference,
                ..table
            })
        };
        for (value, csv) in [(Some(0.0), "0.00"), (Some(12.5), "12.50"), (None, "")] {
            let figures = only(value);
            assert_eq!(figures[at].key, COMPARISON_KEYS[at]);
            assert_eq!(figures[at].csv(), csv, "{at} {value:?}");
            assert_eq!(figures[at].json().is_null(), value.is_none(), "{at}");
            assert_eq!(
                figures[at].value_text(),
                if value.is_none() { "n/a" } else { csv },
                "{at}"
            );
            for other in (0..3).filter(|other| *other != at) {
                assert_eq!(figures[other].csv(), "", "{at} fills {other}");
            }
        }
    }
}

/// C13/02: fails when the chosen sky and head are not named in a form, or a rated figure
/// follows them.
#[test]
fn sky_and_head_are_echoed_in_the_report() {
    let flags = ["--sky", "fading-dome", "--head", "12", "--hard-head"];
    let plain = parsed_json("echo", &[]);
    let chosen = parsed_json("echo", &flags);
    assert_eq!(chosen["figures"], plain["figures"], "the rated figures");
    assert!(plain.get("sky_diagnostic").is_none());
    let block = &chosen["sky_diagnostic"];
    assert_eq!(block["sky"], "fading-dome");
    assert_eq!(block["head_deg"], 12.0);
    assert_eq!(block["head_edge"], "hard");

    let mut csv_flags = flags.to_vec();
    csv_flags.push("--csv");
    let (header, rows) = csv_table(&report_of("echo", &csv_flags));
    assert_eq!(cell(&header, &rows[0], "sky"), "fading-dome");
    assert_eq!(cell(&header, &rows[0], "sky_head_deg"), "12.00");
    assert_eq!(cell(&header, &rows[0], "sky_head_edge"), "hard");

    let report = report_of("echo", &flags);
    assert!(
        report.contains("\nChosen sky and head (a diagnostic, not the rated standard):\n"),
        "{report}"
    );
    // Under a light of the viewport the table-up figures are still the rated standard.
    let tent = parsed_json("echo", &["--lighting", "tent"]);
    assert_eq!(tent["figures"]["table_up_rating"], "standard");
    assert_eq!(plain["figures"]["table_up_rating"], "standard");
}

/// The keys of the block "In this light" with the figure of a view they print.
fn light_figures(view: &GemOpticalMetrics) -> [(&'static str, f32); 6] {
    [
        ("light_brilliance_pct", view.brilliance_pct),
        ("light_fire_index", view.fire_index),
        ("light_scintillation_pct", view.scintillation_pct),
        ("light_windowing_pct", view.windowing_pct),
        ("light_extinction_pct", view.extinction_pct),
        ("light_contrast", view.aset.expect("area figures").contrast),
    ]
}

/// C14/04: fails when `--lighting` moves a rated figure, a tilt average, a pattern figure or
/// a CSV cell, when the report under another light lacks the block "In this light", or when
/// the block is not the view of that light.
///
/// The block is compared with the leaves of one trace summed under the sky and head of the
/// light, the path the app's view card takes.
#[test]
fn the_standard_figures_do_not_follow_the_lighting_option() {
    let flags = ["--pattern", "--tilt", "--tilt-range", "15"];
    let mut tent_flags = flags.to_vec();
    tent_flags.extend(["--lighting", "tent"]);
    let plain = parsed_json("rated", &flags);
    let tent = parsed_json("rated", &tent_flags);
    assert_eq!(tent["figures"], plain["figures"]);
    assert_eq!(tent["lighting"], plain["lighting"]);
    for key in [
        "table_up_brilliance_pct",
        "tilt_windowing_pct",
        "pattern_window_tilt_10_pct",
        "pattern_face_lit_pct",
    ] {
        assert!(plain["figures"][key].is_number(), "{key}");
    }
    assert!(plain.get("in_this_light").is_none());

    let block = &tent["in_this_light"];
    assert_eq!(block["lighting"], "tent");
    let stone = template_stone();
    let environment =
        LightingPreset::LightTent.studio(1.0, CANONICAL_LIGHT_YAW, CANONICAL_LIGHT_PITCH);
    let (sky, head) = metric_sky(&environment).expect("the tent lights white paper");
    let trace = trace_pose_set(
        stone.finished(),
        &stone.gem,
        (0.0, FACE_UP_PITCH),
        FACE_GRID,
        MetricsWanted::ALL,
    );
    let view = sum_pose_figures(&trace, &sky, head).into_display();
    for (key, expected) in light_figures(&view) {
        let read = block["figures"][key].as_f64().expect(key);
        assert!(
            (read - f64::from(expected)).abs() < 0.01,
            "{key}: {read} {expected}"
        );
    }
    assert_ne!(
        block["figures"]["light_brilliance_pct"], plain["figures"]["table_up_brilliance_pct"],
        "premise: the tent reads otherwise"
    );

    let report = report_of("rated", &["--lighting", "tent"]);
    assert!(report.contains("\nIn this light:\n"), "{report}");
    assert!(!report_of("rated", &["--lighting", "grading"]).contains("In this light"));

    let mut csv_flags = flags.to_vec();
    csv_flags.push("--csv");
    let mut tent_csv = tent_flags.clone();
    tent_csv.push("--csv");
    assert_eq!(
        report_of("rated", &tent_csv),
        report_of("rated", &csv_flags)
    );
}

/// C14/04: fails when a light that gives white paper none stops the rating, or its block holds
/// a number instead of saying that there is no light.
#[test]
fn a_light_without_white_paper_leaves_the_ratings_and_empties_the_block() {
    let unlit = MetricsArgs {
        lighting: LightingPreset::UvLamp365,
        ..args(false, ReportFormat::Text)
    };
    let dark = build(&round(), &Catalogue::default(), &unlit).expect("the ratings measure");
    let rated = built(false);
    let key = "table_up_brilliance_pct";
    assert_eq!(
        figure(&dark, key).value_text(),
        figure(&rated, key).value_text()
    );
    let block = dark.in_this_light.as_ref().expect("the block");
    assert!(block.dark);
    assert!(
        block
            .figures
            .iter()
            .filter(|figure| !matches!(figure.key, "light_lighting" | "light_head_deg"))
            .all(|figure| figure.json().is_null())
    );
    assert!(text_report(&dark).contains("No light in this view to measure."));
}

/// C13/02: fails when the even dome, which is the standard's dome, does not read the rated
/// table-up figures with the head of 16 degrees, or the options never reach the figures.
#[test]
fn the_even_dome_equals_the_standard_table_up() {
    let even = parsed_json("even", &["--sky", "even-dome"]);
    let sky = &even["sky_diagnostic"]["figures"];
    for name in [
        "brilliance_pct",
        "glare_pct",
        "head_shadow_pct",
        "leak_pct",
        "dark_sky_pct",
        "unresolved_pct",
        "windowing_pct",
        "extinction_pct",
        "lit_pct",
        "extinct_by_head_pct",
        "fire_index",
        "scintillation_pct",
    ] {
        let rated = &even["figures"][format!("table_up_{name}")];
        assert!(rated.is_number(), "{name}");
        assert_eq!(&sky[format!("sky_{name}")], rated, "{name}");
    }
    assert_eq!(sky["sky_contrast"], even["figures"][CONTRAST_KEY]);
    let fading = parsed_json("even", &["--sky", "fading-dome"]);
    assert_ne!(
        fading["sky_diagnostic"]["figures"]["sky_brilliance_pct"],
        even["figures"]["table_up_brilliance_pct"]
    );
}

/// C13/02: fails when the curve of a chosen sky is not Brilliance plus Glare of the poses of
/// the tilt sweep under that sky and head.
///
/// Each pose is rated on its own here, at angles written out: a tilt of `t` degrees is a pitch
/// of `90 - |t|` at the azimuth, turned by 180 degrees for a negative one.
#[test]
fn the_brightness_curve_is_that_of_each_pose_under_the_sky() {
    let flags = [
        "--tilt",
        "--tilt-range",
        "15",
        "--sky",
        "fading-dome",
        "--head",
        "12",
        "--hard-head",
    ];
    let report = parsed_json("curve", &flags);
    let curve = &report["sky_diagnostic"]["tilt_curve"];
    assert_eq!(curve["tilt_deg"].as_array().map(Vec::len), Some(31));
    let stone = template_stone();
    let (sky, head) = (Sky::fading_dome(), Head::hard(12.0));
    for (at, azimuth) in [0.0_f32, 45.0, 90.0, 135.0].into_iter().enumerate() {
        let axis = &curve["axes"][at];
        for (slot, tilt) in [(0, -15_i16), (15, 0), (22, 7)] {
            let yaw = if tilt < 0 { azimuth + 180.0 } else { azimuth };
            let pose = if tilt == 0 {
                (0.0, FACE_UP_PITCH)
            } else {
                (yaw.to_radians(), f32::from(90 - tilt.abs()).to_radians())
            };
            let observed = evaluate_pose_figures(
                stone.finished(),
                &stone.gem,
                pose,
                FACE_GRID,
                &sky,
                head,
                MetricsWanted::CONSUMED_ONLY,
            );
            let energy = observed
                .d_line
                .value
                .and_then(|value| value.active_energy)
                .expect("energy figures");
            let expected = f64::from(energy.brilliance_pct + energy.glare_pct);
            let read = axis["sky_brightness_pct"][slot].as_f64().expect("a value");
            assert!(
                (read - expected).abs() < 0.01,
                "{azimuth} {tilt}: {read} {expected}"
            );
        }
        assert!(axis["rated_windowing_pct"].is_array());
    }
}

/// C13/01: fails when the program's own standard can be given a hard head.
#[test]
fn a_hard_head_is_refused_for_the_standard() {
    let input = testing::write_design("metrics-c13-hard.psdd", &testing::template());
    let outcome = testing::run(&["metrics", &input, "--ri", "1.76", "--hard-head"]);
    assert_eq!(outcome.exit, EXIT_USAGE, "{}", outcome.stdout);
    assert!(
        outcome.stderr.contains("--hard-head needs"),
        "{}",
        outcome.stderr
    );
}

/// C13/04: fails when `--precision` leaves out an area figure or a grid, gives a difference
/// that is not that of its two values, or its values are not those the report prints.
#[test]
fn precision_lists_the_area_figures_too() {
    let flags = ["--precision", "--pattern", "--tilt", "--tilt-range", "15"];
    let report = parsed_json("precision", &flags);
    let entries = report["precision"].as_array().expect("entries");
    let entry = |name: &str, grid: u64| {
        entries
            .iter()
            .find(|e| e["figure"] == name && e["grid"] == grid && e["light"] == "standard")
            .unwrap_or_else(|| panic!("no {name} on {grid}"))
    };
    for name in [
        "brilliance_pct",
        "windowing_pct",
        "extinction_pct",
        "contrast",
    ] {
        for grid in [24, 48] {
            let e = entry(name, grid);
            assert_eq!(e["status"], "compared", "{name}");
            let value = e["value"].as_f64().expect("a value");
            let shifted = e["shifted_value"].as_f64().expect("a shifted value");
            let difference = e["abs_difference"].as_f64().expect("a difference");
            assert!((difference - (value - shifted).abs()).abs() < 2e-4, "{e}");
            assert!(e["common_samples"].as_u64().is_some_and(|n| n > 0), "{e}");
        }
    }
    let figures = &report["figures"];
    for (name, printed) in [
        ("brilliance_pct", "table_up_brilliance_pct"),
        ("windowing_pct", "table_up_windowing_pct"),
        ("contrast", CONTRAST_KEY),
        ("tilt_mean_brilliance_pct", "tilt_brilliance_pct"),
        ("tilt_mean_windowing_pct", "tilt_windowing_pct"),
    ] {
        let value = entry(name, 48)["value"].as_f64().expect("a value");
        let shown = figures[printed].as_f64().expect("a figure");
        assert!((value - shown).abs() < 0.01, "{name}: {value} {shown}");
    }
    // Four axes of 2 x 15 + 1 tilts.
    assert_eq!(entry("tilt_mean_brilliance_pct", 48)["samples"], 124);
    assert_eq!(
        entry("tilt_max_pose_brilliance_pct", 24)["status"],
        "compared"
    );
    assert_eq!(entry("pattern_face_lit_pct", 64)["status"], "compared");
    assert!(entries.iter().all(|e| e["light"] == "standard"));
}

/// C13/04: fails when a pair that cannot be formed carries a difference or does not say why.
#[test]
fn precision_says_why_a_pair_does_not_exist() {
    let unlit = precision::unlit();
    for pair in precision::pose_pairs("lighting", 48, [unlit, unlit], None) {
        assert_eq!(pair.status, "missing_reference", "{}", pair.figure);
        assert_eq!(
            (pair.value, pair.shifted, pair.abs_difference),
            (None, None, None)
        );
    }
    for pair in precision::tilt_pairs("sky", 48, &[unlit], &[unlit]) {
        assert_eq!(pair.status, "missing_reference", "{}", pair.figure);
        assert_eq!(pair.abs_difference, None);
    }
    let stone = template_stone();
    let trace = trace_pose_set(
        stone.finished(),
        &stone.gem,
        (0.0, FACE_UP_PITCH),
        24,
        MetricsWanted::ALL,
    );
    let observed = sum_pose_figures(&trace, &Sky::standard(), Head::soft(16.0));
    let apart = CellOverlap {
        first: 4,
        second: 3,
        common: 0,
    };
    for pair in precision::pose_pairs("standard", 24, [observed, observed], Some(apart)) {
        assert_eq!(pair.status, "no_common_hits", "{}", pair.figure);
        assert_eq!(pair.abs_difference, None);
    }
}

/// C13/02: fails when the grid is not the chosen sky's, or its Contrast line is another number
/// than the Contrast the report prints for that sky.
#[test]
fn the_printed_grid_follows_the_sky_and_the_head() {
    let flags = ["--sky", "even-dome", "--head", "10", "--hard-head"];
    let mut with_grid = flags.to_vec();
    with_grid.push("--aset-grid");
    let chosen = report_of("grid-sky", &with_grid);
    let plain = report_of("grid-sky", &["--aset-grid"]);
    // The caption, 48 rows and the Contrast line.
    let block = |text: &str| {
        let start = text.find(&grid_caption(48)).expect("a grid");
        let lines = text[start..].lines().take(50);
        lines.map(str::to_owned).collect::<Vec<_>>()
    };
    let contrast = |lines: &[String]| {
        let line = lines.last().expect("the Contrast line");
        line.rsplit(' ').next().expect("a value").to_owned()
    };
    let (chosen_grid, plain_grid) = (block(&chosen), block(&plain));
    let printed = parsed_json("grid-sky", &flags)["sky_diagnostic"]["figures"]["sky_contrast"]
        .as_f64()
        .expect("a number");
    assert_eq!(contrast(&chosen_grid), format!("{printed:.2}"));
    assert_ne!(contrast(&chosen_grid), contrast(&plain_grid));
    assert_ne!(chosen_grid[1..49], plain_grid[1..49]);
}

/// C13/03: fails when a crossing at 90 degrees, no crossing and an unmeasured sweep are not
/// told apart, or an absent angle reads as a number.
#[test]
fn the_tilt_to_window_states_are_told_apart() {
    for (onset, state, degrees) in [
        (TiltToWindow::Crossed(90.0), "crossed", "90.00"),
        (TiltToWindow::Crossed(0.0), "crossed", "0.00"),
        (TiltToWindow::Never, "never", ""),
        (TiltToWindow::Unavailable, "unavailable", ""),
    ] {
        let [first, second] = model_report::onset_figures(onset);
        assert_eq!(first.csv(), state);
        assert_eq!(second.csv(), degrees, "{state}");
        assert_eq!(second.json().is_null(), degrees.is_empty(), "{state}");
    }
}

/// C13/03: fails when curves that first window at 90 degrees, curves that never do and curves
/// with a missing pose do not reach the report as those three states.
///
/// The curves are written out: no windowing but at one end, where the onset value itself puts
/// the interpolated crossing on 90 degrees exactly.
#[test]
fn a_crossing_at_ninety_degrees_and_no_crossing_reach_the_report() {
    let flat = AxisProfile {
        brilliance: [60.0; 181],
        extinction: [10.0; 181],
        windowing: [0.0; 181],
        measured: true,
        extras: None,
    };
    let report = |axes: &[AxisProfile]| {
        let [state, degrees] = model_report::onset_figures(tilt_to_window(axes));
        (state.csv(), degrees.csv())
    };
    let mut axes = vec![flat; 4];
    assert_eq!(report(&axes), ("never".to_owned(), String::new()));
    axes[2].windowing[180] = WINDOW_ONSET_PCT;
    assert_eq!(report(&axes), ("crossed".to_owned(), "90.00".to_owned()));
    axes[1].measured = false;
    assert_eq!(report(&axes), ("unavailable".to_owned(), String::new()));
}
