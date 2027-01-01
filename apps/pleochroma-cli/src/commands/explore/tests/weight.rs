//! The carat weights `explore` prints, through the command line: those of the material the report
//! names, a custom one of the file or the library included.
//!
//! The expected weights are `volume in mm3 * specific gravity / 200`.

use super::args_from;
use crate::{
    commands::explore::execute,
    load::{Loaded, from_bytes},
    materials::Catalogue,
    outcome::{EXIT_OK, Outcome},
    testing,
};
use pleochroma_cut_core::{Design, MaterialSelection};
use pleochroma_vault::model::material::CustomMaterialRow;
use serde_json::Value;

const CUSTOM: &str = "Test Garnet";

/// A library with the one material [`CUSTOM`] recording `specific_gravity`.
fn library(specific_gravity: Option<f32>) -> Catalogue {
    let row = CustomMaterialRow {
        name: CUSTOM.to_string(),
        refractive_index: 1.768,
        dispersion: 0.018,
        birefringence: 0.0,
        absorption_rgb: [0.0, 0.0, 0.0],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    };
    Catalogue::from_rows(&[row], None).expect("a row without a recipe snapshots")
}

/// The Pentalume whose tiers float, 10 mm wide, in the material `name`.
fn stone(name: &str) -> Design {
    let mut design = testing::asc("pentalume.asc", testing::PENTALUME_ASC).design;
    design.girdle_diameter_mm = Some(10.0);
    design.material = MaterialSelection {
        name: Some(name.to_string()),
        ..MaterialSelection::none()
    };
    design
}

/// The volume of `design` in mm3.
fn volume(design: &Design) -> f64 {
    let solved = design.solve().expect("the stone solves");
    design
        .yield_report(&solved)
        .finished_volume_mm3
        .expect("a sized closed stone has a volume")
}

/// Writes `design` with the snapshot `catalogue` holds of its material, and runs `explore` on it
/// with no library of its own and the words `extra`, asking for the path designs.
fn explore(file: &str, design: &Design, catalogue: &Catalogue, extra: &[&str]) -> Outcome {
    let text = Loaded::in_memory(design.clone(), file)
        .design_text(design, catalogue)
        .expect("the stone can be written");
    let input = testing::temp_path(file);
    std::fs::write(&input, text).expect("the fixture folder is writable");
    let input = input.to_string_lossy().into_owned();
    let folder = testing::temp_path(&format!("{file}-paths"));
    std::fs::create_dir_all(&folder).expect("the fixture folder is writable");
    let folder = folder.to_string_lossy().into_owned();
    let mut words = vec![
        "explore",
        &input,
        "--budget",
        "quick",
        "--paths",
        "3",
        "--seed",
        "1",
        "--json",
        "--quiet",
        "--write-designs",
        &folder,
    ];
    words.extend(extra);
    let outcome = testing::run(&words);
    assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
    outcome
}

/// The report prints a weight to three decimals.
fn assert_weight(figures: &Value, expected: f64) {
    let weight = figures["carat_weight"]
        .as_f64()
        .unwrap_or_else(|| panic!("no weight in {figures}"));
    assert!((weight - expected).abs() <= 0.001, "{weight} {expected}");
}

/// Fails while `explore` knows only the built-in specific gravities (the weights of the
/// base and of every path are null).
#[test]
fn explore_weighs_the_design_and_its_paths_with_the_files_own_gravity() {
    let design = stone(CUSTOM);
    let outcome = explore("weight-custom.psdd", &design, &library(Some(3.9)), &[]);
    let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
    assert_weight(&value["base"]["figures"], volume(&design) * 3.9 / 200.0);
    let paths = value["paths"].as_array().expect("paths");
    assert!(!paths.is_empty(), "{}", outcome.stdout);
    assert_eq!(paths.len(), outcome.files.len());
    for (path, file) in paths.iter().zip(&outcome.files) {
        let written = from_bytes("path.psdd", file.text.as_bytes()).expect("a design file");
        assert_weight(&path["figures"], volume(&written.design) * 3.9 / 200.0);
    }
}

