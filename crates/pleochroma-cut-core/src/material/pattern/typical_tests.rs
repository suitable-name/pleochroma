//! Tests of the typical color zoning of the species.

use super::{
    ColorPattern, ColorRef, MAX_PATTERN_ZONES, OwnColor, PATTERN_BASE_FORMAT_VERSION,
    PATTERN_FORMAT_VERSION, PatternAxis, PatternColor, PatternZone, TemplateId, TypicalPattern,
    ZoneColor, apply_color_pattern, decode_pattern, encode_pattern, template, test_support::filled,
    typical_index, typical_patterns,
};
use glam::DVec3;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::{
        AbsorptionUnit, GemMaterial,
        variants::{ColorVariant, VariantProvenance, built_in_variants},
    },
    zoning::ZoneShape,
};
use std::f64::consts::{FRAC_PI_3, TAU};

/// Stone colors the entries are built from: a blue, a pale, a yellow, a pink, a green and a
/// colorless one.
const OWN_COLORS: [[f64; 3]; 6] = [
    [40.0, 45.0, 265.0],
    [85.0, 12.0, 250.0],
    [80.0, 60.0, 90.0],
    [60.0, 35.0, 0.0],
    [55.0, 35.0, 140.0],
    [95.0, 0.0, 0.0],
];

const SPECIES: [&str; 11] = [
    "Sapphire",
    "Ruby",
    "Emerald",
    "Aquamarine",
    "Morganite",
    "Tourmaline",
    "Amethyst",
    "Citrine",
    "Ametrine",
    "Fluorite",
    "Topaz",
];

fn ids(name: &str) -> Vec<TemplateId> {
    typical_patterns(name)
        .iter()
        .map(|entry| entry.template)
        .collect()
}

fn single_lch(pattern: &ColorPattern, zone: usize) -> [f64; 3] {
    match &pattern.zone(zone).expect("zone").color {
        PatternColor::Single(color) => color.lch,
        other => panic!("a typical pattern without variants has one color per zone: {other:?}"),
    }
}

fn follows() -> PatternAxis {
    PatternAxis::FollowsCrystalAxis
}

/// `entry` built without variants for a stone with one color, `own`, in every direction.
fn built(entry: &TypicalPattern, own: [f64; 3], axis: PatternAxis) -> ColorPattern {
    (entry.build)(&OwnColor::single(own), &[], axis)
}

#[test]
fn every_built_in_species_resolves_to_its_typical_list() {
    use TemplateId::{
        Banded, Bicolor, ColorBand, CoreAndRim, HexagonalBanding, PartiColor, ReverseWatermelon,
        Sectors, Split, Tricolor, Watermelon,
    };
    let expected: [(&str, &[TemplateId]); 8] = [
        ("Sapphire", &[HexagonalBanding, PartiColor, ColorBand]),
        ("Ruby", &[HexagonalBanding]),
        ("Emerald", &[HexagonalBanding, CoreAndRim]),
        (
            "Tourmaline",
            &[Watermelon, ReverseWatermelon, Bicolor, Tricolor],
        ),
        ("Amethyst", &[Sectors, Split]),
        ("Citrine", &[Sectors, Split]),
        ("Ametrine", &[Split, Sectors]),
        ("Topaz", &[Bicolor]),
    ];
    // The other beryls have no six-sided color bands, only a core and a rim.
    let beryls = ["Aquamarine", "Morganite", "Heliodor", "Beryl"];
    let none: &[TemplateId] = &[];
    let mut resolved = 0;
    for material in GemMaterial::all_materials() {
        let name = material.name.as_str();
        let want: &[TemplateId] = if beryls.contains(&name) {
            &[CoreAndRim]
        } else {
            expected
                .iter()
                .find(|(species, _)| *species == name)
                .map_or(none, |(_, list)| *list)
        };
        assert_eq!(ids(name), want, "{name}");
        resolved += usize::from(!want.is_empty());
    }
    // Sapphire, Ruby, Emerald, Aquamarine, Morganite, Tourmaline, Amethyst, Citrine, Ametrine,
    // Topaz: the built-in table has no Fluorite or Heliodor.
    assert_eq!(resolved, 10);
    // The names that are not in the table resolve too (a custom material of that name).
    assert_eq!(ids("fluorite"), [Banded, Tricolor]);
    assert_eq!(ids("Heliodor"), [CoreAndRim]);
    assert_eq!(ids("Goshenite"), [CoreAndRim]);
}

