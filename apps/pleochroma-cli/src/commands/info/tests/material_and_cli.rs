//! The gem data block and the end-to-end `info` runs.

use super::*;

/// A design in the built-in material `name`.
fn loaded_in(name: &str) -> Loaded {
    let mut design = testing::template();
    design.material = crate::materials::named_selection(&design.material, name);
    Loaded::in_memory(design, "round.psdd")
}

/// The text report shows the gem data block under the Material line.
#[test]
fn the_text_report_shows_the_gem_data_under_the_material_line() {
    let report = text_report(&loaded_in("Topaz"), &Catalogue::default());
    let lines: Vec<&str> = report.lines().collect();
    let material = lines
        .iter()
        .position(|line| line.starts_with("Material:"))
        .expect("a Material line");
    assert!(lines[material].contains("Topaz (n 1.6"), "{report}");
    let gem = lines[material + 1];
    assert!(gem.starts_with("  Gem data:  Mohs 8"), "{report}");
    assert!(gem.contains("toughness poor"), "{report}");
    assert!(gem.contains("cleavage perfect basal {001}"), "{report}");
    assert!(gem.contains("fracture subconchoidal to uneven"), "{report}");
    assert!(
        lines[material + 2].starts_with("  SG:        3."),
        "{report}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("  Care:      ") && line.contains("cleavage")),
        "{report}"
    );
    let sources = lines
        .iter()
        .find(|line| line.starts_with("  Sources:   "))
        .expect("a Sources line");
    assert!(sources.contains("GIA, Topaz care guide"), "{report}");
    assert!(
        sources.contains("Handbook of Mineralogy, Topaz"),
        "{report}"
    );
    // The block sits between the Material line and the rest of the header.
    assert!(
        lines
            .iter()
            .position(|line| line.starts_with("Tiers:"))
            .is_some_and(|tiers| tiers > material + 3),
        "{report}"
    );
    assert!(report.lines().all(|line| line == line.trim_end()));
}

#[test]
fn a_material_with_a_derived_figure_or_no_grade_says_so() {
    let report = text_report(&loaded_in("Morganite"), &Catalogue::default());
    assert!(report.contains("  Note:      Derived: "), "{report}");
    let glass = text_report(&loaded_in("Glass (N-BK7)"), &Catalogue::default());
    assert!(glass.contains("toughness not graded"), "{glass}");
}

/// A design that names no material has no gem data block.
#[test]
fn a_design_with_no_material_has_no_gem_data() {
    let mut design = testing::template();
    design.material = pleochroma_cut_core::MaterialSelection::none();
    let loaded = Loaded::in_memory(design, "round.psdd");
    let report = text_report(&loaded, &Catalogue::default());
    assert!(!report.contains("Gem data:"), "{report}");
    let value: Value =
        serde_json::from_str(&json_report(&loaded, &Catalogue::default())).expect("valid JSON");
    assert!(value["material"]["gem_data"].is_null());
}

/// The JSON report holds `gem_data`, with the sources and their addresses.
#[test]
fn the_json_report_holds_the_gem_data_with_sources_and_addresses() {
    let loaded = loaded_in("Topaz");
    let value: Value =
        serde_json::from_str(&json_report(&loaded, &Catalogue::default())).expect("valid JSON");
    let gem = &value["material"]["gem_data"];
    assert_eq!(gem["built_in"], true);
    assert_eq!(gem["origin"], "natural");
    assert!(
        gem["hardness"]
            .as_str()
            .is_some_and(|text| text.starts_with('8')),
        "{gem}"
    );
    assert_eq!(gem["hardness_range"][0], 8.0);
    assert!(gem["toughness"].is_string(), "{gem}");
    assert_eq!(gem["cleavage"], "Perfect basal {001}");
    assert!(gem["fracture"].is_string(), "{gem}");
    assert!(
        gem["care"].as_array().is_some_and(|care| !care.is_empty()),
        "{gem}"
    );
    assert!(gem["specific_gravity"]["representative"].as_f64().is_some());
    assert_eq!(gem["specific_gravity"]["basis"], "cited");
    let links = gem["source_links"].as_array().expect("source links");
    assert!(!links.is_empty(), "{gem}");
    assert!(
        links.iter().any(
            |link| link["url"] == "https://www.gia.edu/topaz-care-cleaning"
                && link["citation"] == "GIA, Topaz care guide"
        ),
        "{links:?}"
    );
}

