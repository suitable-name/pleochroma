#[cfg(not(pleochroma_reduced_spectral_fixtures))]
use super::table::{parse_table, read};
use pleochroma::optics::{
    absorption::AbsorptionBand,
    chromophore::{ChromophoreCatalogue, ColorRecipe, resolve},
    materials::{
        AbsorptionUnit, GemMaterial,
        variants::{built_in_variants, face_up_swatch_path},
    },
};

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} vs {expected}"
    );
}

#[cfg(pleochroma_reduced_spectral_fixtures)]
pending_checks!(test_d07_vanadium_mass_balance_round_trips_each_denominator);

#[cfg(not(pleochroma_reduced_spectral_fixtures))]
const V_CATIONS_MASS: f64 = 2.0 * 50.9415;
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
const OXYGEN_ANIONS_MASS: f64 = 3.0 * 15.999;
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
const V_OXIDE_MOLAR_MASS: f64 = V_CATIONS_MASS + OXYGEN_ANIONS_MASS;
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
const AL_CATIONS_MASS: f64 = 2.0 * 26.981_538_5;
#[cfg(not(pleochroma_reduced_spectral_fixtures))]
const AL_OXIDE_MOLAR_MASS: f64 = AL_CATIONS_MASS + OXYGEN_ANIONS_MASS;

#[cfg(not(pleochroma_reduced_spectral_fixtures))]
fn wt_percent_from_cation_ppm(cation_ppm: f64) -> f64 {
    let v_fraction = cation_ppm / 1.0e6;
    let v_mass = v_fraction * V_OXIDE_MOLAR_MASS;
    let al_mass = (1.0 - v_fraction) * AL_OXIDE_MOLAR_MASS;
    100.0 * v_mass / (v_mass + al_mass)
}

#[cfg(not(pleochroma_reduced_spectral_fixtures))]
#[test]
fn test_d07_vanadium_mass_balance_round_trips_each_denominator() {
    // Moles of atoms using a fixed 100 g ideal Al2O3 / V2O3 mixture.
    let v_atoms = 2.0 * 0.26 / V_OXIDE_MOLAR_MASS;
    let al_atoms = 2.0 * 99.74 / AL_OXIDE_MOLAR_MASS;
    let oxygen_atoms = (3.0 / 2.0) * (v_atoms + al_atoms);
    let cation_ppm = 1.0e6 * v_atoms / (v_atoms + al_atoms);
    let all_ppm = 1.0e6 * v_atoms / (v_atoms + al_atoms + oxygen_atoms);

    close(cation_ppm, 1_770.194_502, 1.0e-6);
    close(all_ppm, 708.077_801, 1.0e-6);
    close(wt_percent_from_cation_ppm(cation_ppm), 0.26, 1.0e-12);
    close(
        wt_percent_from_cation_ppm(all_ppm * 5.0 / 2.0),
        0.26,
        1.0e-12,
    );
    assert!((wt_percent_from_cation_ppm(all_ppm) - 0.26).abs() > 0.10);
    assert!((wt_percent_from_cation_ppm(cation_ppm * 5.0 / 2.0) - 0.26).abs() > 0.30);

    let path = "data/reference_spectra/corundum_v_0p26wt_v2o3.csv";
    let raw = read(path);
    let table = parse_table(path, &raw).unwrap();
    let claim = table.metadata("# composition: ");
    assert!(claim.contains("1770 ppm of cation sites or 708 ppma_all"));
    assert!(claim.contains("\"305 ppma V\" with unverified denominator"));
    let path = "data/reference_spectra/gia_dubinsky2020_corundum_six_chromophores_sigma_1nm.csv";
    let raw = read(path);
    let table = parse_table(path, &raw).unwrap();
    assert!(
        table
            .metadata("# composition: ")
            .contains("ppma means parts per million of ALL atoms")
    );
}