#[test]
fn matching_ignores_case_and_surrounding_space_and_never_guesses() {
    assert_eq!(ids("  SAPPHIRE "), ids("Sapphire"));
    assert_ne!(ids("sapphire"), [] as [TemplateId; 0]);
    for name in [
        "",
        "Diamond",
        "My Sapphire",
        "Blue Sapphire",
        "Glass (N-BK7)",
        "Spinel",
    ] {
        assert!(typical_patterns(name).is_empty(), "{name}");
    }
}

#[test]
fn the_entries_of_a_species_are_distinct_and_named_after_their_template() {
    for name in SPECIES {
        let list = typical_patterns(name);
        for (index, entry) in list.iter().enumerate() {
            assert_eq!(entry.label, entry.template.label(), "{name}");
            assert!(
                list[index + 1..]
                    .iter()
                    .all(|other| other.template != entry.template),
                "{name}: {} twice",
                entry.label
            );
            assert_eq!(typical_index(name, Some(entry.template)), Some(index));
        }
        assert_eq!(typical_index(name, None), None);
    }
    // A template the species does not list is not "from" an entry.
    assert_eq!(
        typical_index("Sapphire", Some(TemplateId::Watermelon)),
        None
    );
    assert_eq!(typical_index("Diamond", Some(TemplateId::Bicolor)), None);
}

#[test]
fn every_typical_pattern_validates_for_stones_of_any_color() {
    for name in SPECIES {
        for entry in typical_patterns(name) {
            for own in OWN_COLORS {
                for axis in [follows(), PatternAxis::TABLE_NORMAL, PatternAxis::ACROSS] {
                    let pattern = built(entry, own, axis);
                    let context = format!("{name} / {} / {own:?}", entry.label);
                    assert_eq!(pattern.template, Some(entry.template), "{context}");
                    assert_eq!(pattern.axis, axis, "{context}");
                    assert_eq!(pattern.version, PATTERN_BASE_FORMAT_VERSION, "{context}");
                    assert!(pattern.relative_to_stone, "{context}");
                    assert!(
                        (1..=MAX_PATTERN_ZONES).contains(&pattern.zones.len()),
                        "{context}"
                    );
                    assert!(
                        !pattern.unsolved_colors().is_empty(),
                        "{context}: the colors are for the application to solve"
                    );
                    for index in 0..=pattern.zones.len() {
                        let [l, c, h] = single_lch(&pattern, index);
                        assert!(
                            (0.0..=100.0).contains(&l)
                                && (0.0..=100.0).contains(&c)
                                && (0.0..360.0).contains(&h),
                            "{context}: zone {index} {l} {c} {h}"
                        );
                    }
                    let zoned = filled(pattern)
                        .to_zoned()
                        .unwrap_or_else(|error| panic!("{context}: {error}"))
                        .unwrap_or_else(|| panic!("{context}: no zones"));
                    assert_eq!(zoned.validate(), Ok(()), "{context}");
                    assert_eq!(zoned.follows_axis, axis.follows_crystal_axis(), "{context}");
                }
            }
        }
    }
}

/// Whether some part of `shape` lies in the stone: the cube of half a unit around the center.
fn touches_stone(shape: &ZoneShape) -> bool {
    match shape {
        ZoneShape::HalfSpace { offset, .. } => offset.abs() < 0.5,
        ZoneShape::Slab {
            offset_min,
            offset_max,
            ..
        } => *offset_min < 0.5 && *offset_max > -0.5,
        ZoneShape::CoaxialCylinder { r_in, .. } | ZoneShape::CoaxialPrism { r_in, .. } => {
            *r_in < 0.5
        }
        ZoneShape::Sector { .. } => true,
        ZoneShape::MeshShell { .. } => false,
    }
}

