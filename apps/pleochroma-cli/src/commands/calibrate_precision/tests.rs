//! Tests of `calibrate-precision`. The values are held against `metrics --precision` of the same
//! design file, which measures it by the command of one design.

use super::{run_on, target::Target};
use crate::{
    args::CalibratePrecisionArgs,
    commands::calibration::stable_ids,
    outcome::{EXIT_DESIGN, EXIT_IO, EXIT_OK, EXIT_USAGE},
    run_command_line,
    testing::{self, csv_table},
};
use pleochroma_cut_core::MaterialSelection;
use pleochroma_vault::{
    db::sqlite::Database,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// The colored and the colorless design of the tests, as `.psdd` files.
fn design_files(prefix: &str) -> [String; 2] {
    let mut ruby = testing::template();
    ruby.material = MaterialSelection {
        name: Some("Ruby".to_string()),
        ..MaterialSelection::none()
    };
    [
        testing::write_design(&format!("{prefix}-ruby.psdd"), &ruby),
        testing::write_design(&format!("{prefix}-diamond.psdd"), &testing::template()),
    ]
}

/// A library of one entry per `(title, design file)`; an entry without a file has none.
fn library(name: &str, designs: &[(&str, Option<&str>)]) -> PathBuf {
    let path = testing::temp_path(name);
    let _ = std::fs::remove_file(&path);
    let database = Database::new(Some(&path.to_string_lossy())).expect("a library");
    for (title, file) in designs {
        let entry = FacetingDiagramEntry {
            title: (*title).to_string(),
            url: format!("local://{title}.psdd"),
            design_id: String::new(),
        };
        let detail = FacetingDiagramDetail {
            attached_files: file
                .map(|file| AttachedFile {
                    name: "stone.psdd".to_string(),
                    url: String::new(),
                    content: std::fs::read(file).expect("the design file"),
                })
                .into_iter()
                .collect(),
            ..FacetingDiagramDetail::default()
        };
        database
            .save_design(&entry, &detail, "test")
            .expect("the design is saved");
    }
    path
}

/// A target that does not exist, nor a partial file of an earlier run beside it.
fn fresh(name: &str) -> PathBuf {
    let path = testing::temp_path(name);
    let _ = std::fs::remove_file(&path);
    path
}

/// The partial files left beside `out`.
fn partials(out: &Path) -> usize {
    let name = out.file_name().expect("a name").to_string_lossy();
    std::fs::read_dir(out.parent().expect("a folder"))
        .expect("the folder")
        .filter_map(Result::ok)
        .filter(|found| {
            let found = found.file_name().to_string_lossy().into_owned();
            found.starts_with(&format!("{name}.")) && found.ends_with(".partial")
        })
        .count()
}

/// The words of a run over `library` into `out`.
fn words(library: &Path, out: &Path, more: &[&str]) -> Vec<String> {
    let mut words = vec![
        "calibrate-precision".to_string(),
        library.to_string_lossy().into_owned(),
        "--out".to_string(),
        out.to_string_lossy().into_owned(),
    ];
    words.extend(more.iter().map(ToString::to_string));
    words
}

/// The figure, light, grid and tilt range of a line, `range` being that of the whole report.
fn key(line: &BTreeMap<String, String>, range: &str) -> [String; 4] {
    let tilted = line["precision_figure"].starts_with("tilt_");
    [
        line["precision_figure"].clone(),
        line["precision_light"].clone(),
        line["precision_grid"].clone(),
        if tilted {
            range.to_string()
        } else {
            String::new()
        },
    ]
}

/// What a line says of its pair.
fn values(line: &BTreeMap<String, String>) -> Vec<String> {
    [
        "precision_unit",
        "precision_value",
        "precision_shifted_value",
        "precision_abs_difference",
        "precision_sample_kind",
        "precision_samples",
        "precision_shifted_samples",
        "precision_common_samples",
        "precision_status",
    ]
    .map(|column| line[column].clone())
    .to_vec()
}

/// Every comparison of the file is what `metrics --precision` prints for that design file
/// under the same light and tilt range, and the file lacks none of them. Fails when a figure,
/// light, grid or range is missing, extra or measured another way.
#[test]
fn every_value_is_what_metrics_precision_prints() {
    let [ruby, _] = design_files("precision-same");
    let library = library("precision-same.sqlite", &[("ruby", Some(&ruby))]);
    let out = fresh("precision-same.csv");
    let outcome = run_command_line(&words(&library, &out, &[]));
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    let written = csv_table(&std::fs::read_to_string(&out).expect("the file"));
    let written: BTreeMap<_, _> = written
        .iter()
        .map(|line| (key(line, &line["tilt_range_deg"]), values(line)))
        .collect();

    let mut printed = BTreeMap::new();
    for (more, range) in [
        (&["--tilt", "--pattern", "--lighting", "tent"][..], "90"),
        (&["--lighting", "sun"][..], ""),
        (&["--tilt", "--tilt-range", "30"][..], "30"),
    ] {
        let mut words = vec!["metrics", ruby.as_str(), "--precision", "--csv"];
        words.extend(more);
        let outcome = testing::run(&words);
        assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
        for line in csv_table(&outcome.stdout) {
            let found = values(&line);
            if let Some(before) = printed.insert(key(&line, range), found.clone()) {
                assert_eq!(before, found, "two runs of metrics disagree");
            }
        }
    }
    assert_eq!(
        written.keys().collect::<Vec<_>>(),
        printed.keys().collect::<Vec<_>>()
    );
    for (key, value) in &written {
        assert_eq!(value, &printed[key], "{key:?}");
    }
}

type Line = BTreeMap<String, String>;

/// The lines of the design `title`.
fn lines_of<'a>(lines: &'a [Line], title: &str) -> Vec<&'a Line> {
    lines.iter().filter(|line| line["title"] == title).collect()
}

