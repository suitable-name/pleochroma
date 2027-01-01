//! Rows of the comments of the built-in material data: each states a fact of the data
//! files under `src/optics/materials/` and compares it with the code, and of the chromophore
//! acceptance tests.

use pleochroma::{
    optics::materials::{GemMaterial, OpticalCharacter},
    render_setup::MODEL_UNIT_FACE_UP_PATH,
};

use crate::support::{Doc, crate_root, source_const};

const MATERIALS: &str = "src/optics/materials";
const CHROMOPHORE: &str = "src/optics/chromophore";

/// The sanity test of the chromophore acceptance tests says it compares with
/// the color the application shows, its doc sits on a test that runs, and no part of the split
/// acceptance tests calls the bands "scaled from model units".
#[test]
fn the_built_in_sanity_test_says_it_compares_with_the_color_the_application_shows() {
    let mut files: Vec<String> = std::fs::read_dir(crate_root().join(CHROMOPHORE))
        .expect("the chromophore folder exists")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            name.starts_with("acceptance_")
                && std::path::Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
        })
        .collect();
    files.sort();
    assert!(files.len() >= 4, "acceptance files found: {files:?}");
    assert!(
        files
            .iter()
            .any(|name| name == "acceptance_budget_tests.rs"),
        "acceptance files found: {files:?}"
    );

    let budget = Doc::open(&format!("{CHROMOPHORE}/acceptance_budget_tests.rs"));
    let block = budget.between(
        "/// Criterion 6:",
        "fn criterion_6_built_in_sanity_at_least_6_of_8",
    );
    assert!(
        block.contains("reproduces the built-in color as the application shows it"),
        "the sanity test's doc does not say what it compares: {block:?}"
    );
    assert!(block.contains("builtin_vs_recipe"), "{block:?}");
    assert!(block.contains("#[test]"), "{block:?}");

    for name in &files {
        let doc = Doc::open(&format!("{CHROMOPHORE}/{name}"));
        assert!(
            !doc.contains("scaled from model units"),
            "{name} describes the bands as scaled from model units"
        );
    }
}

/// O3 item 1: the 9.905 mm path the comments of the garnet and peridot entries convert from is the
/// face-up path of a 7 mm stone (`MODEL_UNIT_FACE_UP_PATH` times 3.5 mm), the stored peaks are
/// that fit times 9.905 / 8.8, and the Aquamarine comment claims no fitted 8.8 mm path.
#[test]
fn the_fitted_path_comments_agree_with_the_face_up_path_rule() {
    let face_up_mm = f64::from(MODEL_UNIT_FACE_UP_PATH) * 7.0 / 2.0;
    assert!((face_up_mm - 9.905).abs() < 1e-4, "{face_up_mm}");
    let ratio = Doc::open(&format!("{MATERIALS}/mod.rs"));
    ratio.require("const FACE_UP_PATH_OVER_FITTED_PATH: f32 = 9.905 / 8.8;");
    for file in [
        "garnets_pyrope_through_spessartine.rs",
        "garnets_grossular_and_andradite.rs",
        "peridot_through_benitoite.rs",
    ] {
        let doc = Doc::open(&format!("{MATERIALS}/{file}"));
        doc.require("9.905 / 8.8");
        doc.require("FACE_UP_PATH_OVER_FITTED_PATH");
    }
    let aquamarine = Doc::open(&format!("{MATERIALS}/aquamarine_through_citrine.rs"));
    assert!(!aquamarine.contains("8.8 mm face-up path"));
    aquamarine.require("not tied to a measured path length");
}

/// O3 item 2: Farrell and Newnham's paper is volume 50 of the American Mineralogist, 1965, in
/// every text that cites it (the provenance text is shown to the user).
#[test]
fn farrell_and_newnham_is_cited_with_one_year() {
    for file in [
        "provenance.rs",
        "aquamarine_through_citrine.rs",
        "zircon_through_topaz.rs",
    ] {
        let doc = Doc::open(&format!("{MATERIALS}/{file}"));
        assert!(!doc.contains("50 (1972)"), "{file}");
        assert!(doc.contains("Newnham"), "{file}");
    }
    Doc::open(&format!("{MATERIALS}/provenance.rs")).require("American Mineralogist 50 (1965)");
}

