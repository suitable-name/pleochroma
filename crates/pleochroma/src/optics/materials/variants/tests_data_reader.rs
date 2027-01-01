//! Tests of the color variant data reader, the data entries and the slug rule.

use super::{
    ColorVariant, VariantProblem, VariantProvenance, built_in_variants, data, face_up_swatch_path,
    material_slug,
    tests_support::{band, built_in, variant_of},
};
use crate::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::AbsorptionUnit,
};

#[test]
fn the_slug_lowercases_and_replaces_every_non_alphanumeric() {
    assert_eq!(material_slug("Sapphire"), "sapphire");
    assert_eq!(
        material_slug("Chrysoberyl (Yellow)"),
        "chrysoberyl__yellow_"
    );
    assert_eq!(
        material_slug("Precious Opal (White)"),
        "precious_opal__white_"
    );
    assert_eq!(
        material_slug("Synthetic Moissanite"),
        "synthetic_moissanite"
    );
}

#[test]
fn the_pink_entry_is_a_measured_cr3_tensor_much_weaker_than_the_ruby_default() {
    // The pink entry is the measured GIA Cr3+ spectrum at 100 ppma*cm, far weaker than the
    // Ruby default.
    let ruby = built_in("Ruby");
    let pink = built_in_variants("Sapphire")
        .into_iter()
        .find(|v| v.key == "sapphire.pink")
        .expect("sapphire.pink");
    assert_eq!(pink.unit, AbsorptionUnit::PerMm);
    assert_eq!(pink.label, "Pink");
    let VariantProvenance::BuiltIn { estimated, .. } = pink.provenance else {
        panic!("a data entry is BuiltIn");
    };
    assert!(
        !estimated,
        "pink is fitted to the measured Cr3+ cross sections"
    );
    // Face-up optical depth in the Cr3+ U band (560 nm): the per-mm tensor over the 9.905 mm
    // face-up path against the Ruby default's model-unit peak sum (one unit at 7 mm). The default
    // carries Cr 400 ppma*cm, so pink's 100 is about a quarter.
    let depth = |bands: &[AbsorptionBand], scale: f64| -> f64 {
        bands
            .iter()
            .map(|b| f64::from(b.evaluate(560.0)))
            .sum::<f64>()
            * scale
    };
    let path = face_up_swatch_path(AbsorptionUnit::PerMm, 7.0);
    let pink_o = depth(&pink.absorption.o_ray, path);
    let pink_e = depth(&pink.absorption.e_ray, path);
    let ruby_o = depth(&ruby.absorption.o_ray, 1.0);
    assert!(
        pink_o > pink_e,
        "the ordinary ray absorbs more: {pink_o} vs {pink_e}"
    );
    assert!(
        (0.05..0.3).contains(&(pink_o / ruby_o)),
        "pink is about a quarter of the ruby default ({pink_o} vs {ruby_o})"
    );
}

#[test]
fn the_yellow_entry_is_a_strong_light_yellow_at_the_7_mm_face_up_path() {
    // The yellow entry is the measured GIA heat-treated Fe3+ pair spectrum at 1.7 ppma*cm.
    // It must read as a light, strongly yellow stone at the 7 mm face-up path.
    let yellow = built_in_variants("Sapphire")
        .into_iter()
        .find(|v| v.key == "sapphire.yellow")
        .expect("sapphire.yellow");
    assert_eq!(yellow.unit, AbsorptionUnit::PerMm);
    assert!((yellow.reference_path_mm - 7.0).abs() < f32::EPSILON);
    let path = face_up_swatch_path(yellow.unit, yellow.reference_path_mm);
    let lab = crate::color::body_color::body_colors(
        &yellow.absorption,
        path,
        crate::color::body_color::Illuminant::D65,
    )
    .unpolarised
    .lab;
    let chroma = lab[1].hypot(lab[2]);
    assert!(lab[0] > 85.0, "light: {lab:?}");
    assert!(lab[2] > 45.0 && chroma > 45.0, "strongly yellow: {lab:?}");
}

/// An estimated entry cites a short, non-link, full-sentence first source (the shape of the rule
/// `data/color_variants.toml` states; the meaning cannot be checked by a machine).
#[test]
fn an_estimated_entry_has_a_short_sentence_as_its_first_source() {
    for variant in data::file_entries() {
        let VariantProvenance::BuiltIn {
            sources, estimated, ..
        } = &variant.provenance
        else {
            panic!("a data entry is BuiltIn: {}", variant.key);
        };
        if !*estimated {
            continue;
        }
        let first = sources.first().map_or("", String::as_str);
        assert!(!first.is_empty(), "{}: no source", variant.key);
        assert!(first.chars().count() <= 200, "{}: too long", variant.key);
        assert!(!first.contains("http"), "{}: a link", variant.key);
        assert!(first.ends_with('.'), "{}: not a sentence", variant.key);
    }
}