/// Every light, grid and tilt range of one measured design, the tilts under the standard only,
/// and the dark pocket on the rock grid and on the screening grid.
fn assert_every_stratum(lines: &[&Line], title: &str) {
    let set = |column: &str| {
        lines
            .iter()
            .map(|line| line[column].as_str())
            .collect::<BTreeSet<_>>()
    };
    let lights = BTreeSet::from(["standard", "sun", "tent"]);
    assert_eq!(set("precision_light"), lights, "{title}");
    let grids = BTreeSet::from(["24", "40", "48", "64"]);
    assert_eq!(set("precision_grid"), grids, "{title}");
    let ranges = BTreeSet::from(["", "30", "90"]);
    assert_eq!(set("tilt_range_deg"), ranges, "{title}");
    assert_eq!(set("figure_model"), BTreeSet::from(["2"]), "{title}");
    let tilted_elsewhere = lines
        .iter()
        .any(|line| !line["tilt_range_deg"].is_empty() && line["precision_light"] != "standard");
    assert!(!tilted_elsewhere, "{title}");
    let pockets: Vec<&str> = lines
        .iter()
        .filter(|line| line["precision_figure"] == "pattern_dark_pocket_pct")
        .map(|line| line["precision_grid"].as_str())
        .collect();
    assert_eq!(pockets, ["64", "40"], "{title}");
}

/// The colored stone has three compared lightness pairs that differ between the grids; the
/// colorless one has three that say there is none.
fn assert_lightness(colored: &[&Line], colorless: &[&Line]) {
    let lightness = |lines: &[&Line]| {
        lines
            .iter()
            .filter(|line| line["precision_figure"].ends_with("_lightness"))
            .map(|line| (*line).clone())
            .collect::<Vec<_>>()
    };
    let none = lightness(colorless);
    assert_eq!(none.len(), 3);
    for line in none {
        assert_eq!(line["precision_status"], "absent");
        assert_eq!(line["precision_value"], "");
    }
    let toned = lightness(colored);
    assert_eq!(toned.len(), 3);
    assert!(
        toned
            .iter()
            .all(|line| line["precision_status"] == "compared")
    );
    assert!(
        toned
            .iter()
            .any(|line| line["precision_value"] != line["precision_shifted_value"]),
        "the shifted grid reads other spots"
    );
}

