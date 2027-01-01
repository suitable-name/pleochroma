//! The README's account of `metrics` is checked against what the command prints.
//!
//! The command is run through [`pleochroma_cli::run_command_line`] on two small designs written
//! here: a roof, whose figures follow by hand, and a plain brilliant.

use pleochroma_cli::{EXIT_OK, EXIT_USAGE, Outcome, run_command_line};
use serde_json::Value;
use std::{collections::BTreeSet, path::PathBuf};

const README: &str = include_str!("../README.md");

/// A table over two pavilion planes at 45 degrees that meet in a ridge, with vertical walls.
/// In an index above the square root of 2 every ray that enters the table straight down is
/// reflected twice and leaves straight up again.
const ROOF: &str = "GemCad 5.0\n\
    g 96 0\n\
    y 2 y\n\
    I 1.54\n\
    H Roof\n\
    a -45 1 48 n P 96\n\
    a 90 1 24 n G 48 72 96\n\
    a 0 0.2 n T\n";

/// Eight pavilion mains, eight crown mains, the girdle and a table.
const BRILLIANT: &str = "GemCad 5.0\n\
    g 96 0\n\
    y 8 y\n\
    I 1.76\n\
    H Plain Brilliant\n\
    a -41 0.6938 12 n P 24 36 48 60 72 84 96\n\
    a 90 1 12 n G 24 36 48 60 72 84 96\n\
    a 35 0.6145 12 n C 24 36 48 60 72 84 96\n\
    a 0 0.35 n T\n";

/// `text` with every run of white space collapsed to one space.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Writes `text` as `name` in a folder of this test process and returns the path.
fn design(name: &str, text: &str) -> String {
    let folder: PathBuf = std::env::temp_dir().join(format!(
        "pleochroma-cli-metrics-docs-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&folder).expect("the fixture folder");
    let path = folder.join(name);
    std::fs::write(&path, text).expect("the fixture is written");
    path.to_string_lossy().into_owned()
}

/// Runs `metrics` on `path` with `flags`.
fn metrics(path: &str, flags: &[&str]) -> Outcome {
    let args: Vec<String> = ["metrics", path]
        .iter()
        .chain(flags)
        .map(|word| (*word).to_string())
        .collect();
    run_command_line(&args)
}

/// The standard output of a run that has to succeed.
fn report(path: &str, flags: &[&str]) -> String {
    let outcome = metrics(path, flags);
    assert_eq!(outcome.exit, EXIT_OK, "{flags:?}: {}", outcome.stderr);
    outcome.stdout
}

fn json(path: &str, flags: &[&str]) -> Value {
    let mut all = flags.to_vec();
    all.push("--json");
    serde_json::from_str(&report(path, &all)).expect("valid JSON")
}

/// The header and the rows of the CSV report.
fn csv(path: &str, flags: &[&str]) -> (Vec<String>, Vec<Vec<String>>) {
    let mut all = flags.to_vec();
    all.push("--csv");
    let text = report(path, &all);
    let mut lines = text
        .lines()
        .map(|line| line.split(',').map(str::to_owned).collect::<Vec<String>>());
    let header = lines.next().expect("a header line");
    (header, lines.collect())
}

/// The part of the README under `heading`, up to the next heading of the same level.
fn part<'a>(text: &'a str, heading: &str) -> &'a str {
    let start = text
        .find(&format!("\n{heading}"))
        .unwrap_or_else(|| panic!("the README has no {heading:?}"));
    let rest = &text[start + 1 + heading.len()..];
    let level = heading.split(' ').next().expect("hashes");
    rest.find(&format!("\n{level} "))
        .map_or(rest, |end| &rest[..end])
}

/// One row of a key table: the text label, the key and the unit.
struct Row {
    label: String,
    key: String,
    unit: String,
}

/// The rows of the key table under `heading` of "Figures of metrics".
fn table(heading: &str) -> Vec<Row> {
    let section = part(README, "## Figures of metrics");
    let rows: Vec<Row> = part(section, heading)
        .lines()
        .filter_map(|line| {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            let key = cells.get(2)?.strip_prefix('`')?.strip_suffix('`')?;
            Some(Row {
                label: (*cells.get(1)?).to_owned(),
                key: key.to_owned(),
                unit: (*cells.get(3)?).to_owned(),
            })
        })
        .collect();
    assert_ne!(rows.len(), 0, "no table under {heading}");
    rows
}