#[test]
fn the_zones_of_every_typical_pattern_reach_into_a_unit_wide_stone() {
    for name in SPECIES {
        for entry in typical_patterns(name) {
            let pattern = built(entry, OWN_COLORS[0], follows());
            for zone in &pattern.zones {
                assert!(
                    touches_stone(&zone.shape),
                    "{name} / {} / {}: {:?}",
                    entry.label,
                    zone.name,
                    zone.shape
                );
            }
        }
    }
}

#[test]
fn hexagonal_banding_is_three_concentric_hexagonal_shells_in_the_stronger_own_hue() {
    for name in ["Sapphire", "Ruby", "Emerald"] {
        let entry = &typical_patterns(name)[0];
        assert_eq!(entry.template, TemplateId::HexagonalBanding);
        let own = [40.0, 45.0, 265.0];
        let pattern = built(entry, own, follows());
        assert_eq!(pattern.zones.len(), 3, "{name}");
        let mut outer_before = 0.0;
        for zone in &pattern.zones {
            let ZoneShape::CoaxialPrism {
                axis_dir,
                n_sides,
                r_in,
                r_out,
                ..
            } = zone.shape
            else {
                panic!("{name}: {} is not a prism", zone.name);
            };
            assert_eq!((n_sides, axis_dir), (6, DVec3::Y), "{name}");
            assert!(
                r_in > outer_before,
                "{name}: shells overlap or touch the axis"
            );
            assert!(r_out > r_in && r_out <= 0.5, "{name}: {r_in} {r_out}");
            outer_before = r_out;
        }
        let index = pattern.zones.len();
        let body = single_lch(&pattern, 0);
        for shell in 1..=index {
            let strong = single_lch(&pattern, shell);
            assert!((strong[2] - own[2]).abs() < 1e-9 && (body[2] - own[2]).abs() < 1e-9);
            assert!(strong[1] > own[1], "stronger = more chroma than the stone");
            assert!(strong[0] < own[0], "stronger = darker than the stone");
            assert!(body[0] > own[0] && body[1] < own[1], "the body is paler");
        }
    }
}

#[test]
fn a_parti_color_sapphire_has_a_hexagonal_core_in_its_own_color_and_a_yellow_rim() {
    let entry = &typical_patterns("Sapphire")[1];
    let own = [40.0, 45.0, 265.0];
    let pattern = built(entry, own, follows());
    assert_eq!(single_lch(&pattern, 1), own);
    assert_eq!(single_lch(&pattern, 0), [80.0, 60.0, 90.0]);
    assert!(matches!(
        pattern.zones[0].shape,
        ZoneShape::CoaxialPrism {
            n_sides: 6,
            r_in,
            r_out,
            ..
        } if r_in == 0.0 && r_out > 0.0 && r_out <= 0.5
    ));
    // A yellow sapphire keeps its yellow in the core and gets a blue rim instead.
    let yellow = [80.0, 60.0, 90.0];
    let pattern = built(entry, yellow, follows());
    assert_eq!(single_lch(&pattern, 1), yellow);
    assert!(
        (single_lch(&pattern, 0)[2] - 265.0).abs() < 1.0,
        "the rim is blue"
    );
}

#[test]
fn a_color_band_runs_along_the_axis_and_sits_off_center() {
    let entry = &typical_patterns("Sapphire")[2];
    let own = [40.0, 45.0, 265.0];
    let pattern = built(entry, own, follows());
    assert_eq!(pattern.zones.len(), 1);
    let ZoneShape::Slab {
        normal,
        offset_min,
        offset_max,
    } = pattern.zones[0].shape
    else {
        panic!("the band is a slab");
    };
    assert_eq!(normal.dot(DVec3::Y), 0.0, "the band contains the c axis");
    assert!(offset_min > 0.0, "off center");
    assert!(offset_max > offset_min && offset_max <= 0.5);
    assert_eq!(single_lch(&pattern, 0), own);
    assert!(single_lch(&pattern, 1)[1] > own[1], "the band is stronger");
}