#[test]
fn the_gem_data_of_the_templates_material_is_diamonds() {
    let loaded = template_loaded();
    let value: Value =
        serde_json::from_str(&json_report(&loaded, &Catalogue::default())).expect("valid JSON");
    let gem = &value["material"]["gem_data"];
    assert!(
        gem["hardness"]
            .as_str()
            .is_some_and(|text| text.starts_with("10")),
        "{gem}"
    );
    assert_eq!(gem["specific_gravity"]["representative"], 3.52);
    let report = text_report(&loaded, &Catalogue::default());
    assert!(report.contains("  Gem data:  Mohs 10"), "{report}");
    assert!(
        report.contains("  SG:        3.52 (3.50\u{2013}3.53)"),
        "{report}"
    );
}

#[test]
fn a_design_specific_gravity_replaces_the_tables_in_the_block() {
    let mut design = testing::template();
    design.material.specific_gravity_override = Some(3.6);
    let loaded = Loaded::in_memory(design, "round.psdd");
    let report = text_report(&loaded, &Catalogue::default());
    assert!(
        report.contains("  SG:        3.60 (set in the design)"),
        "{report}"
    );
}

#[test]
fn a_design_with_no_material_says_where_its_index_comes_from() {
    let mut design = testing::template();
    design.material = pleochroma_cut_core::MaterialSelection::none();
    let line = material_text(&design, &Catalogue::default());
    assert_eq!(
        line,
        format!(
            "none set (refractive index {} recorded in the design)",
            fixed(design.meta.refractive_index, INDEX_DECIMALS)
        )
    );
}

#[test]
fn a_missing_custom_material_is_reported_not_fatal() {
    let mut design = testing::template();
    design.material.name = Some("Vanished Custom".to_string());
    let line = material_text(&design, &Catalogue::default());
    assert!(line.contains("not found"), "{line}");
    let value = material_json(&design, &Catalogue::default());
    assert_eq!(value["resolved"], false);
}

#[test]
fn end_to_end_info_prints_text_and_json_and_can_write_a_file() {
    let path = testing::write_design("info-e2e.psdd", &testing::template());
    let text = testing::run(&["info", &path]);
    assert_eq!(text.exit, 0, "{}", text.stderr);
    assert!(text.stdout.contains("Tiers:"), "{}", text.stdout);

    let json = testing::run(&["info", &path, "--json"]);
    assert_eq!(json.exit, 0, "{}", json.stderr);
    let value: Value = serde_json::from_str(&json.stdout).expect("valid JSON");
    assert_eq!(value["format"], ".psdd");

    let target = testing::temp_path("info-e2e-report.txt");
    let target = target.to_string_lossy().into_owned();
    let written = testing::run(&["info", &path, "--out", &target]);
    assert_eq!(written.exit, 0);
    assert_eq!(written.stdout, "");
    assert_eq!(
        testing::file_text(&written, &target),
        Some(text.stdout.as_str())
    );
}

#[test]
fn end_to_end_info_on_a_missing_file_is_an_io_error() {
    let missing = testing::temp_path("info-missing.psdd");
    let outcome = testing::run(&["info", &missing.to_string_lossy()]);
    assert_eq!(outcome.exit, crate::outcome::EXIT_IO);
    assert!(
        outcome.stderr.starts_with("error: cannot read"),
        "{}",
        outcome.stderr
    );
}