/// O3 item 3: Titanite's header names the largest birefringence among the other biaxial
/// built-ins, and gives its value.
#[test]
fn the_titanite_header_names_the_next_largest_biaxial_birefringence() {
    let doc = Doc::open(&format!("{MATERIALS}/titanite.rs"));
    doc.require("(Peridot's 0.036 is the next largest)");
    let next = GemMaterial::built_in()
        .iter()
        .filter(|m| {
            matches!(
                m.optical_character,
                OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative
            ) && !m.name.starts_with("Titanite")
        })
        .max_by(|a, b| {
            a.birefringence_delta
                .abs()
                .total_cmp(&b.birefringence_delta.abs())
        })
        .expect("biaxial built-ins exist");
    assert_eq!(next.name, "Peridot");
    assert!((next.birefringence_delta.abs() - 0.036).abs() < 5e-4);
    let titanite = GemMaterial::by_name("Titanite").expect("built-in material");
    assert!((titanite.birefringence_delta.abs() - 0.12).abs() < 0.02);
}

/// O3 item 4: the Cauchy F-C conversion has one definition (`CAUCHY_B_PER_F_MINUS_C` of
/// `optics/dispersion.rs`); the feldspar entries and `new_custom` use it, and the Benitoite
/// comment states its factor.
#[test]
fn the_cauchy_f_minus_c_conversion_has_one_definition() {
    let definition = source_const("src/optics/dispersion.rs", "CAUCHY_B_PER_F_MINUS_C");
    assert!(definition.contains("LINE_F_UM * LINE_F_UM"), "{definition}");
    assert!(definition.contains("LINE_C_UM * LINE_C_UM"), "{definition}");

    let feldspar = Doc::open(&format!("{MATERIALS}/feldspars_and_precious_opal.rs"));
    feldspar.require("CAUCHY_B_PER_F_MINUS_C");
    assert!(!feldspar.contains("1.909"));
    assert!(!feldspar.contains("0.4861"));

    let custom = Doc::open(&format!("{MATERIALS}/custom.rs"));
    custom.require("CAUCHY_B_PER_F_MINUS_C");
    let body = custom.between("pub fn new_custom(", "name: name.to_string()");
    assert!(body.contains("CAUCHY_B_PER_F_MINUS_C"));
    assert!(!body.contains("1.909"));
    assert!(!body.contains("0.4861"));

    Doc::open(&format!("{MATERIALS}/peridot_through_benitoite.rs"))
        .require("the F-C factor 1.9105");
}

const GARNET_GROUP: &str = "data/color_variants/garnet_peridot_zircon_benitoite_tanzanite.toml";
const GARNET_RECORD: &str =
    "../../docs/color_variants/fit_records/garnet_peridot_zircon_benitoite_tanzanite.md";
const CORUNDUM_RECORD: &str =
    "../../docs/color_variants/fit_records/corundum_spinel_chrysoberyl.md";

/// The stored peaks of `peridot.deep_green` in file order (o, e, beta), as the toml spells them.
fn peridot_deep_green_peaks() -> Vec<String> {
    let data = Doc::open(GARNET_GROUP);
    let start = data
        .text()
        .find("key = \"peridot.deep_green\"")
        .expect("the entry");
    let entry = &data.text()[start..];
    let entry = &entry[entry.find("[variant.absorption]").expect("its tensor")..];
    let entry = entry.split("[[variant]]").next().expect("its end");
    entry
        .lines()
        .filter_map(|line| line.split_once("peak = "))
        .map(|(_, rest)| rest.split(',').next().expect("a peak").trim().to_owned())
        .collect()
}