/// The designs come in ascending id whatever the number of threads, a design without a file
/// gets one line with its reason, `--limit` takes the first ids, both tilt ranges, three lights
/// and every grid are there, the colorless stone has no lightness, and the library stays byte
/// for byte. Fails when the order follows the threads, a missing figure reads as zero, a stratum
/// is left out, the limit takes other designs or the library is written.
#[test]
fn a_run_writes_every_design_in_id_order_with_every_stratum() {
    let [ruby, diamond] = design_files("precision-order");
    let library = library(
        "precision-order.sqlite",
        &[
            ("ruby", Some(&ruby)),
            ("empty", None),
            ("diamond", Some(&diamond)),
        ],
    );
    let before = std::fs::read(&library).expect("the library");
    let out = fresh("precision-order.csv");
    let args = CalibratePrecisionArgs {
        library: library.clone(),
        out: out.clone(),
        limit: None,
    };
    let mut progress = Vec::new();
    let outcome = run_on(&args, 3, &mut progress).expect("the run");
    let progress = String::from_utf8(progress).expect("UTF-8");
    let order: Vec<&str> = progress
        .lines()
        .map(|line| line.split(' ').nth(1).expect("a count"))
        .collect();
    assert_eq!(order, ["1/3", "2/3", "3/3"]);
    assert_eq!(partials(&out), 0);
    let text = std::fs::read_to_string(&out).expect("the file");
    let lines = csv_table(&text);

    let mut titles: Vec<&str> = lines.iter().map(|line| line["title"].as_str()).collect();
    titles.dedup();
    assert_eq!(titles, ["ruby", "empty", "diamond"]);
    let empty = lines_of(&lines, "empty");
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0]["reason"], "no design file");
    assert_eq!(empty[0]["precision_status"], "not_measured");
    for column in ["stone_key", "precision_value", "precision_abs_difference"] {
        assert_eq!(empty[0][column], "", "{column}");
    }

    let ruby_lines = lines_of(&lines, "ruby");
    let diamond_lines = lines_of(&lines, "diamond");
    assert_every_stratum(&ruby_lines, "ruby");
    assert_every_stratum(&diamond_lines, "diamond");
    assert_lightness(&ruby_lines, &diamond_lines);

    let compared = lines
        .iter()
        .filter(|line| line["precision_status"] == "compared")
        .count();
    assert!(
        outcome.stderr.contains(&format!("compared {compared}")),
        "{}",
        outcome.stderr
    );
    assert!(
        outcome
            .stderr
            .contains("3 designs listed, 2 measured, 1 left out"),
        "{}",
        outcome.stderr
    );
    assert!(!outcome.stderr.contains("--limit"), "{}", outcome.stderr);

    // One thread and the first two ids: the same bytes as far as they go.
    let out_limited = fresh("precision-order-limited.csv");
    let args = CalibratePrecisionArgs {
        library: library.clone(),
        out: out_limited.clone(),
        limit: Some(2),
    };
    let outcome = run_on(&args, 1, &mut std::io::sink()).expect("the run");
    let limited = std::fs::read_to_string(&out_limited).expect("the file");
    assert!(text.starts_with(&limited), "the first ids, byte for byte");
    assert_eq!(csv_table(&limited).len(), ruby_lines.len() + 1);
    assert!(
        outcome
            .stderr
            .contains("limited by --limit 2, the library has 3 designs"),
        "{}",
        outcome.stderr
    );
    assert_eq!(std::fs::read(&library).expect("the library"), before);
}

/// A run in which nothing can be measured leaves no file, neither at the target nor beside
/// it. Fails when a file that looks like a result stays.
#[test]
fn a_run_without_a_measured_design_leaves_no_file() {
    let library = library("precision-none.sqlite", &[("empty", None)]);
    let out = fresh("precision-none.csv");
    let outcome = run_command_line(&words(&library, &out, &["--limit", "1"]));
    assert_eq!(outcome.exit, EXIT_DESIGN, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("no design file"),
        "{}",
        outcome.stderr
    );
    assert!(!out.exists());
    assert_eq!(partials(&out), 0);
}

/// A run that stops in the middle leaves nothing at the target; only a finished file takes
/// the name, and it replaces none. Fails when lines are written to the target directly.
#[test]
fn the_target_appears_only_when_the_file_is_complete() {
    let out = fresh("precision-target.csv");
    let mut stopped = Target::create(&out).expect("a partial file");
    stopped.write("half\n").expect("written");
    let partial = stopped.partial().to_path_buf();
    assert!(partial.is_file() && !out.exists());
    drop(stopped);
    assert!(!partial.exists() && !out.exists());

    let mut whole = Target::create(&out).expect("a partial file");
    whole.write("whole\n").expect("written");
    whole.finish().expect("named");
    assert_eq!(std::fs::read_to_string(&out).expect("the file"), "whole\n");
    assert_eq!(partials(&out), 0);

    std::fs::remove_file(&out).expect("removed");
    let mut late = Target::create(&out).expect("a partial file");
    late.write("late\n").expect("written");
    let partial = late.partial().to_path_buf();
    std::fs::write(&out, "another").expect("a file that appears during the run");
    let error = late.finish().expect_err("not replaced");
    assert_eq!(error.code, EXIT_IO);
    assert_eq!(std::fs::read_to_string(&out).expect("the file"), "another");
    assert_eq!(std::fs::read_to_string(&partial).expect("kept"), "late\n");
    let _ = std::fs::remove_file(&partial);
}

/// An id the library lists twice would count a design twice and is refused; else the ids
/// come ascending. Fails when a repeated id passes or the order is the library's.
#[test]
fn a_duplicate_id_is_refused() {
    assert_eq!(stable_ids(vec![3, 1, 2]).expect("distinct ids"), [1, 2, 3]);
    let error = stable_ids(vec![3, 1, 3]).expect_err("3 is listed twice");
    assert!(
        error.message.contains("entry id 3 twice"),
        "{}",
        error.message
    );
}

