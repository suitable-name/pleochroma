use super::*;

fn watermelon() -> ColorPattern {
    template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL)
}

/// Choosing Custom after Follows Crystal Axis ends the following, so the Tilt and Turn
/// sliders act on a fixed axis.
#[test]
fn custom_after_follow_becomes_a_fixed_axis() {
    let following = ColorPattern {
        axis: PatternAxis::FollowsCrystalAxis,
        ..watermelon()
    };
    let custom = with_custom_axis(&following).expect("the following ends");
    assert_eq!(custom.axis, PatternAxis::TABLE_NORMAL);
    assert!(!custom.axis.follows_crystal_axis());
    assert_eq!(with_custom_axis(&custom), None);
}

#[test]
fn a_template_keeps_the_axis_and_the_size_rule() {
    let current = ColorPattern {
        axis: PatternAxis::ACROSS,
        ..watermelon()
    };
    let fixed = with_scale_mode(&current, false, 8.0).unwrap();
    let next = with_template(&fixed, TemplateId::CoreAndRim, 8.0, TensorRank::Isotropic);
    assert_eq!(next.axis, PatternAxis::ACROSS);
    assert!(!next.relative_to_stone);
    assert_eq!(next.template, Some(TemplateId::CoreAndRim));
    let radius_mm = 0.3 * 8.0;
    assert!(
        matches!(next.zones[0].shape, ZoneShape::CoaxialCylinder { r_out, .. }
        if (r_out - radius_mm).abs() < 1e-9)
    );
}

#[test]
fn a_typical_pattern_keeps_the_axis_and_the_size_rule_and_is_built_on_the_own_color() {
    use pleochroma_cut_core::material::pattern::typical_patterns;
    let entry = &typical_patterns("Sapphire")[2];
    let own = [40.0, 45.0, 265.0];
    // The default: relative to the stone, the axis of the pattern it replaces.
    let current = ColorPattern {
        axis: PatternAxis::ACROSS,
        ..watermelon()
    };
    let next = with_typical(&current, entry, &OwnColor::single(own), &[], 8.0);
    assert_eq!(next.axis, PatternAxis::ACROSS);
    assert!(next.relative_to_stone);
    assert_eq!(next.template, Some(TemplateId::ColorBand));
    assert_eq!(next.base_lch(), own);
    // A pattern fixed in mm gets the geometry in mm.
    let fixed = with_scale_mode(&current, false, 8.0).unwrap();
    let next = with_typical(&fixed, entry, &OwnColor::single(own), &[], 8.0);
    assert!(!next.relative_to_stone);
    assert!(
        matches!(next.zones[0].shape, ZoneShape::Slab { offset_min, .. }
        if 0.06f64.mul_add(-8.0, offset_min).abs() < 1e-9)
    );
}

#[test]
fn the_uniform_template_keeps_the_base_color() {
    let mut current = watermelon();
    current.base.color = PatternColor::Single(ZoneColor::solved([40.0, 20.0, 10.0], Vec::new()));
    let next = with_template(&current, TemplateId::Uniform, 7.0, TensorRank::Isotropic);
    assert_eq!(next.zones.len(), 0);
    assert_eq!(next.base.color, current.base.color);
}

#[test]
fn a_pattern_holds_four_zones_besides_the_base() {
    let mut pattern = watermelon();
    for _ in 0..3 {
        pattern = add_zone(&pattern, ShapeKind::Slab, 7.0).unwrap().0;
    }
    assert_eq!(pattern.zones.len(), 4);
    assert_eq!(
        add_zone(&pattern, ShapeKind::Slab, 7.0).unwrap_err(),
        ADD_ZONE_HINT
    );
    assert!(duplicate_zone(&pattern, 1, 7.0).is_err());
}

#[test]
fn a_new_zone_has_an_unsolved_color_and_a_fresh_name() {
    let (next, index) = add_zone(&watermelon(), ShapeKind::Sector, 7.0).unwrap();
    assert_eq!(index, 2);
    assert_eq!(next.zones[1].name, "Zone 1");
    assert_eq!(next.unsolved_colors().len(), 3);
}

#[test]
fn a_duplicate_sits_after_the_original_and_is_shifted() {
    let pattern = add_zone(&watermelon(), ShapeKind::HalfSpace, 7.0)
        .unwrap()
        .0;
    let (next, index) = duplicate_zone(&pattern, 2, 7.0).unwrap();
    assert_eq!(index, 3);
    assert_eq!(next.zones[2].name, "Zone 1 Copy");
    assert!(matches!(next.zones[2].shape, ZoneShape::HalfSpace { offset, .. } if offset > 0.1));
    assert!(duplicate_zone(&pattern, 0, 7.0).is_err());
}

