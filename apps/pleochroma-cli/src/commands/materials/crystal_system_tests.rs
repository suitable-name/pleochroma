//! Library crystal systems in the CLI table, search keys and material details.

use super::{all_rows, run_with_catalogue};
use crate::{
    args::{Command, parse},
    materials::Catalogue,
};
use pleochroma::optics::materials::CrystalSystem;
use pleochroma_editor::material_reference::{Filter, ReferenceRow, filter_rows};
use pleochroma_vault::model::material::CustomMaterialRow;
use serde_json::Value;

fn row(name: &str, system: Option<&str>, birefringence: f32) -> CustomMaterialRow {
    CustomMaterialRow {
        name: name.to_string(),
        refractive_index: 1.75,
        dispersion: 0.02,
        birefringence,
        absorption_rgb: [0.0, 0.0, 0.0],
        crystal_system: system.map(str::to_owned),
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: Some(3.9),
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    }
}

fn catalogue() -> Catalogue {
    let rows = [
        row("Lab A", Some("Orthorhombic"), 0.01),
        row("Lab B", None, 0.01),
        row("Lab C", Some("Unknown"), 0.0),
    ];
    Catalogue::from_rows(&rows, None).expect("library rows")
}

fn report(catalogue: &Catalogue, options: &[&str]) -> String {
    let mut words = vec!["materials".to_owned()];
    words.extend(options.iter().copied().map(str::to_owned));
    let Command::Materials(args) = parse(&words).expect("valid command") else {
        panic!("expected materials");
    };
    run_with_catalogue(&args, catalogue).expect("report").stdout
}

#[test]
fn the_tables_use_recorded_systems_even_without_gem_json() {
    let catalogue = catalogue();
    let text = report(&catalogue, &[]);
    let csv = report(&catalogue, &["--csv"]);
    let json: Value = serde_json::from_str(&report(&catalogue, &["--json"])).expect("table");
    let rows = json["materials"].as_array().expect("materials");
    for (name, system) in [
        ("Lab A", "Orthorhombic"),
        ("Lab B", "Not recorded"),
        ("Lab C", "Not recorded"),
        ("Diamond", "Cubic"),
    ] {
        let line = text
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .expect("text row");
        assert!(line.trim_start().starts_with(system), "{name}{line}");
        let csv_row = csv
            .lines()
            .find(|line| line.split(',').next() == Some(name))
            .expect("CSV row");
        assert_eq!(csv_row.split(',').nth(3), Some(system), "{name}");
        let row = rows
            .iter()
            .find(|row| row["name"] == name)
            .expect("JSON row");
        assert_eq!(row["crystal_system"], system, "{name}");
    }
}

#[test]
fn the_detail_header_and_optics_use_the_recorded_system() {
    let catalogue = catalogue();
    for (name, system, source) in [
        ("lab a", "Orthorhombic", "custom"),
        ("Lab B", "Not recorded", "custom"),
        ("Lab C", "Not recorded", "custom"),
        ("Diamond", "Cubic", "built-in"),
    ] {
        let text = report(&catalogue, &[name]);
        let family = text.lines().nth(1).expect("family");
        assert!(family.contains(&format!("{system} · ")), "{family}");
        assert!(family.ends_with(source), "{family}");
        let optics = text
            .lines()
            .find_map(|line| line.trim_start().strip_prefix("Crystal system:"))
            .expect("system in Optics");
        assert_eq!(optics.trim(), system, "{name}");

        let json = report(&catalogue, &[name, "--json"]);
        let detail: Value = serde_json::from_str(&json).expect("detail");
        assert_eq!(detail["family"], family);
        let entries = detail["optics"].as_array().expect("optics");
        let entry = entries
            .iter()
            .find(|entry| entry["label"] == "Crystal system")
            .expect("system in JSON");
        assert_eq!(entry["value"], system, "{name}");
    }
}

#[test]
fn search_and_sort_use_recorded_systems_while_rendering_keeps_its_defaults() {
    let catalogue = catalogue();
    let rows = all_rows(&catalogue);
    let matches = filter_rows(&rows, Filter::Custom, "orthorhombic");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].name, "Lab A");
    assert_eq!(filter_rows(&rows, Filter::Custom, "not recorded").len(), 2);
    for (name, fallback, query) in [
        ("Lab B", CrystalSystem::Trigonal, "trigonal"),
        ("Lab C", CrystalSystem::Cubic, "cubic"),
    ] {
        let gem = catalogue.lookup_exact(name).expect("custom material");
        assert_eq!(gem.crystal_system, fallback);
        assert_eq!(
            filter_rows(&rows, Filter::Custom, query),
            [] as [&ReferenceRow; 0]
        );
    }
    let csv = report(
        &catalogue,
        &["--filter", "custom", "--sort", "system", "--csv"],
    );
    let names: Vec<_> = csv
        .lines()
        .skip(1)
        .filter_map(|line| line.split(',').next())
        .collect();
    assert_eq!(names, ["Lab B", "Lab C", "Lab A"]);
}
