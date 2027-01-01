use crate::{outcome::EXIT_USAGE, testing};
use serde_json::Value;
use std::collections::BTreeMap;

/// The manual's appendix whose two material tables the command prints.
const APPENDIX: &str =
    include_str!("../../../../pleochroma-cut/docs/manual/appendix-c-render-materials.md");

/// What a cell of the manual may add to the program's value, besides a remark in brackets.
const REMARKS: [&str; 3] = [", derived", ", rarely seen", ", 2V 27\u{b0}"];

/// The cells of one line of a table.
fn cells(line: &str) -> Vec<String> {
    let inner = line.strip_prefix('|').unwrap_or(line);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner
        .split(" | ")
        .map(|cell| cell.trim().to_owned())
        .collect()
}

/// The rows of the first table behind the line `heading` (empty: from the start), without the
/// header and the line of dashes.
fn table_after(text: &str, heading: &str) -> Vec<Vec<String>> {
    let mut lines = text.lines();
    if !heading.is_empty() {
        let _ = lines.find(|line| *line == heading);
    }
    let rows: Vec<Vec<String>> = lines
        .skip_while(|line| !line.starts_with('|'))
        .take_while(|line| line.starts_with('|'))
        .skip(2)
        .map(cells)
        .collect();
    assert_ne!(
        rows,
        [] as [Vec<String>; 0],
        "no table under heading {heading:?}"
    );
    rows
}

/// The rows by their first cell without a final `*`.
fn keyed(rows: Vec<Vec<String>>) -> BTreeMap<String, Vec<String>> {
    let mut by_name = BTreeMap::new();
    for row in rows {
        let first = row[0].as_str();
        let name = first.strip_suffix('*').unwrap_or(first).to_owned();
        assert!(
            by_name.insert(name.clone(), row).is_none(),
            "{name:?} comes twice"
        );
    }
    by_name
}

/// Whether the manual's cell is the printed value, alone or with a known remark.
fn agrees(manual: &str, printed: &str) -> bool {
    manual.strip_prefix(printed).is_some_and(|rest| {
        rest.is_empty()
            || REMARKS.contains(&rest)
            || (rest.starts_with(" (") && rest.ends_with(')'))
    })
}

/// The cells behind the name, one for each of `columns`, in which the manual differs.
fn differences(
    manual: &BTreeMap<String, Vec<String>>,
    printed: &BTreeMap<String, Vec<String>>,
    columns: &[&str],
) -> Vec<String> {
    let mut found = Vec::new();
    for (name, row) in printed {
        for (at, column) in (1..).zip(columns) {
            let agreed = manual
                .get(name)
                .and_then(|cells| cells.get(at))
                .is_some_and(|cell| agrees(cell, &row[at]));
            if !agreed {
                found.push(format!("{name}, {column}: | {} |", row.join(" | ")));
            }
        }
    }
    found
}

/// The table that `--markdown` prints, by material.
fn printed_table(args: &[&str]) -> BTreeMap<String, Vec<String>> {
    let mut line = vec!["materials", "--markdown"];
    line.extend_from_slice(args);
    keyed(table_after(&testing::run(&line).stdout, ""))
}

#[test]
fn appendix_c_prints_the_optics_of_the_program() {
    let printed = printed_table(&["optics"]);
    let manual = keyed(table_after(APPENDIX, "## Optics and Color"));
    assert_eq!(printed.len(), 40);
    assert_eq!(
        manual.keys().collect::<Vec<_>>(),
        printed.keys().collect::<Vec<_>>()
    );
    for (name, row) in &manual {
        assert_eq!(row.len(), 7, "{name}: {row:?}");
        assert_ne!(row[6], "", "{name}: no color");
    }
    let columns = [
        "Optical character",
        "n_D",
        "Birefringence",
        "Dispersion",
        "Abbe V_d",
    ];
    assert_eq!(
        differences(&manual, &printed, &columns),
        [] as [String; 0]
    );
    assert_eq!(printed["Peridot"][5], "57.8");
    assert_eq!(printed["Benitoite"][5], "33.2");
    assert_eq!(printed["Diamond"][4], "0.0444");
}