#[test]
fn the_base_zone_cannot_be_deleted_or_moved() {
    let pattern = watermelon();
    assert!(delete_zone(&pattern, 0).is_none());
    assert!(move_zone(&pattern, 0, 1).is_none());
    assert_eq!(delete_zone(&pattern, 1).unwrap().zones.len(), 0);
}

#[test]
fn a_reorder_takes_a_zone_to_any_place_and_the_base_stays() {
    let mut pattern = watermelon();
    for _ in 0..2 {
        pattern = add_zone(&pattern, ShapeKind::Slab, 7.0).unwrap().0;
    }
    let names = |pattern: &ColorPattern| -> Vec<String> {
        pattern.zones.iter().map(|z| z.name.clone()).collect()
    };
    let before = names(&pattern);
    assert_eq!(before.len(), 3);
    // The lowest zone goes to the top.
    let (moved, index) = reorder_zone(&pattern, 1, 3).unwrap();
    assert_eq!(index, 3);
    assert_eq!(
        names(&moved),
        [before[1].clone(), before[2].clone(), before[0].clone()]
    );
    // And back down.
    let (back, index) = reorder_zone(&moved, 3, 1).unwrap();
    assert_eq!(index, 1);
    assert_eq!(names(&back), before);
    assert_eq!(back.base, pattern.base);
    // The base, a missing zone and a move to the same place do nothing.
    assert!(reorder_zone(&pattern, 0, 2).is_none());
    assert!(reorder_zone(&pattern, 2, 0).is_none());
    assert!(reorder_zone(&pattern, 1, 4).is_none());
    assert!(reorder_zone(&pattern, 2, 2).is_none());
}

#[test]
fn moving_swaps_neighbors_and_stops_at_the_ends() {
    let pattern = add_zone(&watermelon(), ShapeKind::Slab, 7.0).unwrap().0;
    assert!(move_zone(&pattern, 1, -1).is_none());
    assert!(move_zone(&pattern, 2, 1).is_none());
    let (moved, index) = move_zone(&pattern, 2, -1).unwrap();
    assert_eq!(index, 1);
    assert_eq!(moved.zones[0].name, "Zone 1");
    assert_eq!(moved.zones[1].name, "Core");
}

#[test]
fn a_new_shape_keeps_the_zone_color() {
    let pattern = watermelon();
    let next = change_shape(&pattern, 1, ShapeKind::Cylinder, 7.0).unwrap();
    assert_eq!(kind_of(&next.zones[0].shape), Some(ShapeKind::Cylinder));
    assert_eq!(next.zones[0].color, pattern.zones[0].color);
    assert!(change_shape(&next, 1, ShapeKind::Cylinder, 7.0).is_none());
    assert!(change_shape(&pattern, 0, ShapeKind::Slab, 7.0).is_none());
}

#[test]
fn two_colors_start_as_copies_and_end_as_the_along_color() {
    let pattern = watermelon();
    let two = with_color_form(&pattern, 1, ColorForm::Dichroic).unwrap();
    assert!(matches!(two.zones[0].color, PatternColor::Dichroic { .. }));
    assert!(with_color_form(&two, 1, ColorForm::Dichroic).is_none());
    let one = with_color_form(&two, 1, ColorForm::Single).unwrap();
    assert_eq!(one.zones[0].color, pattern.zones[0].color);
    assert!(with_color_form(&pattern, 9, ColorForm::Single).is_none());
}

#[test]
fn three_colors_make_the_pattern_a_version_two_one_and_going_back_undoes_it() {
    use pleochroma_cut_core::material::pattern::{
        PATTERN_BASE_FORMAT_VERSION, PATTERN_FORMAT_VERSION,
    };
    let pattern = watermelon();
    assert_eq!(pattern.version, PATTERN_BASE_FORMAT_VERSION);
    let three = with_color_form(&pattern, 1, ColorForm::Trichroic).unwrap();
    assert!(matches!(
        three.zones[0].color,
        PatternColor::Trichroic { .. }
    ));
    assert_eq!(three.version, PATTERN_FORMAT_VERSION);
    let back = with_color_form(&three, 1, ColorForm::Single).unwrap();
    assert_eq!(back.version, PATTERN_BASE_FORMAT_VERSION);
}

/// A pleochroic per-millimeter variant of Sapphire.
fn sapphire_variant() -> ColorVariant {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor, BandShape},
        materials::{AbsorptionUnit, variants::VariantProvenance},
    };
    // An energy sigma of 900 cm^-1 (`AbsorptionBand::energy` takes an FWHM, whose sigma of
    // 382 cm^-1 the row form cannot carry), so the rows read back as written.
    let band = |center_nm, peak| AbsorptionBand {
        center_nm,
        width_nm: 900.0,
        peak,
        shape: BandShape::GaussianEnergy,
    };
    ColorVariant {
        key: "sapphire.test".to_owned(),
        label: "Test".to_owned(),
        material: "Sapphire".to_owned(),
        absorption: AbsorptionTensor::uniaxial(vec![band(600.0, 0.2)], vec![band(500.0, 0.1)]),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
        provenance: VariantProvenance::User,
    }
}