/// The names of the `f32` and `f64` constants a source file of the editor declares.
fn constants(file: &str) -> Vec<String> {
    let path = format!(
        "{}/../../crates/pleochroma-editor/src/{file}",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = std::fs::read_to_string(path).expect("the source");
    source
        .lines()
        .filter(|line| line.contains(": f32 = ") || line.contains(": f64 = "))
        .filter_map(|line| line.split_once("const "))
        .filter_map(|(_, rest)| rest.split_once(':'))
        .map(|(name, _)| name.to_string())
        .collect()
}

/// The backticked words of a cell.
fn ticked(cell: &str) -> Vec<&str> {
    cell.split('`').skip(1).step_by(2).collect()
}

/// Every column and figure the table of inputs names is in `precision.csv`, every column of
/// that file has a word in it, and every limit and noise band has a row. Fails when a column or
/// figure is renamed, or a constant is added without a row.
#[test]
fn the_table_of_inputs_names_what_the_files_hold() {
    let document = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/calibration-inputs.md"
    ))
    .expect("the table of inputs");
    let [ruby, _] = design_files("precision-table");
    let library = library("precision-table.sqlite", &[("ruby", Some(&ruby))]);
    let out = fresh("precision-table.csv");
    let outcome = run_command_line(&words(&library, &out, &[]));
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    let precision = csv_table(&std::fs::read_to_string(&out).expect("the file"));
    let figures: BTreeSet<&str> = precision
        .iter()
        .map(|line| line["precision_figure"].as_str())
        .collect();

    let limits = constants("figure_limits.rs");
    let bands = constants("figure_change.rs");
    assert!(!limits.is_empty() && !bands.is_empty());
    let mut named = BTreeSet::new();
    for row in document.lines().filter(|line| line.starts_with("| `")) {
        let cells: Vec<&str> = row.trim_matches('|').split('|').map(str::trim).collect();
        let constant = ticked(cells[0])[0];
        let is_limit = limits.iter().any(|limit| limit == constant);
        assert_eq!(cells.len(), if is_limit { 4 } else { 12 }, "{row}");
        named.insert(constant);
        if is_limit {
            // The table of the limits names no column.
            continue;
        }
        for column in ticked(cells[9]) {
            assert_eq!(ticked(cells[8]), ["precision.csv"], "{constant} {column}");
            assert!(precision[0].contains_key(column), "{constant} {column}");
        }
        for figure in ticked(cells[10]) {
            assert!(figures.contains(figure), "{constant} {figure}");
        }
    }
    for column in precision[0].keys() {
        assert!(
            document.contains(&format!("`{column}`")),
            "no word on the column {column} of precision.csv"
        );
    }
    for constant in limits.iter().chain(&bands) {
        assert!(named.contains(constant.as_str()), "no row for {constant}");
    }
}

/// A path that could replace a file is refused before anything runs, and a wrong `--limit`
/// is a usage error. Fails when the library or another file is written over.
#[test]
fn a_refused_path_or_word_leaves_every_file_as_it_was() {
    let library = library("precision-refused.sqlite", &[("empty", None)]);
    let before = std::fs::read(&library).expect("the library");
    let kept = testing::temp_path("precision-kept.csv");
    std::fs::write(&kept, "kept").expect("a file");
    for out in [
        kept.clone(),
        library.clone(),
        testing::temp_path("precision-refused.sqlite-wal"),
        testing::temp_path("PRECISION-REFUSED.SQLITE-journal"),
        library
            .parent()
            .expect("a folder")
            .join(".")
            .join("precision-refused.sqlite"),
        testing::temp_path("no-such-folder-precision").join("out.csv"),
    ] {
        let outcome = run_command_line(&words(&library, &out, &[]));
        assert_eq!(outcome.exit, EXIT_IO, "{}", outcome.stderr);
        assert!(outcome.stderr.contains("--out"), "{}", outcome.stderr);
    }
    // A library that is not there is not created.
    let absent = fresh("precision-absent.sqlite");
    let outcome = run_command_line(&words(&absent, &fresh("precision-absent.csv"), &[]));
    assert_eq!(outcome.exit, EXIT_IO, "{}", outcome.stderr);
    assert!(!absent.exists());
    let out = fresh("precision-words.csv");
    for more in [
        &["--limit", "0"][..],
        &["--limit", "two"][..],
        &["--limit", "1", "--limit", "2"][..],
    ] {
        let outcome = run_command_line(&words(&library, &out, more));
        assert_eq!(outcome.exit, EXIT_USAGE, "{more:?} {}", outcome.stderr);
    }
    assert!(!out.exists());
    assert_eq!(std::fs::read_to_string(&kept).expect("the file"), "kept");
    assert_eq!(std::fs::read(&library).expect("the library"), before);
}
