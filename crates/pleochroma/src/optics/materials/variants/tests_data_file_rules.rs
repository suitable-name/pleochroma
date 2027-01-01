//! Rules of the shipped color variant data files: hand-copied entries stay equal, a
//! data file reads the same with LF and CRLF line endings and takes integer literals for float
//! fields.

use super::{ColorVariant, VariantProvenance, built_in_variants, data};

/// The embedded data files, as `data.rs` lists them.
pub(super) const FILES: [(&str, &str); 7] = [
    (
        "color_variants.toml",
        include_str!("../../../../data/color_variants.toml"),
    ),
    (
        "corundum_spinel_chrysoberyl.toml",
        include_str!("../../../../data/color_variants/corundum_spinel_chrysoberyl.toml"),
    ),
    (
        "beryl_topaz_tourmaline_andalusite.toml",
        include_str!("../../../../data/color_variants/beryl_topaz_tourmaline_andalusite.toml"),
    ),
    (
        "garnet_peridot_zircon_benitoite_tanzanite.toml",
        include_str!(
            "../../../../data/color_variants/garnet_peridot_zircon_benitoite_tanzanite.toml"
        ),
    ),
    (
        "quartz_diamond_opal_synthetics_glass.toml",
        include_str!("../../../../data/color_variants/quartz_diamond_opal_synthetics_glass.toml"),
    ),
    (
        "diamond.toml",
        include_str!("../../../../data/color_variants/diamond.toml"),
    ),
    (
        "nanosital.toml",
        include_str!("../../../../data/color_variants/nanosital.toml"),
    ),
];

/// No variant source line repeats the placeholder text of an uncited band.
#[test]
fn no_variant_source_line_uses_the_placeholder() {
    for (name, src) in FILES {
        assert!(!src.contains("no primary source on file"), "{name}");
    }
}

pub(super) fn variant(material: &str, key: &str) -> ColorVariant {
    built_in_variants(material)
        .into_iter()
        .find(|v| v.key == key)
        .unwrap_or_else(|| panic!("no built-in variant {key} of {material}"))
}

fn estimated(v: &ColorVariant) -> bool {
    matches!(
        v.provenance,
        VariantProvenance::BuiltIn {
            estimated: true,
            ..
        }
    )
}

/// Asserts that two entries hold the same numbers, label, unit, width and estimate flag.
fn assert_same_entry(a: &ColorVariant, b: &ColorVariant) {
    let what = format!("{} against {}", a.key, b.key);
    assert_eq!(a.label, b.label, "{what}: label");
    assert_eq!(a.unit, b.unit, "{what}: unit");
    assert_eq!(
        a.reference_path_mm.to_bits(),
        b.reference_path_mm.to_bits(),
        "{what}: stone width"
    );
    assert_eq!(a.absorption, b.absorption, "{what}: tensor");
    assert_eq!(estimated(a), estimated(b), "{what}: estimate flag");
}

/// Heliodor, Red Beryl and Goshenite are stored once per beryl host (emerald, aquamarine,
/// morganite) and the entries stay equal, so one of them cannot be edited alone.
#[test]
fn the_beryl_variety_entries_are_equal_in_every_host() {
    for name in ["heliodor", "red_beryl", "goshenite"] {
        let emerald = variant("Emerald", &format!("emerald.{name}"));
        for (material, slug) in [("Aquamarine", "aquamarine"), ("Morganite", "morganite")] {
            assert_same_entry(&emerald, &variant(material, &format!("{slug}.{name}")));
        }
    }
}

/// The five colorant glasses are stored for N-BK7 and for F2 and the two entries of each
/// colorant stay equal (the colorant bands do not depend on the host glass).
#[test]
fn the_glass_colorant_entries_are_equal_in_both_glasses() {
    for name in ["co_blue", "cr_green", "mn_purple", "se_ruby", "se_pink"] {
        assert_same_entry(
            &variant("Glass (N-BK7)", &format!("glass__n_bk7_.{name}")),
            &variant("Glass (F2)", &format!("glass__f2_.{name}")),
        );
    }
}

/// No corundum-file entry repeats one of its source lines.
#[test]
fn no_corundum_entry_repeats_a_source_line() {
    let (_, src) = FILES[1];
    let entries = data::parse(src).expect("the corundum file parses");
    assert_ne!(entries.len(), 0, "the corundum file has entries");
    for entry in entries {
        let VariantProvenance::BuiltIn { sources, .. } = &entry.provenance else {
            panic!("{} is not a built-in entry", entry.key);
        };
        for (i, line) in sources.iter().enumerate() {
            assert!(
                !sources[..i].contains(line),
                "{}: source line repeated: {line}",
                entry.key
            );
        }
    }
}

/// The reader accepts CRLF text, which a user's own file may have: every data file parses
/// to the same entries from LF and from CRLF text. The shipped files have LF endings (see
/// `the_shipped_data_files_are_lf_with_float_literals`).
#[test]
fn every_variant_file_reads_lf_and_crlf_text_alike() {
    for (name, src) in FILES {
        let lf = src.replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        let from_lf = data::parse(&lf).unwrap_or_else(|e| panic!("{name} as LF: {e}"));
        let from_crlf = data::parse(&crlf).unwrap_or_else(|e| panic!("{name} as CRLF: {e}"));
        assert_eq!(from_lf, from_crlf, "{name}");
        assert_eq!(from_lf, data::parse(src).expect("as shipped"), "{name}");
    }
}

/// The reader accepts an integer literal for a float field (`width_nm = 120`), which a
/// user's own file may have, and reads it as the float of the same value. The shipped files
/// write floats (see `the_shipped_data_files_are_lf_with_float_literals`).
#[test]
fn integer_literals_read_as_floats() {
    let entry = |center: &str, width: &str| {
        format!(
            "data_version = 1\n[[variant]]\nmaterial = \"Diamond\"\nkey = \"diamond.integer\"\n\
             label = \"Integer\"\nunit = \"per_mm\"\nreference_path_mm = 7.0\nestimated = true\n\
             sources = [\"Built from published band positions.\"]\n\
             [variant.absorption]\npleochroic = false\n\
             o_ray = [{{ center_nm = {center}, width_nm = {width}, peak = 0.1, shape = \"energy\" }}]\n\
             e_ray = [{{ center_nm = {center}, width_nm = {width}, peak = 0.1, shape = \"energy\" }}]\n"
        )
    };
    let from_integers = data::parse(&entry("385", "1000")).expect("integer literals parse");
    let from_floats = data::parse(&entry("385.0", "1000.0")).expect("float literals parse");
    assert_eq!(from_integers, from_floats);
    let band = &from_integers[0].absorption.o_ray[0];
    assert_eq!(band.width_nm.to_bits(), 1000.0_f32.to_bits());
    assert_eq!(band.center_nm.to_bits(), 385.0_f32.to_bits());
}