#[test]
fn appendix_c_prints_the_gem_data_of_the_program() {
    let printed = printed_table(&["gem-data"]);
    let manual = keyed(table_after(APPENDIX, "## Gem Data"));
    assert_eq!(printed.len(), 40);
    assert_eq!(
        manual.keys().collect::<Vec<_>>(),
        printed.keys().collect::<Vec<_>>()
    );
    let columns = [
        "Mohs",
        "Toughness",
        "Cleavage",
        "Parting",
        "Fracture",
        "SG (range)",
    ];
    assert_eq!(
        differences(&manual, &printed, &columns),
        [] as [String; 0]
    );
    assert_eq!(printed["Almandine Garnet"][6], "4.19 (3.95\u{2013}4.31)");
    assert_eq!(printed["Moonstone"][3], "Perfect {001}, {010}");
}

#[test]
fn a_table_cell_agrees_only_with_its_value_and_a_known_remark() {
    struct Case {
        manual: &'static str,
        printed: &'static str,
        agreed: bool,
    }
    let case = |manual, printed, agreed| Case {
        manual,
        printed,
        agreed,
    };
    for Case {
        manual,
        printed,
        agreed,
    } in [
        case("57.8", "57.8", true),
        case("1.669 (n\u{3b2}, model value)", "1.669", true),
        case(
            "2.86 (2.80\u{2013}2.91), derived",
            "2.86 (2.80\u{2013}2.91)",
            true,
        ),
        case("{110}, rarely seen", "{110}", true),
        case("Biaxial (+), 2V 27\u{b0}", "Biaxial (+)", true),
        case("0.0444", "0.044", false),
        case("Perfect {001}, good {010}", "Perfect {001}", false),
        case("1.669 (n\u{3b2}", "1.669", false),
        case("56.5", "57.8", false),
        case("", "57.8", false),
    ] {
        assert_eq!(agrees(manual, printed), agreed, "{manual:?}, {printed:?}");
    }

    let rows = table_after("x\n| A | B |\n|---|---|\n| a* | 1 |\n\ny", "x");
    assert_eq!(rows, [["a*", "1"]]);
    assert_eq!(keyed(rows).keys().collect::<Vec<_>>(), ["a"]);

    let message = |panicked: Box<dyn std::any::Any + Send>| {
        panicked.downcast_ref::<String>().cloned().unwrap_or_default()
    };
    let missing = std::panic::catch_unwind(|| table_after("x", "z"))
        .err()
        .map(message);
    assert!(
        missing.as_ref().is_some_and(|text| text.contains("\"z\"")),
        "{missing:?}"
    );
    let twice = std::panic::catch_unwind(|| {
        keyed(vec![vec!["a".to_owned()], vec!["a*".to_owned()]])
    })
    .err()
    .map(message);
    assert!(
        twice.as_ref().is_some_and(|text| text.contains("\"a\"")),
        "{twice:?}"
    );
}

#[test]
fn the_optics_table_has_four_places_in_both_scales() {
    assert_eq!(printed_table(&["optics"])["Diamond"][4], "0.0444");
    let fc = testing::run(&[
        "materials",
        "--markdown",
        "optics",
        "--dispersion",
        "fc",
    ]);
    let heading = fc.stdout.lines().next().expect("a header");
    assert!(heading.contains("Dispersion (F\u{2013}C)"), "{heading}");
    assert_eq!(
        keyed(table_after(&fc.stdout, ""))["Diamond"][4],
        "0.0256"
    );
    let plain = testing::run(&["materials"]);
    let diamond = plain
        .stdout
        .lines()
        .find(|line| line.starts_with("Diamond"))
        .expect("a Diamond line");
    assert!(diamond.contains(" 0.044"), "{diamond}");
    assert!(!diamond.contains("0.0444"), "{diamond}");
}

/// The two ends of a published figure: "0.044" or "0.058\u{2013}0.066".
fn published(cell: &str) -> (f64, f64) {
    let mut ends = cell
        .split('\u{2013}')
        .map(|figure| figure.parse::<f64>().expect("a figure"));
    let low = ends.next().expect("a figure");
    (low, ends.next().unwrap_or(low))
}

