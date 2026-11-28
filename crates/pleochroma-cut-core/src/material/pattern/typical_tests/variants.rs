//! Tests of the typical patterns with color variants and of the pleochroic stones.

use super::*;

/// A pleochroic per-millimeter variant of `material` under `key`.
fn variant(material: &str, key: &str, peak: f32) -> ColorVariant {
    ColorVariant {
        key: key.to_owned(),
        label: "Test".to_owned(),
        material: material.to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(540.0, 40.0, peak)],
            vec![AbsorptionBand::new(600.0, 50.0, peak * 0.5)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
        provenance: VariantProvenance::User,
    }
}

/// The built-in `sapphire.yellow` variant (per millimeter, pleochroic).
fn sapphire_yellow() -> ColorVariant {
    built_in_variants("Sapphire")
        .into_iter()
        .find(|variant| variant.key == "sapphire.yellow")
        .expect("the data file lists the yellow sapphire")
}

fn variant_key(pattern: &ColorPattern, zone: usize) -> Option<String> {
    pattern
        .zone(zone)
        .expect("zone")
        .color
        .variant_key()
        .map(str::to_owned)
}

#[test]
fn a_parti_color_sapphire_takes_the_yellow_variant_for_its_rim() {
    let yellow = sapphire_yellow();
    let entry = &typical_patterns("Sapphire")[1];
    let own = [40.0, 45.0, 265.0];
    let pattern = entry.for_stone(own, std::slice::from_ref(&yellow));
    // The rim (the base zone) is the yellow variant, the blue core stays the stone's own color.
    assert_eq!(variant_key(&pattern, 0).as_deref(), Some("sapphire.yellow"));
    assert_eq!(single_lch(&pattern, 1), own);
    assert_eq!(pattern.version, PATTERN_FORMAT_VERSION);
    assert_eq!(
        pattern.unsolved_colors(),
        [crate::material::pattern::ColorRef {
            zone: 1,
            slot: crate::material::pattern::ColorSlot::Single
        }],
        "the variant is solved by construction, only the core still has to be solved"
    );
    // Once the core is solved the pattern renders, and the rim's tensor is the variant's.
    let pattern = filled(pattern);
    let zoned = pattern.to_zoned().expect("valid").expect("zones");
    assert_eq!(zoned.base.tensor, yellow.absorption);
    assert!(zoned.base.tensor.is_pleochroic);
    let host = apply_color_pattern(GemMaterial::sapphire(), &pattern, 7.0).expect("applies");
    assert_eq!(host.absorption_unit, AbsorptionUnit::PerMm);

    // Without the variant the rim is the `[L*, C*, h]` seed, and the version stays the first.
    let plain = entry.for_stone(own, &[]);
    assert_eq!(single_lch(&plain, 0), [80.0, 60.0, 90.0]);
    assert_eq!(plain.version, PATTERN_BASE_FORMAT_VERSION);
    // A variant of another key is not picked.
    let other = variant("Sapphire", "sapphire.other", 0.1);
    assert_eq!(
        entry.for_stone(own, &[other]),
        plain,
        "only the table's keys are used"
    );
}

#[test]
fn a_parti_color_rim_prefers_the_golden_yellow_and_a_yellow_core_keeps_the_yellow() {
    // The Yellow variant over a thin rim reads a faint cream. The Golden Yellow (the same
    // h.-Fe3+ spectrum, three times as dense) is the rim's first choice, Yellow its fallback.
    let yellow = sapphire_yellow();
    let golden = built_in_variants("Sapphire")
        .into_iter()
        .find(|variant| variant.key == "sapphire.golden_yellow")
        .expect("the data file lists the golden yellow sapphire");
    let entry = &typical_patterns("Sapphire")[1];
    let pattern = entry.for_stone([40.0, 45.0, 265.0], &[yellow.clone(), golden.clone()]);
    assert_eq!(
        variant_key(&pattern, 0).as_deref(),
        Some("sapphire.golden_yellow")
    );
    // A yellow stone's core is still the Yellow variant (its own color), not the rim's yellow.
    let blue = variant("Sapphire", "sapphire.default", 0.2);
    let pattern = entry.for_stone([80.0, 60.0, 90.0], &[yellow, golden, blue]);
    assert_eq!(variant_key(&pattern, 1).as_deref(), Some("sapphire.yellow"));
}