#[test]
fn a_variant_is_copied_into_the_zone_and_turned_back_into_a_picked_color() {
    let variant = sapphire_variant();
    let pattern = watermelon();
    let next = with_variant(&pattern, 1, &variant).unwrap();
    assert_eq!(next.zones[0].color.variant_key(), Some("sapphire.test"));
    assert_eq!(next.zones[0].shape, pattern.zones[0].shape);
    assert_eq!(next.base, pattern.base, "only the picked zone changes");
    // The variant makes it a version 2 pattern; picking the same one again changes nothing.
    assert_eq!(
        next.version,
        pleochroma_cut_core::material::pattern::PATTERN_FORMAT_VERSION
    );
    assert!(with_variant(&next, 1, &variant).is_none());
    assert!(with_variant(&pattern, 9, &variant).is_none());

    // "Custom" turns it into Along and Across with the variant's rows, and back to version 1.
    assert!(!custom_color_resolves(&next, 1));
    let custom = with_custom_color(
        &next,
        1,
        TensorRank::Uniaxial,
        |_| [50.0, 20.0, 80.0],
        |_| Vec::new(),
    )
    .unwrap();
    let PatternColor::Dichroic { along, across } = &custom.zones[0].color else {
        panic!("a uniaxial variant becomes Along and Across");
    };
    assert_eq!(along.bands, vec![[600.0, 900.0, 0.2]]);
    assert_eq!(across.bands, vec![[500.0, 900.0, 0.1]]);
    assert_eq!(along.lch, [50.0, 20.0, 80.0]);
    assert_eq!(
        custom.version,
        pleochroma_cut_core::material::pattern::PATTERN_BASE_FORMAT_VERSION
    );
    assert!(
        with_custom_color(
            &custom,
            1,
            TensorRank::Uniaxial,
            |_| [0.0; 3],
            |_| Vec::new()
        )
        .is_none()
    );
    // Variant zones have no form to change.
    assert!(with_color_form(&next, 1, ColorForm::Dichroic).is_none());
}

#[test]
fn a_colorless_variant_becomes_the_form_of_a_pleochroic_host() {
    let mut colorless = sapphire_variant();
    colorless.absorption = AbsorptionTensor::isotropic(Vec::new());
    let next = with_variant(&watermelon(), 1, &colorless).unwrap();
    let custom = with_custom_color(
        &next,
        1,
        TensorRank::Uniaxial,
        |_| [50.0, 0.0, 0.0],
        |_| Vec::new(),
    )
    .unwrap();
    assert!(
        matches!(custom.zones[0].color, PatternColor::Dichroic { .. }),
        "a one-color result is not left as a legacy zone on a uniaxial host"
    );
    // On an isotropic host it stays one color.
    let single = with_custom_color(
        &next,
        1,
        TensorRank::Isotropic,
        |_| [50.0, 0.0, 0.0],
        |_| Vec::new(),
    )
    .unwrap();
    assert!(matches!(single.zones[0].color, PatternColor::Single(_)));
}

#[test]
fn a_variant_the_rows_cannot_carry_keeps_its_color_and_asks_for_a_solve() {
    use pleochroma::optics::absorption::{AbsorptionBand, BandShape};
    let mut narrow = sapphire_variant();
    let band = AbsorptionBand {
        center_nm: 428.3,
        width_nm: 301.4,
        peak: 0.02,
        shape: BandShape::GaussianEnergy,
    };
    narrow.absorption = AbsorptionTensor::uniaxial(vec![band], vec![band]);
    let next = with_variant(&watermelon(), 1, &narrow).unwrap();
    assert!(custom_color_resolves(&next, 1));
    let custom = with_custom_color(
        &next,
        1,
        TensorRank::Uniaxial,
        |_| unreachable!("no rows to read"),
        |_| vec![[40.0, 30.0, 250.0], [60.0, 20.0, 80.0]],
    )
    .unwrap();
    let PatternColor::Dichroic { along, across } = &custom.zones[0].color else {
        panic!("a uniaxial variant becomes Along and Across");
    };
    assert_eq!(along.lch, [40.0, 30.0, 250.0]);
    assert_eq!(across.lch, [60.0, 20.0, 80.0]);
    assert!(!along.is_solved() && !across.is_solved());
}