#[test]
fn the_published_dispersions_stand_beside_the_models() {
    let start = APPENDIX
        .find("**Published dispersion values.**")
        .expect("the paragraph");
    let from = &APPENDIX[start..];
    let section = from.split_once("\n## ").map_or(from, |(section, _)| section);
    let rows = table_after(section, "");
    let optics = printed_table(&["optics"]);

    let materials: Vec<&str> = rows.iter().map(|row| row[0].as_str()).collect();
    assert_eq!(
        materials,
        [
            "Diamond",
            "Synthetic moissanite",
            "Synthetic rutile",
            "Synthetic corundum",
            "Synthetic spinel",
            "YAG",
            "GGG",
            "Cubic zirconia",
        ]
    );
    let models: Vec<&str> = rows.iter().map(|row| row[3].as_str()).collect();
    assert_eq!(
        models,
        [
            "0.0444", "0.1117", "0.3123", "0.0181", "0.0202", "0.0272", "0.0445", "0.0604"
        ]
    );
    let mut far = Vec::new();
    for row in &rows {
        let entry = row[2].as_str();
        assert_eq!(row[3], optics[entry][4], "{entry}");
        let value: f64 = optics[entry][4].parse().expect("a dispersion");
        let (low, high) = published(&row[1]);
        if (low - value).max(value - high).max(0.0) > 0.001 {
            far.push(entry);
        }
    }
    assert_eq!(far, ["Synthetic Moissanite", "Rutile"]);
    assert!(section.contains("Six of the entries agree"), "{section}");
    assert!(!section.contains("three of the synthetics"), "{section}");
}

/// The data lines of the text table: header and rule skipped, the footer dropped.
fn table_rows(text: &str) -> Vec<&str> {
    text.lines()
        .skip(2)
        .take_while(|line| !line.is_empty())
        .collect()
}

#[test]
fn the_table_lists_the_forty_built_ins_with_a_header_and_a_footer() {
    let outcome = testing::run(&["materials"]);
    assert_eq!(outcome.exit, 0, "{}", outcome.stderr);
    let rows = table_rows(&outcome.stdout);
    assert_eq!(rows.len(), 40, "{}", outcome.stdout);
    let header = outcome.stdout.lines().next().expect("a header");
    for word in [
        "Material",
        "RI",
        "Biref.",
        "Disp. (B\u{2013}G)",
        "SG",
        "Hardness",
    ] {
        assert!(header.contains(word), "{header}");
    }
    assert!(
        outcome.stdout.contains("40 materials."),
        "{}",
        outcome.stdout
    );
    assert!(outcome.stdout.lines().all(|line| line == line.trim_end()));
}

/// Sorting by hardness, hardest first, starts with Diamond.
#[test]
fn sorting_by_hardness_descending_starts_with_diamond() {
    let outcome = testing::run(&["materials", "--sort", "hardness", "--desc"]);
    assert_eq!(outcome.exit, 0, "{}", outcome.stderr);
    let rows = table_rows(&outcome.stdout);
    assert!(rows[0].starts_with("Diamond"), "{}", outcome.stdout);
    assert!(!rows[rows.len() - 1].starts_with("Diamond"));
}

#[test]
fn the_dispersion_option_switches_the_column_heading() {
    let bg = testing::run(&["materials", "--dispersion", "bg"]);
    let fc = testing::run(&["materials", "--dispersion", "fc"]);
    let heading = |text: &str| text.lines().next().expect("a header").to_string();
    assert!(heading(&bg.stdout).contains("B\u{2013}G"));
    assert!(heading(&fc.stdout).contains("F\u{2013}C"));
    assert_ne!(bg.stdout, fc.stdout);
}

#[test]
fn the_filter_keeps_only_the_glasses_and_the_glass_ceramic() {
    let outcome = testing::run(&["materials", "--filter", "glass", "--csv"]);
    assert_eq!(outcome.exit, 0, "{}", outcome.stderr);
    let lines: Vec<&str> = outcome.stdout.lines().collect();
    assert_eq!(lines.len(), 4, "{}", outcome.stdout);
    assert!(lines[1].starts_with("Glass ("), "{}", lines[1]);
    assert!(lines[3].starts_with("Nanosital,glass,"), "{}", lines[3]);
    let custom = testing::run(&["materials", "--filter", "custom"]);
    assert!(custom.stdout.contains("0 materials."), "{}", custom.stdout);
}