fn keys(rows: &[Row]) -> BTreeSet<&str> {
    rows.iter().map(|row| row.key.as_str()).collect()
}

fn object_keys(value: &Value) -> BTreeSet<&str> {
    value
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect()
}

/// The `(label, is a percentage)` of every figure line of `text`, sorted.
fn text_units(text: &str) -> Vec<(String, bool)> {
    let mut found: Vec<(String, bool)> = text
        .lines()
        .filter_map(|line| line.strip_prefix("  "))
        .map(|line| {
            let percent = line.ends_with(" %");
            let line = line.strip_suffix(" %").unwrap_or(line);
            let (label, _value) = line.rsplit_once(' ').expect("a label and a value");
            (label.trim_end().to_owned(), percent)
        })
        .collect();
    found.sort();
    found
}

/// The same pairs as the README's rows give them.
fn table_units<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Vec<(String, bool)> {
    let mut expected: Vec<(String, bool)> = rows
        .into_iter()
        .map(|row| (row.label.clone(), row.unit == "percent"))
        .collect();
    expected.sort();
    expected
}

fn number(figures: &Value, key: &str) -> f64 {
    figures[key]
        .as_f64()
        .unwrap_or_else(|| panic!("{key} is no number: {}", figures[key]))
}

/// The figures of the roof under an index of 1.54, worked out by hand.
///
/// Every table-up ray is reflected twice at 45 degrees (total reflection, the critical angle
/// is 40.5 degrees) and leaves straight back along the line of sight. That direction is 90
/// degrees above the plane across the line of sight, so the whole face is in the blue zone. The
/// head of 16 degrees covers it, so Brilliance is 0 and the face is extinct; without a head it
/// is 1 minus the surface reflection `((n - 1) / (n + 1))^2 = 0.045198`.
fn assert_the_roof_figures(figures: &Value) {
    for (key, expected) in [
        ("table_up_aset_blue_pct", 100.0),
        ("table_up_aset_red_pct", 0.0),
        ("table_up_aset_green_pct", 0.0),
        ("table_up_aset_dark_pct", 0.0),
        ("table_up_windowing_pct", 0.0),
        ("table_up_extinction_pct", 100.0),
        ("table_up_brilliance_pct", 0.0),
        ("table_up_brilliance_no_head_pct", 95.48),
    ] {
        let read = number(figures, key);
        assert!((read - expected).abs() < 0.05, "{key}: {read} {expected}");
    }
}

/// The keys, their CSV order, the units and the chosen standard are those the README's
/// table states. Fails on a key the table lacks, on a row the command does not print, and on a
/// unit or label that differs.
#[test]
fn documented_output_matches_command() {
    let roof = design("documented.asc", ROOF);
    let flags = ["--ri", "1.54", "--tilt", "--tilt-range", "15"];
    let rated = table("### Rated figures");

    let (header, _) = csv(&roof, &flags);
    assert_eq!(
        header[..4],
        ["design", "material", "refractive_index", "lighting"]
    );
    let columns: Vec<&str> = header[4..].iter().map(String::as_str).collect();
    let documented: Vec<&str> = rated.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(columns, documented);

    let value = json(&roof, &flags);
    let mut in_figures = keys(&rated);
    assert!(in_figures.remove("figure_model") && in_figures.remove("tilt_range_deg"));
    assert_eq!(object_keys(&value["figures"]), in_figures);
    assert_eq!(value["lighting"], "iso");
    assert_eq!(value["figure_model"], 2);
    assert_eq!(value["tilt_range_deg"], 15);
    let figures = &value["figures"];
    assert_eq!(figures["table_up_rating"], "standard");
    assert_eq!(figures["tilt_motion"], "rocked");
    let state = figures["tilt_to_window_state"].as_str().expect("a state");
    assert!(
        ["crossed", "never", "unavailable"].contains(&state),
        "{state}"
    );
    assert_eq!(
        figures["tilt_to_window_deg"].is_number(),
        state == "crossed"
    );
    assert_the_roof_figures(figures);

    let text = report(&roof, &flags);
    let body = text.split("\nNotes").next().expect("the figures");
    let lines = rated
        .iter()
        .filter(|row| !matches!(row.key.as_str(), "figure_model" | "tilt_range_deg"));
    assert_eq!(text_units(body), table_units(lines));
}