#[test]
fn a_typical_pattern_takes_the_variants_it_is_given() {
    use pleochroma_cut_core::material::pattern::typical_patterns;
    let mut yellow = sapphire_variant();
    yellow.key = "sapphire.yellow".to_owned();
    let entry = &typical_patterns("Sapphire")[1];
    let current = watermelon();
    let own = OwnColor::single([40.0, 45.0, 265.0]);
    let next = with_typical(&current, entry, &own, &[yellow], 8.0);
    assert_eq!(next.template, Some(TemplateId::PartiColor));
    assert_eq!(next.base.color.variant_key(), Some("sapphire.yellow"));
    assert!(next.relative_to_stone);
}

#[test]
fn a_blank_name_and_the_same_name_change_nothing() {
    let pattern = watermelon();
    assert!(rename_zone(&pattern, 1, "  ").is_none());
    assert!(rename_zone(&pattern, 1, "Core").is_none());
    assert_eq!(
        rename_zone(&pattern, 1, " Heart ").unwrap().zones[0].name,
        "Heart"
    );
}

#[test]
fn a_size_edit_changes_the_zone_and_nothing_else() {
    let pattern = watermelon();
    let next = with_zone_size(&pattern, 1, 50.0).unwrap();
    assert!(
        matches!(next.zones[0].shape, ZoneShape::CoaxialPrism { r_out, .. }
        if (r_out - 0.5).abs() < 1e-9)
    );
    assert_eq!(next.base, pattern.base);
}

/// The color kinds of a pattern's zones, base first: 1 Single, 2 Dichroic, 3 Trichroic.
fn colors_per_zone(pattern: &ColorPattern) -> Vec<usize> {
    std::iter::once(&pattern.base)
        .chain(&pattern.zones)
        .map(|zone| match zone.color {
            PatternColor::Single(_) => 1,
            PatternColor::Dichroic { .. } => 2,
            PatternColor::Trichroic { .. } => 3,
            PatternColor::Variant { .. } => 0,
        })
        .collect()
}

#[test]
fn a_template_on_a_uniaxial_host_has_dichroic_zones_only() {
    let current = watermelon();
    for id in TemplateId::ALL {
        let next = with_template(&current, id, 7.0, TensorRank::Uniaxial);
        assert!(
            colors_per_zone(&next).iter().all(|kind| *kind == 2),
            "{}: {:?}",
            id.label(),
            colors_per_zone(&next)
        );
        // Two colors per zone keep the base format version.
        assert_eq!(
            next.version,
            pleochroma_cut_core::material::pattern::PATTERN_BASE_FORMAT_VERSION
        );
        assert!(next.unsolved_colors().len() > next.zones.len());
    }
    // The colors a one-color zone had are kept in both slots.
    let next = with_template(&current, TemplateId::Bicolor, 7.0, TensorRank::Uniaxial);
    let PatternColor::Dichroic { along, across } = &next.zones[0].color else {
        panic!("two colors");
    };
    assert_eq!(along, across);
}

#[test]
fn a_template_on_a_biaxial_host_has_trichroic_zones_and_is_a_version_two_pattern() {
    let next = with_template(
        &watermelon(),
        TemplateId::Tricolor,
        7.0,
        TensorRank::Biaxial,
    );
    assert!(colors_per_zone(&next).iter().all(|kind| *kind == 3));
    assert_eq!(
        next.version,
        pleochroma_cut_core::material::pattern::PATTERN_FORMAT_VERSION
    );
}

#[test]
fn a_template_on_an_isotropic_host_keeps_one_color_per_zone() {
    let next = with_template(
        &watermelon(),
        TemplateId::Tricolor,
        7.0,
        TensorRank::Isotropic,
    );
    assert!(colors_per_zone(&next).iter().all(|kind| *kind == 1));
}

#[test]
fn a_uniform_template_keeps_a_two_color_base_and_raises_a_one_color_one() {
    let mut current = watermelon();
    current.base.color = PatternColor::Dichroic {
        along: ZoneColor::unsolved([40.0, 20.0, 10.0]),
        across: ZoneColor::unsolved([60.0, 20.0, 10.0]),
    };
    let next = with_template(&current, TemplateId::Uniform, 7.0, TensorRank::Uniaxial);
    assert_eq!(next.base.color, current.base.color);
    // A one-color base on a biaxial host becomes three colors; an isotropic host keeps one.
    let single = watermelon();
    let raised = with_template(&single, TemplateId::Uniform, 7.0, TensorRank::Biaxial);
    assert_eq!(colors_per_zone(&raised), [3]);
    let kept = with_template(&single, TemplateId::Uniform, 7.0, TensorRank::Isotropic);
    assert_eq!(colors_per_zone(&kept), [1]);
}