#[test]
fn the_csv_has_a_header_and_a_line_for_every_material() {
    let outcome = testing::run(&["materials", "--csv"]);
    assert_eq!(outcome.exit, 0, "{}", outcome.stderr);
    let lines: Vec<&str> = outcome.stdout.lines().collect();
    assert_eq!(lines.len(), 41, "{}", outcome.stdout);
    assert!(lines[0].starts_with("name,origin,species,"), "{}", lines[0]);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("Topaz,natural,Topaz,")),
        "{}",
        outcome.stdout
    );
}

#[test]
fn the_json_table_carries_full_citations_and_addresses() {
    let outcome = testing::run(&["materials", "--json"]);
    assert_eq!(outcome.exit, 0, "{}", outcome.stderr);
    let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
    assert_eq!(value["count"], 40);
    let materials = value["materials"].as_array().expect("a list");
    assert_eq!(materials.len(), 40);
    for material in materials {
        let links = material["gem_data"]["source_links"]
            .as_array()
            .expect("source links");
        assert!(!links.is_empty(), "{}", material["name"]);
        for link in links {
            assert!(
                link["citation"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty()),
                "{link}"
            );
            if let Some(url) = link["url"].as_str() {
                assert!(url.starts_with("http"), "{url}");
            }
        }
    }
    let topaz = materials
        .iter()
        .find(|material| material["name"] == "Topaz")
        .expect("Topaz");
    let urls: Vec<&str> = topaz["gem_data"]["source_links"]
        .as_array()
        .expect("links")
        .iter()
        .filter_map(|link| link["url"].as_str())
        .collect();
    assert!(
        urls.contains(&"https://www.gia.edu/topaz-care-cleaning"),
        "{urls:?}"
    );
    assert_eq!(topaz["origin"], "natural");
    assert!(topaz["optics"]["dispersion_bg"].as_f64().is_some());
}

#[test]
fn the_markdown_tables_are_tables() {
    for (table, header) in [
        ("optics", "| Material | Optical character | n_D |"),
        ("gem-data", "| Material | Mohs | Toughness | Cleavage |"),
        ("built-in", "| Material | n_D | Birefringence"),
    ] {
        let outcome = testing::run(&["materials", "--markdown", table]);
        assert_eq!(outcome.exit, 0, "{}", outcome.stderr);
        let lines: Vec<&str> = outcome.stdout.lines().collect();
        // Header, separator and one row per built-in material.
        assert_eq!(lines.len(), 42, "{table}: {}", outcome.stdout);
        assert!(lines[0].starts_with(header), "{}", lines[0]);
        assert!(lines[1].starts_with("|---|"), "{}", lines[1]);
        let columns = lines[0].matches(" | ").count();
        assert!(
            lines[2..]
                .iter()
                .all(|line| line.matches(" | ").count() == columns),
            "{table}"
        );
    }
    let gem = testing::run(&["materials", "--markdown", "gem-data"]);
    let topaz = gem
        .stdout
        .lines()
        .find(|line| line.starts_with("| Topaz |"))
        .expect("a Topaz row");
    assert!(topaz.contains("| 8 |"), "{topaz}");
    assert!(topaz.contains("Perfect basal {001}"), "{topaz}");
}