/// The lines of the text block headed `heading`.
fn block<'a>(text: &'a str, heading: &str) -> &'a str {
    let start = text
        .find(&format!("\n{heading}\n"))
        .unwrap_or_else(|| panic!("no block {heading:?}: {text}"));
    let rest = &text[start + heading.len() + 2..];
    rest.split("\n\n").next().expect("the block")
}

/// The light of `--lighting` and the sky of `--sky` are reported as the README says and
/// move no rating. Fails on an undocumented key or unit of either block.
#[test]
fn the_chosen_light_and_sky_match_their_tables() {
    let roof = design("chosen.asc", ROOF);
    let flags = [
        "--ri",
        "1.54",
        "--lighting",
        "tent",
        "--sky",
        "fading-dome",
        "--head",
        "12",
        "--hard-head",
    ];
    let value = json(&roof, &flags);
    assert_eq!(value["lighting"], "iso");
    assert_the_roof_figures(&value["figures"]);
    let light = table("### In this light");
    let in_light = &value["in_this_light"];
    assert_eq!(in_light["lighting"], "tent");
    assert_eq!(in_light["figures"]["light_lighting"], "tent");
    assert_eq!(object_keys(&in_light["figures"]), keys(&light));

    let sky = table("### Chosen sky");
    let diagnostic = &value["sky_diagnostic"];
    assert_eq!(diagnostic["sky"], "fading-dome");
    assert_eq!(diagnostic["head_deg"], 12.0);
    assert_eq!(diagnostic["head_edge"], "hard");
    let without_tilt = || {
        sky.iter()
            .filter(|row| row.key != "sky_tilt_brightness_pct")
    };
    let expected: BTreeSet<&str> = without_tilt().map(|row| row.key.as_str()).collect();
    assert_eq!(object_keys(&diagnostic["figures"]), expected);

    let text = report(&roof, &flags);
    assert_eq!(
        text_units(block(&text, "In this light:")),
        table_units(&light)
    );
    let heading = "Chosen sky and head (a diagnostic, not the rated standard):";
    assert_eq!(
        text_units(block(&text, heading)),
        table_units(without_tilt())
    );
}

/// With `--sky` and `--tilt` the sky's columns follow the rated ones in the documented
/// order, then the curves under the documented names.
#[test]
fn the_sky_columns_follow_the_rated_columns() {
    let roof = design("columns.asc", ROOF);
    let (header, _) = csv(&roof, &["--ri", "1.54", "--tilt", "--sky", "mid-dome"]);
    let mut expected: Vec<String> = ["design", "material", "refractive_index", "lighting"]
        .map(str::to_owned)
        .to_vec();
    let rated = table("### Rated figures");
    expected.extend(
        rated
            .into_iter()
            .map(|row| row.key)
            .filter(|key| key != "tilt_range_deg"),
    );
    expected.extend(table("### Chosen sky").into_iter().map(|row| row.key));
    expected.push("sky_tilt_curve_tilt_deg".to_owned());
    for axis in [0, 45, 90, 135] {
        for curve in [
            "rated_brilliance_pct",
            "rated_windowing_pct",
            "rated_extinction_pct",
            "sky_brightness_pct",
        ] {
            expected.push(format!("sky_tilt_curve_{axis}_{curve}"));
        }
    }
    assert_eq!(header, expected);
}