#[test]
fn a_beryl_has_a_stronger_hexagonal_core_in_a_paler_rim() {
    assert_eq!(
        typical_patterns("Emerald")[1].template,
        TemplateId::CoreAndRim
    );
    let entry = &typical_patterns("Aquamarine")[0];
    assert_eq!(entry.template, TemplateId::CoreAndRim);
    let own = [75.0, 30.0, 220.0];
    let pattern = built(entry, own, follows());
    assert!(matches!(
        pattern.zones[0].shape,
        ZoneShape::CoaxialPrism { n_sides: 6, r_in, .. } if r_in == 0.0
    ));
    assert!(single_lch(&pattern, 1)[1] > own[1]);
    assert!(single_lch(&pattern, 0)[1] < own[1]);
}

#[test]
fn a_tourmaline_keeps_its_own_pink_or_green_and_adds_the_other() {
    let list = typical_patterns("Tourmaline");
    let green = [55.0, 35.0, 140.0];
    let pink = [60.0, 35.0, 0.0];
    let blue = [40.0, 45.0, 265.0];
    // Watermelon: green rim (base), pink core.
    let watermelon = &list[0];
    let pattern = built(watermelon, blue, follows());
    assert_eq!(
        (single_lch(&pattern, 0), single_lch(&pattern, 1)),
        (green, pink)
    );
    let own_green = [48.0, 40.0, 150.0];
    let pattern = built(watermelon, own_green, follows());
    assert_eq!(
        single_lch(&pattern, 0),
        own_green,
        "a green stone keeps its rim"
    );
    assert_eq!(single_lch(&pattern, 1), pink);
    let own_pink = [58.0, 42.0, 350.0];
    let pattern = built(watermelon, own_pink, follows());
    assert_eq!(
        single_lch(&pattern, 1),
        own_pink,
        "a pink stone keeps its core"
    );
    assert_eq!(single_lch(&pattern, 0), green);
    // Reverse Watermelon swaps them.
    let pattern = built(&list[1], blue, follows());
    assert_eq!(
        (single_lch(&pattern, 0), single_lch(&pattern, 1)),
        (pink, green)
    );
    // Bicolor splits along the axis: the half space's normal is the pattern axis.
    let pattern = built(&list[2], blue, follows());
    assert!(matches!(
        pattern.zones[0].shape,
        ZoneShape::HalfSpace { normal, .. } if normal == DVec3::Y
    ));
    // Tricolor stacks two outer layers across the axis: half spaces that run on to the tips.
    let pattern = built(&list[3], blue, follows());
    assert_eq!(pattern.zones.len(), 2);
    assert!(matches!(
        pattern.zones[0].shape,
        ZoneShape::HalfSpace { normal, .. } if normal == DVec3::Y
    ));
    assert!(matches!(
        pattern.zones[1].shape,
        ZoneShape::HalfSpace { normal, .. } if normal == DVec3::NEG_Y
    ));
}

#[test]
fn a_hue_in_the_signed_convention_is_read_like_the_same_hue_in_the_unsigned_one() {
    // A pink stone, 350 degrees, written as -10: it keeps its core like the unsigned one.
    let unsigned = built(
        &typical_patterns("Tourmaline")[0],
        [58.0, 42.0, 350.0],
        follows(),
    );
    let signed = built(
        &typical_patterns("Tourmaline")[0],
        [58.0, 42.0, -10.0],
        follows(),
    );
    assert_eq!(single_lch(&signed, 1), [58.0, 42.0, -10.0]);
    assert_eq!(single_lch(&signed, 0), single_lch(&unsigned, 0));
}