#[test]
fn the_sources_table_gives_every_address_and_the_notes() {
    let outcome = testing::run(&["materials", "--markdown", "sources"]);
    assert_eq!(outcome.exit, 0, "{}", outcome.stderr);
    assert!(outcome.stdout.starts_with("| Source | Address |"));
    assert!(
        outcome
            .stdout
            .contains("https://www.gia.edu/topaz-care-cleaning"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("Notes where sources differ"),
        "{}",
        outcome.stdout
    );
}

/// The details of Topaz with its bands.
#[test]
fn one_material_with_its_bands_lists_them() {
    let outcome = testing::run(&["materials", "Topaz", "--bands"]);
    assert_eq!(outcome.exit, 0, "{}", outcome.stderr);
    let text = &outcome.stdout;
    assert!(text.starts_with("Topaz\n"), "{text}");
    for heading in [
        "Optics",
        "Colors (7 mm stone, face up)",
        "Color variants",
        "Absorption bands",
        "Durability and weight",
    ] {
        assert!(text.contains(heading), "{heading} in {text}");
    }
    let bands = text
        .split("Absorption bands")
        .nth(1)
        .and_then(|rest| rest.split("Durability").next())
        .expect("the band section");
    assert!(bands.contains(" nm  "), "{bands}");
    assert!(bands.contains("peak"), "{bands}");
    assert!(text.contains("Dispersion (B\u{2013}G)"), "{text}");
    assert!(text.contains("Gem data:"), "{text}");
    // Without --bands the section is not printed.
    let plain = testing::run(&["materials", "Topaz"]);
    assert!(!plain.stdout.contains("Absorption bands"));
}

#[test]
fn every_built_in_describes_itself_in_text_and_json() {
    let names = testing::run(&["materials", "--csv"]);
    for line in names.stdout.lines().skip(1) {
        let name = line.split(',').next().expect("a name");
        let text = testing::run(&["materials", name, "--bands"]);
        assert_eq!(text.exit, 0, "{name}: {}", text.stderr);
        let json = testing::run(&["materials", name, "--json"]);
        assert_eq!(json.exit, 0, "{name}: {}", json.stderr);
        let value: Value = serde_json::from_str(&json.stdout).expect("valid JSON");
        assert_eq!(value["name"], name);
        let lower = text.stdout.to_ascii_lowercase();
        for word in ["fluoresc", "ultraviolet", "phosphoresc"] {
            assert!(!lower.contains(word), "{name}: {word}");
        }
    }
}

#[test]
fn a_name_is_matched_in_any_letter_case_and_an_unknown_one_lists_the_choices() {
    let outcome = testing::run(&["materials", "cubic", "zirconia"]);
    assert_eq!(outcome.exit, 0, "{}", outcome.stderr);
    assert!(outcome.stdout.starts_with("Cubic Zirconia\n"));
    let unknown = testing::run(&["materials", "Unobtainium"]);
    assert_eq!(unknown.exit, EXIT_USAGE);
    assert!(unknown.stderr.contains("Diamond"), "{}", unknown.stderr);
}

#[test]
fn the_curves_file_has_a_column_per_direction() {
    let path = testing::temp_path("sapphire-curves.csv");
    let path = path.to_string_lossy().into_owned();
    let outcome = testing::run(&["materials", "Sapphire", "--curves", &path]);
    assert_eq!(outcome.exit, 0, "{}", outcome.stderr);
    let curves = testing::file_text(&outcome, &path).expect("the curves file");
    let lines: Vec<&str> = curves.lines().collect();
    assert_eq!(lines[0], "wavelength_nm,n_omega,n_epsilon");
    assert_eq!(lines.len(), 1 + 75);
    assert!(lines[1].starts_with("380,"), "{}", lines[1]);
    assert!(lines[75].starts_with("750,"), "{}", lines[75]);
    let index = |line: &str| -> f64 {
        line.split(',')
            .nth(1)
            .expect("an index")
            .parse()
            .expect("a number")
    };
    // The index falls with wavelength.
    assert!(index(lines[1]) > index(lines[75]));

    let diamond = testing::temp_path("diamond-curves.csv");
    let diamond = diamond.to_string_lossy().into_owned();
    let outcome = testing::run(&["materials", "Diamond", "--curves", &diamond]);
    let curves = testing::file_text(&outcome, &diamond).expect("the curves file");
    assert_eq!(curves.lines().next(), Some("wavelength_nm,n"));
}

#[test]
fn the_report_can_be_written_to_a_file() {
    let target = testing::temp_path("materials-table.txt");
    let target = target.to_string_lossy().into_owned();
    let written = testing::run(&["materials", "--out", &target]);
    assert_eq!(written.exit, 0, "{}", written.stderr);
    assert_eq!(written.stdout, "");
    let printed = testing::run(&["materials"]);
    assert_eq!(
        testing::file_text(&written, &target),
        Some(printed.stdout.as_str())
    );
}

#[test]
fn the_output_is_the_same_every_time() {
    for line in [
        &["materials"][..],
        &["materials", "--json"],
        &["materials", "Peridot", "--bands"],
    ] {
        assert_eq!(testing::run(line).stdout, testing::run(line).stdout);
    }
}