/// The pattern keys the README states: each figure of its table for every region on both
/// grids, and the face-wide keys its text names.
fn documented_pattern_keys() -> BTreeSet<String> {
    let section = part(README, "## Pattern figures");
    let mut keys: BTreeSet<String> = section
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|word| word.starts_with("pattern_") && !word.contains('<'))
        .filter(|word| !word.starts_with("pattern_grid2_"))
        .map(str::to_owned)
        .collect();
    let figures = section
        .lines()
        .filter(|line| line.starts_with("| `"))
        .filter_map(|line| line.split('|').nth(1))
        .flat_map(|cell| cell.split('`').skip(1).step_by(2));
    for figure in figures {
        for region in ["center", "mid", "rim", "face"] {
            keys.insert(format!("pattern_{region}_{figure}"));
            keys.insert(format!("pattern_grid2_{region}_{figure}"));
        }
    }
    keys
}

/// The keys of `--pattern` are those the README's pattern section states.
#[test]
fn the_pattern_keys_are_documented() {
    let roof = design("pattern.asc", ROOF);
    let value = json(&roof, &["--ri", "1.54", "--pattern"]);
    let printed: BTreeSet<String> = object_keys(&value["figures"])
        .into_iter()
        .filter(|key| key.starts_with("pattern_"))
        .map(str::to_owned)
        .collect();
    assert_eq!(printed, documented_pattern_keys());
}

/// The first cell of every row of the precision table.
fn precision_columns() -> Vec<String> {
    let section = part(README, "## Figures of metrics");
    part(section, "### Precision")
        .lines()
        .filter_map(|line| {
            let cell = line.split('|').nth(1)?.trim();
            Some(cell.strip_prefix('`')?.strip_suffix('`')?.to_owned())
        })
        .collect()
}

/// The columns and lights of `--precision` and the columns of the `--ri-range` table are
/// the documented ones.
#[test]
fn the_precision_and_range_columns_are_documented() {
    let roof = design("precision.asc", ROOF);
    let flags = [
        "--ri",
        "1.54",
        "--precision",
        "--lighting",
        "tent",
        "--sky",
        "even-dome",
    ];
    let documented = precision_columns();
    assert_eq!(documented.len(), 12, "{documented:?}");
    let (header, rows) = csv(&roof, &flags);
    let first = header.len() - documented.len();
    assert_eq!(header[first..], documented[..]);
    let lights: BTreeSet<&str> = rows.iter().map(|row| row[first + 2].as_str()).collect();
    assert_eq!(lights, BTreeSet::from(["sky", "standard", "tent"]));
    for row in &rows {
        let (figure, unit) = (row[first].as_str(), row[first + 1].as_str());
        assert!(["percent", "score", "arcmin"].contains(&unit), "{unit}");
        if figure == "fire_index" {
            assert_eq!(unit, "percent");
        }
    }
    let value = json(&roof, &flags);
    let entry = object_keys(&value["precision"][0]);
    let expected: BTreeSet<&str> = documented
        .iter()
        .map(|name| name.strip_prefix("precision_").expect("the prefix"))
        .collect();
    assert_eq!(entry, expected);

    let section = part(README, "## Figures of metrics");
    let range = flat(part(section, "### Range of refractive indices"));
    let listed = range.split("with the columns").nth(1).expect("the list");
    let names: Vec<&str> = listed.split('`').skip(1).step_by(2).collect();
    let (range_header, _) = csv(&roof, &["--ri", "1.54", "--ri-range"]);
    assert_eq!(range_header, names);
}

/// Every refused combination ends with exit code 1 and the words that the README and the
/// help page quote.
#[test]
fn refused_combinations_say_what_the_documents_quote() {
    let roof = design("refused.asc", ROOF);
    let readme = flat(part(README, "## Figures of metrics"));
    let help = flat(&report(&roof, &["--help"]));
    let cases: [(&[&str], &str); 5] = [
        (&["--tilt-range", "15"], "--tilt-range needs --tilt"),
        (
            &["--aset-grid", "--json"],
            "--aset-grid prints into the text report: leave out --json and --csv",
        ),
        (
            &["--json", "--csv"],
            "give one of --json and --csv, not both",
        ),
        (
            &["--hard-head"],
            "--hard-head needs --sky even-dome, fading-dome or mid-dome: the standard sky is \
             one of this program's own motions, and no figure of those has a hard head edge",
        ),
        (
            &["--ri-range", "--csv", "--precision"],
            "with --ri-range, --csv is the table of the range: leave out --sky, --head, \
             --hard-head and --precision",
        ),
    ];
    for (flags, words) in cases {
        let outcome = metrics(&roof, flags);
        assert_eq!(outcome.exit, EXIT_USAGE, "{flags:?}");
        assert!(outcome.stderr.contains(words), "{}", outcome.stderr);
        assert!(readme.contains(&format!("`{words}`")), "README: {words}");
        assert!(help.contains(words), "help: {words}");
    }
}