#[test]
fn quartz_sectors_are_three_wedges_of_sixty_degrees() {
    for (name, wedge_hue) in [("Amethyst", 265.0), ("Ametrine", 305.0)] {
        let entry = typical_patterns(name)
            .iter()
            .find(|entry| entry.template == TemplateId::Sectors)
            .expect("sectors");
        let own = [40.0, 45.0, 265.0];
        let pattern = built(entry, own, follows());
        assert_eq!(pattern.zones.len(), 3, "{name}");
        for (k, zone) in pattern.zones.iter().enumerate() {
            let ZoneShape::Sector {
                axis_dir,
                angle_from,
                angle_to,
                ..
            } = zone.shape
            else {
                panic!("{name}: {} is not a sector", zone.name);
            };
            assert_eq!(axis_dir, DVec3::Y);
            assert!((angle_to - angle_from - FRAC_PI_3).abs() < 1e-12, "{name}");
            let start = TAU / 3.0 * f64::from(u8::try_from(k).expect("small"));
            assert!((angle_from - start).abs() < 1e-12, "{name}: {k}");
            assert!(
                (single_lch(&pattern, k + 1)[2] - wedge_hue).abs() < 1e-9,
                "{name}"
            );
        }
    }
    // Amethyst: own hue on a paler body.
    let pattern = built(
        &typical_patterns("Amethyst")[0],
        [48.0, 42.0, 305.0],
        follows(),
    );
    assert!(single_lch(&pattern, 0)[1] < single_lch(&pattern, 1)[1]);
}

#[test]
fn ametrine_splits_in_purple_and_yellow_and_amethyst_in_strong_and_pale() {
    let pattern = built(
        &typical_patterns("Ametrine")[0],
        [95.0, 0.0, 0.0],
        follows(),
    );
    assert_eq!(pattern.template, Some(TemplateId::Split));
    // The seeds: a deeper purple and a softer, more golden yellow.
    assert_eq!(single_lch(&pattern, 0), [46.0, 45.0, 305.0]);
    assert_eq!(single_lch(&pattern, 1), [84.0, 58.0, 85.0]);
    // Plain citrine is not zoned in purple and yellow (its own-hue zoning is pinned below).
    let own = [48.0, 42.0, 305.0];
    let pattern = built(&typical_patterns("Amethyst")[1], own, follows());
    assert_eq!(single_lch(&pattern, 1), own);
    assert!(single_lch(&pattern, 0)[0] > own[0]);
}

/// A citrine zones in its own hue (sectors and a split, the amethyst builders), never in
/// the purple of an amethyst or ametrine seed.
#[test]
fn citrine_zones_in_its_own_hue_never_in_purple() {
    assert_eq!(
        ids("Citrine"),
        [TemplateId::Sectors, TemplateId::Split],
        "the typical list of Citrine"
    );
    let own = [84.0, 58.0, 85.0];
    for entry in typical_patterns("Citrine") {
        let pattern = built(entry, own, follows());
        let mut lches = Vec::new();
        let mut index = 0;
        while pattern.zone(index).is_some() {
            lches.push(single_lch(&pattern, index));
            index += 1;
        }
        assert!(lches.len() >= 2, "{:?}", entry.template);
        for lch in &lches {
            assert!(
                (lch[2] - own[2]).abs() < 1e-9,
                "{:?}: {lch:?}",
                entry.template
            );
            assert_ne!(*lch, [46.0, 45.0, 305.0], "{:?}", entry.template);
        }
        assert!(
            lches.contains(&own),
            "{:?}: the stone's own color is one zone",
            entry.template
        );
        assert!(
            lches
                .iter()
                .any(|lch| *lch != own && (lch[1] < own[1] || lch[0] > own[0])),
            "{:?}: the other zone is paler",
            entry.template
        );
    }
}

/// A hue in the -180 to 180 convention is the same hue as its 0 to 360 form, so a pinkish
/// stone of hue -40 (= 320) stays the pink half of a tourmaline and is not replaced by the preset.
#[test]
fn a_negative_hue_picks_the_same_tourmaline_half_as_its_positive_form() {
    let entry = typical_patterns("Tourmaline")
        .iter()
        .find(|entry| entry.template == TemplateId::Bicolor)
        .expect("tourmaline has a bicolor entry");
    for hue in [320.0, 350.0, 10.0] {
        let positive = [55.0, 35.0, hue];
        let negative = [55.0, 35.0, hue - 360.0];
        let keeps = |own: [f64; 3]| {
            let pattern = built(entry, own, follows());
            (0..2).any(|zone| single_lch(&pattern, zone) == own)
        };
        assert!(keeps(positive), "hue {hue} keeps the stone's own color");
        assert!(
            keeps(negative),
            "hue {} keeps the stone's own color",
            hue - 360.0
        );
    }
}