/// A non-finite stone width is "not set": the swatch path is the 7 mm one.
#[test]
fn a_nan_stone_width_gives_the_default_swatch_path() {
    let default = face_up_swatch_path(AbsorptionUnit::PerMm, 7.0);
    assert_eq!(
        face_up_swatch_path(AbsorptionUnit::PerMm, f32::NAN).to_bits(),
        default.to_bits()
    );
}

#[test]
fn malformed_data_is_rejected_with_a_message() {
    let entry = |material: &str, key: &str| {
        // The label is the key's name, which the key rule of the reader asks for.
        let label = key.rsplit('.').next().unwrap_or("x");
        format!(
            "data_version = 1\n[[variant]]\nmaterial = \"{material}\"\nkey = \"{key}\"\n\
             label = \"{label}\"\nunit = \"per_mm\"\nreference_path_mm = 7.0\nestimated = true\n\
             sources = [\"s\"]\n[variant.absorption]\npleochroic = true\n\
             o_ray = [{{ center_nm = 500.0, width_nm = 30.0, peak = 0.1, shape = \"wavelength\" }}]\n\
             e_ray = [{{ center_nm = 500.0, width_nm = 30.0, peak = 0.2, shape = \"wavelength\" }}]\n"
        )
    };
    assert!(data::parse(&entry("Sapphire", "sapphire.ok")).is_ok());
    assert!(data::parse(&entry("Unobtainium", "unobtainium.x")).is_err());
    assert!(
        data::parse(&entry("Sapphire", "ruby.x")).is_err(),
        "wrong slug"
    );
    assert!(
        data::parse(&entry("Sapphire", "sapphire.default")).is_err(),
        "reserved"
    );
    assert!(
        data::parse(&entry("Sapphire", "sapphire.")).is_err(),
        "empty name"
    );
    // An isotropic host refuses a pleochroic entry.
    assert!(data::parse(&entry("Diamond", "diamond.x")).is_err());
    // Duplicate keys.
    let twice = format!(
        "{}{}",
        entry("Sapphire", "sapphire.dup"),
        entry("Sapphire", "sapphire.dup").replace("data_version = 1\n", "")
    );
    assert!(data::parse(&twice).is_err());
    // A wrong data version and an unknown shape.
    assert!(
        data::parse(
            &entry("Sapphire", "sapphire.v").replace("data_version = 1", "data_version = 2")
        )
        .is_err()
    );
    assert!(
        data::parse(&entry("Sapphire", "sapphire.s").replace("wavelength", "lorentzian")).is_err()
    );
    // An empty file is valid and has no entries.
    assert_eq!(data::parse("data_version = 1\n").map(|v| v.len()), Ok(0));
    // Keys are unique across the group files too, and the error names the second file.
    let one = entry("Sapphire", "sapphire.across");
    assert_eq!(
        data::parse_all(&[("a.toml", one.as_str()), ("b.toml", "data_version = 1\n")])
            .map(|v| v.len()),
        Ok(1)
    );
    let error = data::parse_all(&[("a.toml", one.as_str()), ("b.toml", one.as_str())])
        .expect_err("a key in two files");
    assert!(error.starts_with("b.toml: sapphire.across"), "{error}");
}

/// The data reader refuses a missing required field, an unknown field, a blank label and an
/// empty source list (each by the message of its own check).
#[test]
fn data_with_a_missing_field_an_unknown_field_a_blank_label_or_no_sources_is_rejected() {
    let entry = |label: &str, sources: &str, estimated: &str, extra: &str| {
        format!(
            "data_version = 1\n[[variant]]\nmaterial = \"Sapphire\"\nkey = \"sapphire.x\"\n\
             label = \"{label}\"\nunit = \"per_mm\"\nreference_path_mm = 7.0\n{estimated}{extra}\
             sources = [{sources}]\n[variant.absorption]\npleochroic = true\n\
             o_ray = [{{ center_nm = 500.0, width_nm = 30.0, peak = 0.1, shape = \"wavelength\" }}]\n\
             e_ray = [{{ center_nm = 500.0, width_nm = 30.0, peak = 0.2, shape = \"wavelength\" }}]\n"
        )
    };
    let good = entry("X", "\"s\"", "estimated = true\n", "");
    assert!(data::parse(&good).is_ok(), "{:?}", data::parse(&good).err());
    assert!(
        data::parse(&entry("X", "\"s\"", "", "")).is_err(),
        "missing estimated"
    );
    assert!(
        data::parse(&entry(
            "X",
            "\"s\"",
            "estimated = true\n",
            // the British key, which the reader must refuse
            concat!("col", "our", " = \"x\"\n")
        ))
        .is_err(),
        "unknown field"
    );
    assert!(
        data::parse(&entry("  ", "\"s\"", "estimated = true\n", "")).is_err(),
        "blank label"
    );
    assert!(
        data::parse(&entry("X", "", "estimated = true\n", "")).is_err(),
        "empty sources"
    );
}