#[test]
fn a_yellow_sapphire_gets_the_yellow_variant_in_its_core_and_a_blue_rim_from_the_blue_variant() {
    let yellow = sapphire_yellow();
    let blue = variant("Sapphire", "sapphire.default", 0.2);
    let entry = &typical_patterns("Sapphire")[1];
    let own_yellow = [80.0, 60.0, 90.0];
    let pattern = entry.for_stone(own_yellow, &[yellow, blue]);
    assert_eq!(
        variant_key(&pattern, 0).as_deref(),
        Some("sapphire.default")
    );
    assert_eq!(variant_key(&pattern, 1).as_deref(), Some("sapphire.yellow"));
    assert!(
        pattern.unsolved_colors().is_empty(),
        "both zones are variants"
    );
    pattern.to_zoned().expect("valid").expect("zones");
}

#[test]
fn a_tourmaline_takes_rubellite_and_verdelite_variants_where_it_has_them() {
    let rubellite = variant("Tourmaline", "tourmaline.rubellite", 0.3);
    let verdelite = variant("Tourmaline", "tourmaline.verdelite", 0.2);
    let both = [rubellite.clone(), verdelite];
    let list = typical_patterns("Tourmaline");
    let blue = [40.0, 45.0, 265.0];
    // Watermelon: the green rim (base) is verdelite, the pink core rubellite.
    let pattern = list[0].for_stone(blue, &both);
    assert_eq!(
        variant_key(&pattern, 0).as_deref(),
        Some("tourmaline.verdelite")
    );
    assert_eq!(
        variant_key(&pattern, 1).as_deref(),
        Some("tourmaline.rubellite")
    );
    assert_eq!(pattern.unsolved_colors(), [] as [ColorRef; 0]);
    assert_eq!(pattern.version, PATTERN_FORMAT_VERSION);
    // Reverse Watermelon swaps them, Tricolor keeps the pale middle as a seed.
    let reverse = list[1].for_stone(blue, &both);
    assert_eq!(
        variant_key(&reverse, 0).as_deref(),
        Some("tourmaline.rubellite")
    );
    let tricolor = list[3].for_stone(blue, &both);
    assert_eq!(tricolor.base.color.variant_key(), None);
    assert_eq!(single_lch(&tricolor, 0), [90.0, 8.0, 90.0]);
    // A green stone keeps its own green as the rim and only takes the rubellite for the core.
    let own_green = [48.0, 40.0, 150.0];
    let pattern = list[0].for_stone(own_green, &both);
    assert_eq!(single_lch(&pattern, 0), own_green);
    assert_eq!(
        variant_key(&pattern, 1).as_deref(),
        Some("tourmaline.rubellite")
    );
    // With only the rubellite, the green rim stays the seed.
    let pattern = list[0].for_stone(blue, &[rubellite]);
    assert_eq!(single_lch(&pattern, 0), [55.0, 35.0, 140.0]);
}

#[test]
fn an_ametrine_takes_amethyst_and_citrine_variants_where_it_has_them() {
    let amethyst = variant("Ametrine", "ametrine.amethyst", 0.3);
    let citrine = variant("Ametrine", "ametrine.citrine", 0.2);
    let both = [amethyst, citrine];
    let list = typical_patterns("Ametrine");
    let split = list[0].for_stone([95.0, 0.0, 0.0], &both);
    assert_eq!(variant_key(&split, 0).as_deref(), Some("ametrine.amethyst"));
    assert_eq!(variant_key(&split, 1).as_deref(), Some("ametrine.citrine"));
    let sectors = list[1].for_stone([95.0, 0.0, 0.0], &both);
    assert_eq!(
        variant_key(&sectors, 0).as_deref(),
        Some("ametrine.citrine")
    );
    for zone in 1..=3 {
        assert_eq!(
            variant_key(&sectors, zone).as_deref(),
            Some("ametrine.amethyst")
        );
    }
    sectors.to_zoned().expect("valid").expect("zones");
}