#[test]
fn fluorite_bands_across_the_axis_and_topaz_is_own_hue_over_near_colorless() {
    let own = [45.0, 40.0, 300.0];
    let pattern = built(&typical_patterns("Fluorite")[0], own, follows());
    assert_eq!(pattern.zones.len(), 4);
    assert!(
        pattern
            .zones
            .iter()
            .all(|zone| matches!(zone.shape, ZoneShape::Slab { normal, .. } if normal == DVec3::Y))
    );
    assert!(single_lch(&pattern, 0)[1] < own[1]);
    let pattern = built(&typical_patterns("Topaz")[0], own, follows());
    assert_eq!(single_lch(&pattern, 1), own);
    assert!(single_lch(&pattern, 0)[1] <= 4.0 && single_lch(&pattern, 0)[0] > 90.0);
}

#[test]
fn the_typical_only_templates_build_for_a_blue_sapphire_and_stay_out_of_the_generic_list() {
    for id in TemplateId::TYPICAL_ONLY {
        assert!(!TemplateId::ALL.contains(&id), "{}", id.label());
        let pattern = template(id, PatternAxis::TABLE_NORMAL);
        assert_eq!(pattern.template, Some(id));
        assert_ne!(pattern.zones, [] as [PatternZone; 0]);
        assert!(pattern.relative_to_stone);
    }
}

#[test]
fn patterns_written_before_the_typical_templates_still_load_and_the_new_ones_round_trip() {
    // The stored template names are unchanged.
    for id in TemplateId::ALL {
        let text = encode_pattern(&template(id, PatternAxis::TABLE_NORMAL)).expect("encodes");
        assert!(
            text.contains(&format!("\"template\":\"{id:?}\"")),
            "{}: {text}",
            id.label()
        );
        assert_eq!(decode_pattern(&text).expect("decodes").template, Some(id));
    }
    // The layout of the text did not move either: the version and the template lead it.
    let text = encode_pattern(&template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL))
        .expect("encodes");
    assert!(
        text.starts_with(r#"{"version":1,"template":"Watermelon","base":"#),
        "{text}"
    );
    // The typical-only ones round trip by name.
    for id in TemplateId::TYPICAL_ONLY {
        let pattern = template(id, follows());
        let text = encode_pattern(&pattern).expect("encodes");
        assert!(text.contains(&format!("\"template\":\"{id:?}\"")), "{text}");
        assert_eq!(decode_pattern(&text).expect("decodes"), pattern);
    }
    // Every typical pattern survives the codec too.
    for name in SPECIES {
        for entry in typical_patterns(name) {
            let pattern = built(entry, OWN_COLORS[0], follows());
            let text = encode_pattern(&pattern).expect("encodes");
            assert_eq!(decode_pattern(&text).expect("decodes"), pattern);
        }
    }
}

#[test]
fn a_pattern_made_for_a_stone_turns_with_its_crystal_axis() {
    for name in SPECIES {
        // A cubic species has no Crystal Axis: its bands stand upright in the stone instead.
        let want = if name == "Fluorite" {
            PatternAxis::ACROSS
        } else {
            follows()
        };
        for entry in typical_patterns(name) {
            let pattern = entry.for_stone(OWN_COLORS[0], &[]);
            assert_eq!(pattern.axis, want, "{name}");
            assert_eq!(entry.axis, want, "{name}");
            assert_eq!(pattern, built(entry, OWN_COLORS[0], want), "{name}");
        }
    }
}

#[test]
fn fluorite_bands_stand_upright_so_they_show_face_up() {
    for entry in typical_patterns("Fluorite") {
        let frame = entry.for_stone(OWN_COLORS[0], &[]).axis.frame();
        // The layers are across the pattern axis; that axis lies in the table plane, so every
        // layer boundary contains the table normal.
        let axis = frame.direction(glam::DVec3::Y);
        assert!(axis.y.abs() < 1e-12, "{}: {axis:?}", entry.label);
    }
}

mod variants;
