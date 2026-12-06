//! Tests of the `data/color_variants/nanosital.toml` entries: each colored entry's face-up hue
//! class, and the provenance every entry carries.
//!
//! Nanosital is isotropic, so every entry is one color in every direction. The path is the
//! face-up path of a 7 mm stone for a per-mm tensor, `face_up_swatch_path(PerMm, 7.0)` = 9.905 mm.
//! The expected hues are the colors GIA reports for each chromophore (Gems & Gemology 62(2), 2026,
//! figure 8); the strengths behind them are estimates (`docs/chromophores/calibration-records.md`,
//! "Nanosital").

use super::{VariantProvenance, built_in_variants, face_up_swatch_path};
use crate::{
    color::body_color::{Illuminant, body_colors, delta_e_2000, lab_to_lch},
    optics::{
        chromophore::{ChromophoreCatalogue, ColorRecipe, resolve},
        materials::AbsorptionUnit,
    },
};

/// `[L*, C*, h]` of the variant `key` at 7 mm, face-up.
fn lch_of(key: &str) -> [f64; 3] {
    let variant = built_in_variants("Nanosital")
        .into_iter()
        .find(|v| v.key == key)
        .unwrap_or_else(|| panic!("no variant {key}"));
    assert_eq!(variant.unit, AbsorptionUnit::PerMm, "{key}");
    let path = face_up_swatch_path(variant.unit, variant.reference_path_mm);
    lab_to_lch(
        body_colors(&variant.absorption, path, Illuminant::D65)
            .unpolarised
            .lab,
    )
}

/// One colored entry's expectation: its variant key, the hue window, the lowest chroma and the
/// lightness window.
type Expected = (&'static str, (f64, f64), f64, (f64, f64));

/// The hue window, the lowest chroma and the lightness window of each colored entry.
const EXPECTED: [Expected; 6] = [
    ("nanosital.ni_green", (140.0, 170.0), 50.0, (60.0, 80.0)),
    ("nanosital.mn_yellow", (75.0, 95.0), 40.0, (80.0, 95.0)),
    ("nanosital.mn_orange", (55.0, 78.0), 60.0, (55.0, 75.0)),
    ("nanosital.au_red", (5.0, 35.0), 35.0, (35.0, 55.0)),
    ("nanosital.nd_er_pink", (300.0, 345.0), 15.0, (72.0, 90.0)),
    (
        "nanosital.pr_yellow_green",
        (110.0, 135.0),
        10.0,
        (90.0, 100.0),
    ),
];

#[test]
fn each_colored_entry_has_its_chromophores_hue() {
    for (key, (h_low, h_high), c_min, (l_low, l_high)) in EXPECTED {
        let [l, c, h] = lch_of(key);
        assert!((h_low..=h_high).contains(&h), "{key}: hue {h:.1}");
        assert!(c >= c_min, "{key}: chroma {c:.1}");
        assert!((l_low..=l_high).contains(&l), "{key}: lightness {l:.1}");
    }
}

/// Orange is the yellow's manganese at five times the amount: darker and redder.
#[test]
fn more_manganese_turns_yellow_into_orange() {
    let [l_yellow, _, h_yellow] = lch_of("nanosital.mn_yellow");
    let [l_orange, _, h_orange] = lch_of("nanosital.mn_orange");
    assert!(
        h_orange < h_yellow && l_orange < l_yellow,
        "orange (L* {l_orange:.1}, h {h_orange:.1}) must be darker and redder than yellow (L* {l_yellow:.1}, h {h_yellow:.1})"
    );
}

/// Each colored entry is the `nanosital` host's recipe at the amounts its sources name: the stored
/// bands and the resolved ones give the same color at the face-up path, within one CIEDE2000 unit.
#[test]
fn each_colored_entry_matches_its_stated_recipe() {
    // (variant key, [(element, amount in the host's input unit)])
    let recipes: [(&str, &[(&str, f64)]); 6] = [
        ("nanosital.ni_green", &[("Ni", 0.12)]),
        ("nanosital.mn_yellow", &[("Mn", 0.6)]),
        ("nanosital.mn_orange", &[("Mn", 3.0)]),
        ("nanosital.au_red", &[("Au", 10.0)]),
        ("nanosital.nd_er_pink", &[("Er", 2.0), ("Nd", 1.0)]),
        ("nanosital.pr_yellow_green", &[("Pr", 2.0)]),
    ];
    let catalogue = ChromophoreCatalogue::global();
    for (key, amounts) in recipes {
        let variant = built_in_variants("Nanosital")
            .into_iter()
            .find(|v| v.key == key)
            .unwrap_or_else(|| panic!("no variant {key}"));
        let path = face_up_swatch_path(variant.unit, variant.reference_path_mm);
        let mut recipe = ColorRecipe::new("nanosital", catalogue.data_version);
        for (id, amount) in amounts {
            assert!(recipe.set_amount(id, *amount), "{key}: {id}");
        }
        let (tensor, _) = resolve(&recipe, catalogue).unwrap_or_else(|e| panic!("{key}: {e:?}"));
        let stored = body_colors(&variant.absorption, path, Illuminant::D65)
            .unpolarised
            .lab;
        let resolved = body_colors(&tensor, path, Illuminant::D65).unpolarised.lab;
        let de = delta_e_2000(stored, resolved);
        assert!(
            de <= 1.0,
            "{key}: dE00 {de:.2} between the data and its recipe"
        );
    }
}

/// Every entry cites the GIA study and links the calibration record and is an estimate; the
/// colorless one has no band.
#[test]
fn every_entry_cites_gia_and_the_calibration_record() {
    let variants: Vec<_> = built_in_variants("Nanosital")
        .into_iter()
        .filter(|v| matches!(v.provenance, VariantProvenance::BuiltIn { .. }))
        .collect();
    assert_eq!(variants.len(), 7);
    for variant in &variants {
        let VariantProvenance::BuiltIn {
            sources,
            fit_record,
            estimated,
        } = &variant.provenance
        else {
            unreachable!("filtered to built-in entries");
        };
        assert!(
            sources.iter().any(|s| s.contains("Gems & Gemology 62(2)")),
            "{}",
            variant.key
        );
        assert_eq!(
            fit_record.as_deref(),
            Some("docs/chromophores/calibration-records.md#nanosital"),
            "{}",
            variant.key
        );
        let colorless = variant.absorption.o_ray.is_empty();
        assert!(*estimated, "{}", variant.key);
        assert_eq!(colorless, variant.key == "nanosital.colorless");
    }
}