/// The `sources` lines of the variant `key` in the shipped variant data, and its `fit_record`.
fn variant_sources(key: &str) -> (String, String) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data/color_variants/quartz_diamond_opal_synthetics_glass.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let table: toml::Table = toml::from_str(&text).unwrap();
    let entry = table["variant"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(toml::Value::as_table)
        .find(|entry| entry["key"].as_str() == Some(key))
        .unwrap_or_else(|| panic!("no variant {key}"));
    let lines: Vec<&str> = entry["sources"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    (
        lines.join("\n"),
        entry["fit_record"].as_str().unwrap().to_owned(),
    )
}

fn band_peak(bands: &[AbsorptionBand], center_nm: f32) -> f64 {
    f64::from(
        bands
            .iter()
            .find(|row| row.center_nm == center_nm)
            .unwrap()
            .peak,
    )
}

/// The corrected `rutile.blue_reduced` description is pinned: it states the built-in
/// 0.64 against the legacy edge, says no measurement equates them, is estimated, and its
/// fit record file and heading exist.
#[test]
fn test_d08_rutile_description_states_the_two_edges_and_links_its_fit_record() {
    let (sources, fit_record) = variant_sources("rutile.blue_reduced");
    assert!(sources.contains("0.8077 per mm"), "{sources}");
    assert!(sources.contains("yields 0.64 at that width"), "{sources}");
    assert!(
        sources.contains("no measurement supports equating the two"),
        "{sources}"
    );
    assert!(sources.contains("estimated"), "{sources}");
    let (file, anchor) = fit_record
        .split_once('#')
        .expect("the fit record names a heading");
    assert_eq!(anchor, "rutile-blue-reduced");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let record = std::fs::read_to_string(root.join(file)).expect("the fit record file exists");
    let slug = |heading: &str| -> String {
        heading
            .trim_start_matches('#')
            .trim()
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-')
            .collect::<String>()
            .replace(' ', "-")
    };
    assert!(
        record
            .lines()
            .filter(|line| line.starts_with('#'))
            .any(|line| slug(line) == anchor),
        "{file} has no heading for {anchor}"
    );
}

#[test]
fn test_d08_rutile_legacy_edge_and_builtin_depths_remain_distinct() {
    let built_in = GemMaterial::built_in()
        .iter()
        .find(|m| m.name == "Rutile")
        .unwrap();
    let legacy = built_in_variants("Rutile")
        .into_iter()
        .find(|v| v.key == "rutile.blue_reduced")
        .unwrap();
    assert_eq!(legacy.unit, AbsorptionUnit::PerMm);
    assert_eq!(built_in.absorption_unit, AbsorptionUnit::ModelUnit);
    assert_eq!(legacy.reference_path_mm, 7.0);

    // Independent K12 conversion from model width 2.0 and path 2.83.
    for (width, expected_path, expected_legacy, expected_builtin) in [
        (7.0_f32, 9.905, 8.000_268_5, 0.64),
        (10.0_f32, 14.15, 11.428_955, 0.64 * 10.0 / 7.0),
    ] {
        let path_mm = 2.83 * f64::from(width) / 2.0;
        close(path_mm, expected_path, 1.0e-12);
        close(face_up_swatch_path(legacy.unit, width), path_mm, 1.0e-6);
        for (old_ray, builtin_ray) in [
            (&legacy.absorption.o_ray, &built_in.absorption.o_ray),
            (&legacy.absorption.e_ray, &built_in.absorption.e_ray),
        ] {
            let legacy_depth = band_peak(old_ray, 350.0) * path_mm;
            let builtin_depth = band_peak(builtin_ray, 350.0)
                * face_up_swatch_path(built_in.absorption_unit, width);
            close(legacy_depth, expected_legacy, 1.0e-6);
            close(builtin_depth, expected_builtin, 1.0e-6);
            close(legacy_depth / builtin_depth, 12.500_42, 1.0e-5);
            // The legacy target was 8.0 per model unit at 7 mm, rounded in the fit.
            close(legacy_depth, 8.0 * f64::from(width) / 7.0, 0.000_4);
            assert!((legacy_depth - builtin_depth).abs() > 7.0);
        }
    }
}

#[test]
fn test_d09_yag_site_bases_and_effective_depth() {
    let mut recipe_rows = [(0.0, 0.0); 2];
    let catalogue = ChromophoreCatalogue::global();
    let host = catalogue.host("yag").unwrap();
    let all_atoms_per_formula = 3.0 + 2.0 + 3.0 + 12.0;
    let cm3_per_ppma = 4.56 / 593.62 * 6.022_140_76e23 * all_atoms_per_formula / 1.0e6;
    close(cm3_per_ppma, 9.252_034e16, 1.0e12);
    close(host.total_atom_density_cm3 / 1.0e6, cm3_per_ppma, 1.0e12);
    let estimated_ce_peak_coeff = 2.8e-18 * cm3_per_ppma;
    close(estimated_ce_peak_coeff, 0.259_057, 1.0e-5);

    let variants = built_in_variants("YAG");
    let records = [
        (
            "Cr",
            "Cr3+",
            "yag.cr_green",
            3000.0,
            2.0 + 3.0,
            750.0,
            605.0,
            0.0008,
        ),
        (
            "Ce",
            "Ce3+",
            "yag.ce_yellow",
            200.0,
            3.0,
            30.0,
            460.0,
            0.028,
        ),
    ];
    for (index, (element, id, variant_key, site_ppm, sites, expected_ppma, nm, per_site_ppm)) in
        records.into_iter().enumerate()
    {
        let ppma = site_ppm * sites / all_atoms_per_formula;
        close(ppma, expected_ppma, 1.0e-12);
        close(ppma * all_atoms_per_formula / sites, site_ppm, 1.0e-12);
        let variant = variants.iter().find(|v| v.key == variant_key).unwrap();
        let coefficient = per_site_ppm * all_atoms_per_formula / sites;
        let chromophore = host.chromophores.iter().find(|ch| ch.id == id).unwrap();
        assert!(chromophore.elements.iter().any(|entry| entry == element));
        assert_eq!(host.element_unit(element).as_deref(), Some("ppma_all"));
        let crate_band = chromophore
            .bands
            .iter()
            .find(|band| band.centre_nm == f64::from(nm))
            .unwrap();
        if id == "Ce3+" {
            let sigma = crate_band.sigma_cm2.unwrap();
            assert_eq!(sigma, 2.8e-18);
            close(
                sigma * host.total_atom_density_cm3 / 1.0e6,
                estimated_ce_peak_coeff,
                1.0e-5,
            );
        }
        let stored_coefficient = crate_band.peak_coeff.unwrap();
        close(stored_coefficient, coefficient, 4.0e-7);
        let expected_mm = coefficient * ppma / 10.0;
        close(
            band_peak(&variant.absorption.o_ray, nm),
            expected_mm,
            1.0e-7,
        );
        for amount_multiplier in [1.0, 2.0] {
            let mut recipe = ColorRecipe::new("yag", catalogue.data_version);
            assert!(recipe.set_amount(element, ppma * amount_multiplier));
            let (tensor, _) = resolve(&recipe, catalogue).unwrap();
            let peak_mm = band_peak(&tensor.o_ray, nm);
            for path_mm in [2.0, 5.0] {
                let depth = peak_mm * path_mm;
                let expected_depth = stored_coefficient * ppma * amount_multiplier * path_mm / 10.0;
                close(depth, expected_depth, 2.0e-6);
                close((-depth).exp(), (-expected_depth).exp(), 2.0e-6);
            }
        }
        recipe_rows[index] = (ppma, stored_coefficient);
    }
    check_yag_denominator_basis(
        catalogue,
        all_atoms_per_formula,
        estimated_ce_peak_coeff,
        recipe_rows,
    );
}

/// The second half of the YAG site-basis test: the octahedral count of the Cr3+ row, the
/// provenance notes of both variants, and the effective-versus-cross-section Ce depth.
fn check_yag_denominator_basis(
    catalogue: &ChromophoreCatalogue,
    all_atoms_per_formula: f64,
    estimated_ce_peak_coeff: f64,
    recipe_rows: [(f64, f64); 2],
) {
    let host = catalogue.host("yag").unwrap();
    // Cr is on octahedral sites, but the effective concentration basis counts all Al sites.
    // The octahedral count is read from the catalogue: the Cr3+ row states its sublattice
    // (Al 16a) and the sites of it per formula unit.
    let cr_row = host.chromophores.iter().find(|ch| ch.id == "Cr3+").unwrap();
    assert_eq!(cr_row.site.as_deref(), Some("Octahedral Al (16a)"));
    let octahedral_per_formula = cr_row.sites_per_fu.expect("the Cr3+ row states its sites");
    close(octahedral_per_formula, 2.0, 0.0);
    close(
        3000.0 * octahedral_per_formula / all_atoms_per_formula,
        300.0,
        1.0e-12,
    );
    let (chromium_sources, _) = variant_sources("yag.cr_green");
    let (cerium_sources, _) = variant_sources("yag.ce_yellow");
    for (sources, ppma) in [
        (&chromium_sources, "750 ppma_all"),
        (&cerium_sources, "30 ppma_all"),
    ] {
        assert!(sources.contains(ppma), "{sources}");
        assert!(sources.contains("denominator unverified"), "{sources}");
    }
    assert!(chromium_sources.contains("octahedral-only denominator would give 300 ppma_all"));
    assert!(cerium_sources.contains("retained pending resolution"));
    let (ce_ppma, effective_coeff) = recipe_rows[1];
    close(estimated_ce_peak_coeff / effective_coeff, 1.387_803, 1.0e-4);
    let (effective_depth, sigma_depth) = (
        effective_coeff * ce_ppma * 5.0 / 10.0,
        estimated_ce_peak_coeff * ce_ppma * 5.0 / 10.0,
    );
    close(effective_depth, 2.800_005, 1.0e-6);
    close(sigma_depth, 3.885_85, 1.0e-4);
}