/// DT9 control: a custom material that records no gravity has no weight, and a built-in one
/// keeps its own (diamond, 3.52).
#[test]
fn explore_weighs_no_stone_without_a_gravity_and_a_built_in_one_with_its_own() {
    let base_figures = |outcome: &Outcome| -> Value {
        let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
        value["base"]["figures"].clone()
    };
    let unrecorded = stone(CUSTOM);
    let outcome = explore(
        "weight-none.psdd",
        &unrecorded,
        &library(None),
        &["--moves", "culet"],
    );
    assert!(base_figures(&outcome)["carat_weight"].is_null());

    let diamond = stone("Diamond");
    let outcome = explore(
        "weight-diamond.psdd",
        &diamond,
        &Catalogue::default(),
        &["--moves", "culet"],
    );
    assert_weight(&base_figures(&outcome), volume(&diamond) * 3.52 / 200.0);
}

/// Fails while `explore --material` rates in the named material and weighs the design's own
/// (quartz, 2.65, in place of sapphire, 4.00). The written designs keep the design's material.
#[test]
fn explore_weighs_in_the_material_it_rates_in() {
    let design = stone("Quartz");
    let outcome = explore(
        "weight-as-sapphire.psdd",
        &design,
        &Catalogue::default(),
        &["--material", "Sapphire"],
    );
    let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
    assert_eq!(value["material"], "Sapphire");
    assert_weight(&value["base"]["figures"], volume(&design) * 4.00 / 200.0);
    let paths = value["paths"].as_array().expect("paths");
    assert!(!paths.is_empty(), "{}", outcome.stdout);
    assert_eq!(paths.len(), outcome.files.len());
    for (path, file) in paths.iter().zip(&outcome.files) {
        let written = from_bytes("path.psdd", file.text.as_bytes()).expect("a design file");
        assert_eq!(written.design.material.name.as_deref(), Some("Quartz"));
        assert_weight(&path["figures"], volume(&written.design) * 4.00 / 200.0);
    }
}

/// Fails while a library material named by `--material` weighs as the design's own, or a
/// bare refractive index, which has no specific gravity, is given the design's.
#[test]
fn explore_weighs_a_library_material_and_no_bare_index() {
    let mut design = stone("Quartz");
    let base_figures = |words: &[&str], catalogue: &Catalogue| -> Value {
        let mut all = vec![
            "explore",
            "quartz.psdd",
            "--budget",
            "quick",
            "--moves",
            "culet",
            "--json",
            "--quiet",
        ];
        all.extend(words);
        let loaded = Loaded::in_memory(design.clone(), "quartz.psdd");
        let outcome = execute(&loaded, catalogue, &args_from(&all), &mut std::io::sink())
            .expect("the run reports");
        let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
        value["base"]["figures"].clone()
    };
    let custom = base_figures(&["--material", CUSTOM], &library(Some(3.9)));
    assert_weight(&custom, volume(&design) * 3.9 / 200.0);
    let bare = base_figures(&["--ri", "1.76"], &Catalogue::default());
    assert!(bare["carat_weight"].is_null(), "{bare}");

    // A specific gravity typed for the quartz weighs the quartz, not the sapphire.
    design.material.specific_gravity_override = Some(2.7);
    let base_figures = |material: &str| -> Value {
        let words = [
            "explore",
            "quartz.psdd",
            "--budget",
            "quick",
            "--moves",
            "culet",
            "--json",
            "--quiet",
            "--material",
            material,
        ];
        let loaded = Loaded::in_memory(design.clone(), "quartz.psdd");
        let args = args_from(&words);
        let outcome = execute(&loaded, &Catalogue::default(), &args, &mut std::io::sink())
            .expect("the run reports");
        let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
        value["base"]["figures"].clone()
    };
    assert_weight(&base_figures("Quartz"), volume(&design) * 2.7 / 200.0);
    assert_weight(&base_figures("Sapphire"), volume(&design) * 4.00 / 200.0);
}