/// The lightness values of the printed grid, row by row.
fn printed_grid<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<Vec<Option<f64>>> {
    lines
        .take(48)
        .map(|line| {
            line.split_whitespace()
                .map(|cell| (cell != ".").then(|| cell.parse().expect("a value")))
                .collect()
        })
        .collect()
}

/// The grid of `--aset-grid` has the README's caption and size, and Contrast follows from
/// the printed values by the README's formula, computed here.
#[test]
fn the_printed_grid_gives_the_documented_contrast() {
    let brilliant = design("grid.asc", BRILLIANT);
    let section = part(README, "## Contrast and the zone shares");
    let caption = section
        .lines()
        .find(|line| line.starts_with("Lightness per cell"))
        .expect("the sample caption");
    let text = report(&brilliant, &["--ri", "1.76", "--aset-grid"]);
    let mut lines = text.lines().skip_while(|line| *line != caption);
    assert_eq!(lines.next(), Some(caption), "{text}");
    let grid = printed_grid(&mut lines);
    assert_eq!(grid.len(), 48);
    assert!(grid.iter().all(|row| row.len() == 48), "{text}");

    let (mut sum, mut pairs) = (0.0, 0_u32);
    for (row, values) in grid.iter().enumerate() {
        for (column, &cell) in values.iter().enumerate() {
            let right = values.get(column + 1).copied().flatten();
            let below = grid.get(row + 1).and_then(|next| next[column]);
            for other in [right, below] {
                if let (Some(a), Some(b)) = (cell, other) {
                    sum += (a - b).abs();
                    pairs += 1;
                }
            }
        }
    }
    let by_hand = sum / f64::from(pairs);
    let last = lines.next().expect("the Contrast line");
    let words = format!("over the {pairs} left-right and up-down pairs = ");
    let printed: f64 = last
        .split(&words)
        .nth(1)
        .unwrap_or_else(|| panic!("{last}"))
        .parse()
        .expect("a number");
    assert!(by_hand > 1.0, "premise: the face has a pattern: {by_hand}");
    assert!((by_hand - printed).abs() < 0.1, "{by_hand} {printed}");
    let value = json(&brilliant, &["--ri", "1.76"]);
    let figure = number(&value["figures"], "table_up_contrast");
    assert!((figure - printed).abs() < 0.006, "{figure} {printed}");
}

/// The section states the grid of 48 and nothing of the grid of 18.
#[test]
fn the_readme_describes_the_figure_model() {
    let section = flat(part(README, "## Contrast and the zone shares"));
    assert!(section.contains("48 x 48"), "{section}");
    assert!(
        section.contains("the center of the view is 90 degrees"),
        "{section}"
    );
    for gone in [
        concat!("18 x", " 18"),
        concat!("five eye", " directions"),
        concat!("10", " bounces"),
        concat!("broken up", " finely"),
    ] {
        assert!(!section.contains(gone), "the section says {gone:?}");
    }
}

/// The help page and the two sections spell "color", name no lamp of
/// that kind and no other program.
#[test]
fn the_changed_texts_follow_the_house_rules() {
    let roof = design("rules.asc", ROOF);
    let texts = [
        report(&roof, &["--help"]),
        part(README, "## Figures of metrics").to_owned(),
        part(README, "## Contrast and the zone shares").to_owned(),
    ];
    for text in texts.iter().map(|text| flat(text)) {
        for needle in [
            concat!("col", "our"),
            concat!("fluor", "escen"),
            concat!("Gem", "Ray"),
            concat!("Gem Cut", " Studio"),
            concat!("Strick", "land"),
        ] {
            assert!(!text.contains(needle), "{needle:?} in {text}");
        }
        let lamp = concat!("U", "V");
        assert!(
            !text
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word == lamp),
            "{lamp} in {text}"
        );
    }
}