#[test]
fn typical_patterns_with_variants_survive_the_codec() {
    let both = [
        variant("Tourmaline", "tourmaline.rubellite", 0.3),
        variant("Tourmaline", "tourmaline.verdelite", 0.2),
    ];
    let pattern = typical_patterns("Tourmaline")[0].for_stone([40.0, 45.0, 265.0], &both);
    let text = encode_pattern(&pattern).expect("encodes");
    assert!(text.starts_with(r#"{"version":2,"#), "{text}");
    assert_eq!(decode_pattern(&text).expect("decodes"), pattern);
}

#[test]
fn the_base_lch_is_the_base_zones_color() {
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    assert_eq!(pattern.base_lch(), [55.0, 35.0, 140.0]);
    pattern.set_two_colors(0, true);
    assert_eq!(pattern.base_lch(), [55.0, 35.0, 140.0]);
}

// ---- pleochroic stones ----------------------------------------------------------------------

/// The Along and Across `[L*, C*, h]` of a blue sapphire's directions.
const UNIAXIAL_AXES: [[f64; 3]; 2] = [[33.0, 34.0, 289.0], [54.0, 21.0, 276.0]];
/// The Alpha, Beta and Gamma `[L*, C*, h]` of a biaxial stone.
const BIAXIAL_AXES: [[f64; 3]; 3] = [[45.0, 30.0, 20.0], [60.0, 25.0, 100.0], [35.0, 40.0, 260.0]];

/// The Sapphire's Material Default variant (the first of its list).
fn sapphire_default() -> ColorVariant {
    built_in_variants("Sapphire")
        .into_iter()
        .next()
        .expect("the Material Default comes first")
}

/// The colors of a pattern's zones, base first.
fn zone_colors(pattern: &ColorPattern) -> Vec<&PatternColor> {
    std::iter::once(&pattern.base)
        .chain(&pattern.zones)
        .map(|zone| &zone.color)
        .collect()
}

/// Whether two `[L*, C*, h]` are the same to a thousandth.
fn same_lch(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
}

/// The `[L*, C*, h]` of the Along and Across colors of a two-color zone color.
fn along_across(color: &PatternColor) -> [[f64; 3]; 2] {
    let PatternColor::Dichroic { along, across } = color else {
        panic!("a uniaxial stone's zone has Along and Across colors: {color:?}");
    };
    [along.lch, across.lch]
}

#[test]
fn an_own_color_has_one_to_three_directions_and_a_default() {
    let one = OwnColor::single([40.0, 45.0, 265.0]);
    assert_eq!(one.axes(), [[40.0, 45.0, 265.0]]);
    assert_eq!(one.directions(), 1);
    assert_eq!(one.variant(), None);
    let two = OwnColor::per_axis(&UNIAXIAL_AXES, None);
    assert_eq!((two.directions(), two.lch()), (2, UNIAXIAL_AXES[0]));
    let three = OwnColor::per_axis(&BIAXIAL_AXES, None);
    assert_eq!(three.directions(), 3);
    // More than three directions cannot be told apart: the first three count.
    let many = [
        BIAXIAL_AXES[0],
        BIAXIAL_AXES[1],
        BIAXIAL_AXES[2],
        [10.0, 5.0, 5.0],
    ];
    assert_eq!(OwnColor::per_axis(&many, None).axes(), BIAXIAL_AXES);
    // No direction at all is the default blue sapphire.
    assert_eq!(OwnColor::per_axis(&[], None).axes(), [[40.0, 45.0, 265.0]]);
}

#[test]
fn hexagonal_banding_on_a_sapphire_has_no_single_zone() {
    let default = sapphire_default();
    let own = OwnColor::per_axis(&UNIAXIAL_AXES, Some(PatternColor::from_variant(&default)));
    let entry = &typical_patterns("Sapphire")[0];
    assert_eq!(entry.template, TemplateId::HexagonalBanding);
    let pattern = entry.for_stone_on(&own, std::slice::from_ref(&default));
    let colors = zone_colors(&pattern);
    assert_eq!(colors.len(), 4);
    assert!(
        colors
            .iter()
            .all(|color| !matches!(color, PatternColor::Single(_))),
        "a pleochroic stone has no one-color zone: {colors:?}"
    );
    // The paler body and the stronger growth zones are built direction by direction.
    let [along, across] = along_across(colors[0]);
    assert!(same_lch(along, [65.0, 15.3, 289.0]), "{along:?}");
    assert!(same_lch(across, [75.5, 9.45, 276.0]), "{across:?}");
    for color in &colors[1..] {
        let [along, across] = along_across(color);
        assert!(same_lch(along, [28.05, 44.2, 289.0]), "{along:?}");
        assert!(same_lch(across, [45.9, 27.3, 276.0]), "{across:?}");
    }
    // Two colors per zone still make a version 1 pattern.
    assert_eq!(pattern.version, PATTERN_BASE_FORMAT_VERSION);
    assert_eq!(pattern.unsolved_colors().len(), 8);
    let zoned = filled(pattern).to_zoned().expect("valid").expect("zones");
    assert_eq!(zoned.validate(), Ok(()));
}

#[test]
fn a_typical_pattern_of_a_pleochroic_stone_never_has_a_single_zone() {
    let default = PatternColor::from_variant(&sapphire_default());
    for name in SPECIES {
        for entry in typical_patterns(name) {
            for (axes, directions) in [(&UNIAXIAL_AXES[..], 2), (&BIAXIAL_AXES[..], 3)] {
                for own_variant in [None, Some(default.clone())] {
                    let own = OwnColor::per_axis(axes, own_variant);
                    let pattern = entry.for_stone_on(&own, &[]);
                    let context = format!("{name} / {} / {directions} colors", entry.label);
                    for color in zone_colors(&pattern) {
                        match (color, directions) {
                            (PatternColor::Dichroic { .. }, 2)
                            | (PatternColor::Trichroic { .. }, 3)
                            | (PatternColor::Variant { .. }, _) => {}
                            (other, _) => panic!("{context}: {other:?}"),
                        }
                    }
                    let zoned = filled(pattern)
                        .to_zoned()
                        .unwrap_or_else(|error| panic!("{context}: {error}"))
                        .unwrap_or_else(|| panic!("{context}: no zones"));
                    assert_eq!(zoned.validate(), Ok(()), "{context}");
                }
            }
        }
    }
}

#[test]
fn a_stone_whose_color_is_a_variant_keeps_it_in_the_zones_of_its_own_color() {
    let default = sapphire_default();
    let own = OwnColor::per_axis(&UNIAXIAL_AXES, Some(PatternColor::from_variant(&default)));
    // Color Band: the body is the stone's own variant, only the band is a stronger shade.
    let band = typical_patterns("Sapphire")[2].for_stone_on(&own, &[]);
    assert_eq!(variant_key(&band, 0).as_deref(), Some("sapphire.default"));
    assert!(matches!(band.zones[0].color, PatternColor::Dichroic { .. }));
    assert_eq!(band.version, PATTERN_FORMAT_VERSION);
    // Parti Color: the core is the stone's variant, the rim is a fixed yellow in both directions.
    let parti = typical_patterns("Sapphire")[1].for_stone_on(&own, &[]);
    assert_eq!(variant_key(&parti, 1).as_deref(), Some("sapphire.default"));
    assert_eq!(along_across(&parti.base.color), [[80.0, 60.0, 90.0]; 2]);
}

#[test]
fn a_one_color_stone_builds_the_same_pattern_either_way() {
    let own = [40.0, 45.0, 265.0];
    for name in SPECIES {
        for entry in typical_patterns(name) {
            assert_eq!(
                entry.for_stone_on(&OwnColor::single(own), &[]),
                entry.for_stone(own, &[]),
                "{name}"
            );
        }
    }
    // A stone without pleochroism has one-color zones only.
    let pattern = typical_patterns("Sapphire")[0].for_stone(own, &[]);
    assert!(
        zone_colors(&pattern)
            .iter()
            .all(|color| matches!(color, PatternColor::Single(ZoneColor { .. })))
    );
}