/// F3-13 (`peridot.deep_green`): the source line names the stored scaling (every peak of the
/// GRR 418 fit x 1.4 / 8.8), not the face-up path; the band tables of the fit record are the
/// stored peaks; the colors are the pins of the entry test (L* 64.596 face-up, 76.926 / 69.582 /
/// 46.541 for o / e / beta, in the pins' order).
#[test]
fn the_peridot_deep_green_record_states_the_stored_bands_colors_and_scaling() {
    let data = Doc::open(GARNET_GROUP);
    let source = data.between("key = \"peridot.deep_green\"", "fit_record =");
    assert!(source.contains("1.4 / 8.8"), "{source}");
    assert!(!source.contains("9.905 mm face-up path"), "{source}");

    let record = Doc::open(GARNET_RECORD);
    let section = record.between("### F3-13 Peridot: Deep Green", "### F3-14");
    assert!(section.contains("1.4 / 8.8"), "{section}");
    assert!(!section.contains("9.905 mm face-up path"), "{section}");
    assert!(!section.contains("1.4 / 9.905"), "{section}");

    let peaks = peridot_deep_green_peaks();
    assert_eq!(peaks.len(), 18, "{peaks:?}");
    for peak in &peaks {
        assert!(
            section.contains(&format!("| {peak} |")),
            "table peak {peak}: {section}"
        );
    }
    for stale in ["0.7604", "0.9583", "0.6742", "4.975", "1.795"] {
        assert!(!section.contains(stale), "stale table peak {stale}");
    }

    // The pins of `tests_garnet_peridot_zircon_benitoite_tanzanite.rs`, as L* / C* / h.
    for color in [
        "64.6 / 75.5 / 108",
        "76.9 / 82.9 / 108",
        "69.6 / 73.4 / 112",
        "46.5 / 70.3 / 108",
    ] {
        assert!(section.contains(color), "{color}: {section}");
    }
    for stale in [
        "69.0 / 72.0 / 110",
        "79.0 / 78.9 / 109",
        "50.6 / 70.8 / 109",
        "72.3 / 70.5 / 112",
    ] {
        assert!(!section.contains(stale), "stale color {stale}");
    }
    assert!(!record.contains("| 67.2 / 73.3 / 109 | 69.0 / 72.0 / 110 |"));
    assert!(!record.contains("| 6/6/6 | 69.0 / 72.0 / 110 |"));
}

/// The cobalt green record: the charge transfer band does not end before the visible; the stored
/// band gives 2.06, 0.82, 0.29 and 0.10 per mm at 380, 390, 400 and 410 nm.
#[test]
fn the_cobalt_green_charge_transfer_band_is_said_to_end_near_410_nm() {
    let record = Doc::open(CORUNDUM_RECORD);
    assert!(!record.contains("ends before the visible"));
    record.require("ends near 410 nm");
    record.require("2.06, 0.82, 0.29 and 0.10 per mm at 380, 390, 400 and 410 nm");
}

/// O3 item 5: no bare block is left where a `cfg` was removed, and the function that builds
/// Aquamarine, Morganite and Chrysoberyl is named for them (Citrine is built elsewhere).
#[test]
fn the_material_files_leave_no_bare_block_and_name_their_species() {
    let custom = Doc::open(&format!("{MATERIALS}/custom.rs"));
    assert!(!custom.contains("{ self.zoning = None; }"));
    let beryl = Doc::open(&format!("{MATERIALS}/aquamarine_through_citrine.rs"));
    beryl.require("fn built_in_materials_aquamarine_through_chrysoberyl");
    assert!(!beryl.contains("fn built_in_materials_aquamarine_through_citrine"));
    let names: Vec<_> = GemMaterial::built_in()
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    for species in ["Aquamarine", "Morganite", "Chrysoberyl"] {
        assert!(
            names.iter().any(|name| name.starts_with(species)),
            "{species}"
        );
    }
}