/// A band centre lies in 250 to 1300 nm and its sigma is below the energy of its centre. A data
/// entry may mark a band `stand_in` to be exempt; a user variant has no such mark and is exempt
/// only for a band that ships with the program (`validate::check_user_band`).
#[test]
fn band_bounds_apply_to_new_data_and_user_variants() {
    let entry = |row: &str| {
        format!(
            "data_version = 1\n[[variant]]\nmaterial = \"Sapphire\"\nkey = \"sapphire.x\"\n\
             label = \"X\"\nunit = \"per_mm\"\nreference_path_mm = 7.0\nestimated = true\n\
             sources = [\"s\"]\n[variant.absorption]\npleochroic = true\n\
             o_ray = [{row}]\ne_ray = [{row}]\n"
        )
    };
    let wavelength = |center: f32, width: f32| {
        format!(
            "{{ center_nm = {center:?}, width_nm = {width:?}, peak = 0.1, shape = \"wavelength\" }}"
        )
    };
    let energy = |center: f32, width: f32, extra: &str| {
        format!(
            "{{ center_nm = {center:?}, width_nm = {width:?}, peak = 0.1, shape = \"energy\"{extra} }}"
        )
    };
    assert!(data::parse(&entry(&wavelength(500.0, 30.0))).is_ok());
    assert!(data::parse(&entry(&energy(500.0, 1500.0, ""))).is_ok());
    // The centre range, at both ends.
    for center in [249.0, 1301.0] {
        let error = data::parse(&entry(&wavelength(center, 30.0))).expect_err("centre");
        assert!(error.contains("center"), "{error}");
    }
    assert!(data::parse(&entry(&wavelength(250.0, 30.0))).is_ok());
    assert!(data::parse(&entry(&wavelength(1300.0, 30.0))).is_ok());
    // The width: below the energy of the centre (20000 cm^-1 at 500 nm), or below the centre
    // wavelength for a wavelength band.
    let error = data::parse(&entry(&energy(500.0, 20_000.0, ""))).expect_err("width");
    assert!(error.contains("wider"), "{error}");
    assert!(data::parse(&entry(&energy(500.0, 19_000.0, ""))).is_ok());
    assert!(data::parse(&entry(&wavelength(500.0, 500.0))).is_err());
    // A stand-in band is exempt, the others of the entry are not.
    assert!(data::parse(&entry(&energy(1500.0, 12_000.0, ", stand_in = true"))).is_ok());
    assert!(data::parse(&entry(&energy(1500.0, 12_000.0, ", stand_in = false"))).is_err());

    // A user variant is held to the same bounds.
    let sapphire = built_in("Sapphire");
    let user = |band: AbsorptionBand| {
        variant_of(
            &sapphire,
            AbsorptionTensor::uniaxial(vec![band], vec![band]),
        )
        .validate_for(&sapphire)
    };
    assert_eq!(user(band(540.0, 45.0, 0.1)), Ok(()));
    assert_eq!(
        user(band(1500.0, 45.0, 0.1)),
        Err(VariantProblem::CentreOutOfRange)
    );
    assert_eq!(
        user(AbsorptionBand::energy(500.0, 50_000.0, 0.1)),
        Err(VariantProblem::WidthTooLarge)
    );
}

/// The entries stored once per host material (heliodor, red beryl and goshenite on three beryls,
/// the five glass colors on two glasses) are copies of each other: bands, unit and reference
/// width agree.
#[test]
fn entries_copied_across_materials_stay_equal() {
    let groups: [(&[&str], &[&str]); 2] = [
        (
            &["Emerald", "Aquamarine", "Morganite"],
            &["Heliodor", "Red Beryl", "Goshenite"],
        ),
        (
            &["Glass (N-BK7)", "Glass (F2)"],
            &["Cr Green", "Co Blue", "Mn Purple", "Se Ruby", "Se Pink"],
        ),
    ];
    for (materials, labels) in groups {
        for label in labels {
            let copies: Vec<ColorVariant> = materials
                .iter()
                .map(|material| {
                    built_in_variants(material)
                        .into_iter()
                        .find(|v| v.label == *label)
                        .unwrap_or_else(|| panic!("{material} has no {label} entry"))
                })
                .collect();
            for copy in &copies[1..] {
                assert_eq!(
                    copy.absorption, copies[0].absorption,
                    "{label}: {} differs from {}",
                    copy.key, copies[0].key
                );
                assert_eq!(copy.unit, copies[0].unit, "{label}: {}", copy.key);
                assert!(
                    copy.reference_path_mm.to_bits() == copies[0].reference_path_mm.to_bits(),
                    "{label}: {}",
                    copy.key
                );
            }
        }
    }
}
