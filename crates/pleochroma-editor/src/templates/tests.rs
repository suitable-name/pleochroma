//! Tests of the gallery template builder.

use super::*;
use pleochroma_cut_core::{ConstraintTier, templates::ShapeFamily};

mod creation;
mod refusals;

fn selection(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_string()),
        ..MaterialSelection::none()
    }
}

fn choice(template_index: i32, gear_teeth: i32, material: MaterialSelection) -> NewDesignChoice {
    NewDesignChoice {
        template_index,
        gear_teeth,
        material,
        girdle_diameter_mm: None,
        custom_materials: Arc::new(Vec::new()),
    }
}

/// The template's index for the first template of `family`.
fn index_of(family: ShapeFamily) -> i32 {
    let position = TEMPLATES
        .iter()
        .position(|spec| spec.family == family)
        .expect("the family has a template");
    session_index(position)
}

#[test]
fn the_new_girdle_width_is_read_like_every_number() {
    for (text, want) in [
        ("", None),
        ("  ", None),
        ("6.5", Some(6.5)),
        ("6,5", Some(6.5)),
        (" 12 ", Some(12.0)),
        ("13/2", Some(6.5)),
        ("200", Some(200.0)),
        ("0.001", Some(0.001)),
    ] {
        assert_eq!(parse_new_girdle_width(text), Ok(want), "{text:?}");
    }
    let range = format!(
        "The girdle width must be a number above 0 and at most {MAX_NEW_GIRDLE_WIDTH_MM} mm."
    );
    for text in ["0", "-3", "200.01", "201", "inf", "NaN", "1e400"] {
        assert_eq!(parse_new_girdle_width(text), Err(range.clone()), "{text:?}");
    }
    assert_eq!(
        parse_new_girdle_width("abc"),
        Err("Girdle Width 'abc' is not a number.".to_string())
    );
    let broken = parse_new_girdle_width("1/0").unwrap_err();
    assert!(
        broken.starts_with("Girdle Width '1/0' cannot be calculated: "),
        "{broken}"
    );
    assert_eq!(
        parse_new_girdle_width("6,5 + 0.5"),
        Err(
            "Girdle Width '6,5 + 0.5' uses a comma as the decimal mark: type 6.5 + 0.5."
                .to_string()
        )
    );
}

#[test]
fn the_card_count_is_the_gallerys_length() {
    assert_eq!(template_card_count(), template_cards().len());
}

#[test]
fn every_template_gets_a_card_after_empty() {
    let cards = template_cards();
    assert_eq!(cards.len(), TEMPLATES.len() + 1);
    assert_eq!(cards[0].name, "Empty");
    for (card, spec) in cards[1..].iter().zip(TEMPLATES.iter()) {
        assert_eq!(card.name, spec.name);
        assert_eq!(card.shape, spec.shape);
        assert_eq!(card.description, spec.description);
    }
}

#[test]
fn the_empty_card_reads_the_same_in_both_lists() {
    let cards = template_cards();
    let empty = &cards[0];
    let blank = gallery_cards()
        .into_iter()
        .find(|card| card.template_index == 0)
        .expect("blank card");
    assert_eq!(empty.name, "Empty");
    assert_eq!(empty.shape, "Blank design");
    assert_eq!(
        empty.description,
        "No starting tiers: you build them yourself."
    );
    assert_eq!(blank.name, empty.name);
    assert_eq!(blank.shape, empty.shape);
    assert_eq!(blank.description, empty.description);
}

/// The flat list keeps the numbering the web app and the guide use: indices 1 to 5 name
/// the same templates in the same order.
#[test]
fn the_flat_numbering_is_stable() {
    let names: Vec<String> = template_cards().into_iter().map(|card| card.name).collect();
    assert_eq!(
        &names[..6],
        [
            "Empty",
            "Standard Round Brilliant",
            "Round Brilliant -- Shallow Pavilion",
            "Round Brilliant -- Deep Pavilion",
            "Simple Teaching Design",
            "Rich Teaching Design",
        ]
    );
}

#[test]
fn the_grouped_gallery_lists_the_top_five_then_the_variants_then_blank() {
    let cards = gallery_cards();
    let in_group = |group: GalleryGroup| -> Vec<(i32, usize, &str)> {
        cards
            .iter()
            .filter(|card| card.group == group)
            .map(|card| (card.template_index, card.slot, card.name.as_str()))
            .collect()
    };
    assert_eq!(
        in_group(GalleryGroup::Shapes),
        vec![
            (1, 0, "Standard Round Brilliant"),
            (6, 1, "Oval Brilliant"),
            (7, 2, "Cushion Brilliant"),
            (8, 3, "Emerald Step Cut"),
            (9, 4, "Princess Cut"),
        ]
    );
    assert_eq!(
        in_group(GalleryGroup::Variants),
        vec![
            (2, 0, "Round Brilliant -- Shallow Pavilion"),
            (3, 1, "Round Brilliant -- Deep Pavilion"),
            (4, 2, "Simple Teaching Design"),
            (5, 3, "Rich Teaching Design"),
        ]
    );
    assert_eq!(in_group(GalleryGroup::Blank), vec![(0, 0, "Empty")]);
    // The sections come out in order: shapes, variants, blank.
    let sections: Vec<i32> = cards.iter().map(|card| card.group.code()).collect();
    assert_eq!(sections, vec![1, 1, 1, 1, 1, 2, 2, 2, 2, 0]);
    assert_eq!(GalleryGroup::Shapes.title(), "Shapes");
    assert_eq!(
        GalleryGroup::Variants.title(),
        "Round Variants and Teaching Designs"
    );
}

/// Every template index appears exactly once and names the template it should.
#[test]
fn grouped_cards_keep_their_session_indices() {
    let cards = gallery_cards();
    let mut indices: Vec<i32> = cards.iter().map(|card| card.template_index).collect();
    indices.sort_unstable();
    let all: Vec<i32> = (0..=i32::try_from(TEMPLATES.len()).unwrap()).collect();
    assert_eq!(indices, all);
    for card in cards.iter().filter(|card| card.template_index >= 1) {
        let spec = template_spec(card.template_index).expect("a template");
        assert_eq!(card.name, spec.name);
        assert_eq!(card.shape, spec.shape);
        assert_eq!(card.description, spec.description);
        assert_eq!(card.design_ri, Some(spec.design_ri));
        assert_eq!(
            card.default_material.as_deref(),
            Some(spec.default_material)
        );
        assert_eq!(card.allowed_gears[0], spec.gear_teeth);
        assert!(card.designed_for().starts_with("Designed for "));
    }
    assert!(template_spec(0).is_none());
    assert!(template_spec(-1).is_none());
    assert!(template_spec(i32::try_from(TEMPLATES.len()).unwrap() + 1).is_none());
    // The extremes: `i32::MIN - 1` would overflow, so the lookup never subtracts unchecked.
    assert!(template_spec(i32::MIN).is_none());
    assert!(template_spec(i32::MIN + 1).is_none());
    assert!(template_spec(i32::MAX).is_none());
}

/// The gear combo of each card lists the template's allowed gears, 96 first.
#[test]
fn card_gears_are_the_allowed_gears() {
    for card in gallery_cards() {
        assert_eq!(card.allowed_gears[0], 96, "{}", card.name);
        if card.template_index == 0 {
            assert_eq!(card.allowed_gears, GEAR_PRESETS.to_vec());
        } else if card.name == "Emerald Step Cut" {
            assert_eq!(card.allowed_gears, vec![96, 80, 72, 64, 120]);
        } else {
            assert_eq!(card.allowed_gears, vec![96, 80, 64], "{}", card.name);
        }
    }
}

/// Every card has a design to draw, and it is a closed solid.
#[test]
fn every_gallery_design_solves_and_closes() {
    for card in gallery_cards() {
        let design = gallery_design(card.template_index)
            .unwrap_or_else(|e| panic!("{}: no design: {e}", card.name));
        design
            .solve()
            .unwrap_or_else(|e| panic!("{}: failed to solve: {e:?}", card.name));
        assert!(design.is_closed(), "{}", card.name);
        assert_eq!(
            design.tiers.is_empty(),
            card.template_index == 0,
            "{}",
            card.name
        );
    }
}

/// The gallery thumbnail is a `Result`, never a hidden panic: every template index builds a
/// design, and an index with no template falls back to the bare legacy preform.
#[test]
fn gallery_design_builds_for_every_index_and_falls_back_for_unknown_ones() {
    let count = i32::try_from(TEMPLATES.len()).expect("a few templates");
    for index in 0..=count {
        let design = gallery_design(index).unwrap_or_else(|e| panic!("index {index}: {e}"));
        assert!(design.meta.gear_teeth > 0, "index {index}");
    }
    for index in [-1, count + 1, i32::MAX, i32::MIN] {
        let design = gallery_design(index).unwrap_or_else(|e| panic!("index {index}: {e}"));
        assert_eq!(design.tiers.len(), 0, "index {index}");
        assert_eq!(design.meta.gear_teeth, 96, "index {index}");
    }
}

/// A choice with no gear teeth is refused with a sentence that names the template, and no
/// session is built.
#[test]
fn create_from_template_refuses_a_gearless_choice_naming_the_template() {
    let count = i32::try_from(TEMPLATES.len()).expect("a few templates");
    for index in 1..=count {
        let spec = template_spec(index).expect("a template");
        let request = choice(index, 0, spec.default_material_selection());
        let error = create_from_template(&request)
            .err()
            .unwrap_or_else(|| panic!("{}: a gearless choice was accepted", spec.name));
        assert!(error.contains(spec.name), "{error}");
    }
}

// ---- the pure adaptation decision ---------------------------------------------

#[test]
fn adapting_is_attempted_only_when_the_index_differs() {
    assert!(!adaptation_needed(1.768, 1.768));
    assert!(!adaptation_needed(1.544, 1.54));
    assert!(adaptation_needed(1.544, 1.768));
    assert!(adaptation_needed(2.417, 1.544));

    let same = settle_adaptation(1.768, 1.76808, || {
        panic!("the gate must not run when the index matches")
    });
    assert_eq!(same, AngleAdaptation::NotNeeded);
    assert_eq!(same.message(), None);

    let differs = settle_adaptation(1.768, 1.544, || Ok("Valid: girdle 2.0 %".to_string()));
    assert!(differs.adapted());
    assert_eq!(
        differs,
        AngleAdaptation::Adapted {
            n_from: 1.768,
            n_to: 1.544,
            headline: "Valid: girdle 2.0 %".to_string(),
        }
    );
    let text = differs.message().expect("a message");
    assert!(text.contains("1.768") && text.contains("1.544"), "{text}");
}

#[test]
fn a_refused_gate_keeps_the_template_angles_and_says_why() {
    let kept = settle_adaptation(2.417, 1.544, || {
        Err("Not valid: The girdle disappears.".to_string())
    });
    assert!(!kept.adapted());
    assert_eq!(
        kept,
        AngleAdaptation::KeptTemplateAngles {
            n_from: 2.417,
            n_to: 1.544,
            reason: "Not valid: The girdle disappears.".to_string(),
        }
    );
    let text = kept.message().expect("a message");
    assert!(text.contains("Kept the template's angles"), "{text}");
    assert!(text.contains("The girdle disappears"), "{text}");
}

#[test]
fn the_material_note_says_whether_angles_will_change() {
    let oval = template_spec(index_of(ShapeFamily::Oval)).expect("the oval template");
    assert!(material_note(oval, "Sapphire", 1.768).contains("used as authored"));
    let adapted = material_note(oval, "Quartz", 1.544);
    assert!(adapted.contains("adapted"), "{adapted}");
    assert!(adapted.contains("Designed for Sapphire"), "{adapted}");
}

// ---- building a design from a choice -----------------------------------------

/// The default material and gear build the template exactly as authored: no
/// remap, no adaptation, no history, clean, on the template's own preform.
#[test]
fn the_default_choice_builds_the_template_as_authored() {
    for (position, spec) in TEMPLATES.iter().enumerate() {
        let mut request = choice(
            session_index(position),
            spec.gear_teeth,
            spec.default_material_selection(),
        );
        request.girdle_diameter_mm = Some(6.5);
        let created = create_from_template(&request).expect("the default choice builds");
        assert_eq!(
            created.adaptation,
            AngleAdaptation::NotNeeded,
            "{}",
            spec.name
        );
        let design = &created.session.design;
        let authored: Vec<ConstraintTier> = spec.tiers();
        assert_eq!(design.tiers.len(), authored.len(), "{}", spec.name);
        for (made, wanted) in design.tiers.iter().zip(&authored) {
            assert_eq!(made.name, wanted.name);
            assert_eq!(made.angle_deg.to_bits(), wanted.angle_deg.to_bits());
            assert_eq!(made.indices, wanted.indices);
            assert_eq!(made.constraint, wanted.constraint);
        }
        assert_eq!(design.preform, spec.preform, "{}", spec.name);
        assert_eq!(design.meta.gear_teeth, spec.gear_teeth);
        assert_eq!(design.meta.symmetry_order, spec.symmetry_order);
        assert_eq!(design.meta.mirror, spec.mirror);
        assert_eq!(design.girdle_diameter_mm, Some(6.5));
        assert_eq!(design.material.name.as_deref(), Some(spec.default_material));
        assert!(
            created.session.history.peek_undo().is_none(),
            "{}",
            spec.name
        );
        assert!(!created.session.is_dirty(), "{}", spec.name);
        design
            .solve()
            .unwrap_or_else(|e| panic!("{}: failed to solve: {e:?}", spec.name));
        assert!(design.is_closed(), "{}", spec.name);
    }
}

#[test]
fn a_blank_or_unknown_template_is_not_built_here() {
    for index in [0, -3, 99] {
        let request = choice(index, 96, MaterialSelection::none());
        assert!(create_from_template(&request).is_err(), "index {index}");
    }
}

#[test]
fn a_gear_the_template_does_not_allow_is_refused() {
    let oval = index_of(ShapeFamily::Oval);
    for gear in [72, 77, 120, 48, 0, -96] {
        let request = choice(oval, gear, selection("Sapphire"));
        let error = create_from_template(&request)
            .err()
            .unwrap_or_else(|| panic!("gear {gear} was accepted"));
        assert!(error.contains("cannot be cut"), "{error}");
    }
}

/// A chosen gear remaps every tier's positions the way the gear panel does and
/// rewrites the schedule, keeping the template's symmetry and mirror.
#[test]
fn a_chosen_gear_remaps_the_template() {
    for family in [
        ShapeFamily::Oval,
        ShapeFamily::Cushion,
        ShapeFamily::Princess,
    ] {
        let index = index_of(family);
        let spec = template_spec(index).expect("a template");
        for gear in [80, 64] {
            let created =
                create_from_template(&choice(index, gear, spec.default_material_selection()))
                    .expect("an allowed gear builds");
            let design = &created.session.design;
            assert_eq!(design.meta.gear_teeth, gear);
            assert_eq!(design.meta.symmetry_order, spec.symmetry_order);
            assert_eq!(design.meta.mirror, spec.mirror);
            let ratio = f64::from(gear) / f64::from(spec.gear_teeth);
            for (made, authored) in design.tiers.iter().zip(spec.tiers()) {
                let wanted: Vec<f64> = authored
                    .indices
                    .iter()
                    .map(|index| (index * ratio).round())
                    .collect();
                assert_eq!(made.indices, wanted, "{} on gear {gear}", made.name);
            }
            design
                .solve()
                .unwrap_or_else(|e| panic!("{} on {gear}: failed to solve: {e:?}", spec.name));
            assert!(design.is_closed(), "{} on {gear}", spec.name);
        }
    }
}

#[test]
fn a_missing_or_bad_stone_width_leaves_the_width_unset() {
    let index = index_of(ShapeFamily::Cushion);
    for width in [None, Some(0.0), Some(-2.0), Some(f64::NAN)] {
        let mut request = choice(index, 96, selection("Quartz"));
        request.girdle_diameter_mm = width;
        let created = create_from_template(&request).expect("builds");
        assert_eq!(created.session.design.girdle_diameter_mm, None);
    }
    let mut request = choice(index, 96, selection("Quartz"));
    request.girdle_diameter_mm = Some(8.25);
    let created = create_from_template(&request).expect("builds");
    assert_eq!(created.session.design.girdle_diameter_mm, Some(8.25));
}

/// Independent optical control for the plain, unoriented Quartz fixtures.
fn quartz_for(design: &Design) -> GemMaterial {
    use pleochroma::{cast::f64_to_f32, render_setup::material_for_stone_oriented};
    use pleochroma_cut_core::material::{BuiltinMaterials, MaterialLookup};

    let solved = design.solve().expect("the fixture solves");
    let stone = crate::rating::PreparedStone::new(design, &solved).expect("a closed fixture");
    material_for_stone_oriented(
        BuiltinMaterials.lookup("Quartz").expect("built-in Quartz"),
        f64_to_f32(design.girdle_diameter_mm.unwrap_or_default()),
        stone.finished().geometry().planes,
        None,
    )
}

/// Compare the exact geometry-only path used by adaptation with a measured check.
fn compare_template_checks(design: &Design, n_from: f64) -> RetargetCheck {
    use crate::retarget::metrics::{
        RetargetMetrics,
        reference::{canonical_column, count_columns},
    };

    let target = resolved_material_from_selection_for_design(&selection("Quartz"), &[], design)
        .expect("built-in Quartz");
    let plan = crate::retarget::plan::build_shift_plan_from(
        design,
        n_from,
        &target,
        CrownShift::default(),
    )
    .expect("valid source index");
    assert!(!plan.is_empty());
    let (skipped, skipped_count) = count_columns(|| template_check(design, &plan));
    assert_eq!(skipped_count, 0);
    assert_eq!(skipped.metrics, RetargetMetrics::default());

    let (measured, measured_count) = count_columns(|| {
        check_retarget(&CheckInputs {
            girdle: None,
            design,
            plan: &plan,
            current_gem: None,
            metrics: MetricsRequest::Measure,
        })
    });
    assert_eq!(skipped.validity, measured.validity);
    assert_eq!(skipped.candidate, measured.candidate);
    assert_eq!(skipped.anchors, measured.anchors);
    for check in [&skipped, &measured] {
        let baseline = check.baseline.as_ref().expect("the original meet network");
        assert_eq!(baseline.original(), design);
        assert!(baseline.original().tier_ids_eq(design));
    }
    assert_eq!(skipped.allows_apply(), measured.allows_apply());
    assert_eq!(measured.metrics.current_in_current, None);
    assert_eq!(
        measured.metrics.current_in_target,
        Some(canonical_column(design, &quartz_for(design)))
    );
    // A failed projection can still return a proposed design without a solved candidate.
    if measured.metrics.retargeted_in_target.is_some() {
        let candidate = measured.candidate.as_ref().expect("a measured candidate");
        assert_eq!(measured_count, 2);
        assert_eq!(
            measured.metrics.retargeted_in_target,
            Some(canonical_column(candidate, &quartz_for(candidate)))
        );
    } else {
        assert!(!measured.allows_apply());
        assert_eq!(measured_count, 1);
    }
    skipped
}

#[test]
fn the_template_check_measures_no_columns() {
    use pleochroma_vault::test_designs::{self, TestDesign};

    let Some(text) = test_designs::asc(TestDesign::Rbc445) else {
        return;
    };
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("the fixture parses");
    let mut design =
        Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule);
    design.material = selection("Diamond");
    let skipped = compare_template_checks(&design, design.effective_refractive_index());
    assert!(skipped.candidate.is_some());
}

fn named_template(name: &str) -> i32 {
    let position = TEMPLATES
        .iter()
        .position(|spec| spec.name == name)
        .expect("named template");
    session_index(position)
}

#[test]
fn the_builtin_brilliant_adapts_to_quartz_without_tracing_columns() {
    use crate::retarget::metrics::reference::count_columns;

    let index = named_template("Standard Round Brilliant");
    let spec = template_spec(index).expect("the brilliant");
    let request = choice(index, spec.gear_teeth, selection("Quartz"));
    let design = EditorSession::try_from_template(spec.fresh_spec(request.material.clone()), index)
        .expect("the brilliant builds")
        .design;
    let skipped = compare_template_checks(&design, spec.design_ri);
    let candidate = skipped.candidate.as_ref().expect("the adapted brilliant");
    assert_ne!(candidate.tiers, design.tiers);
    assert!(
        skipped.validated_edit(&design).is_ok(),
        "{:?}",
        skipped.validity
    );

    let (created, count) = count_columns(|| create_from_template(&request));
    let created = created.expect("the adapted template builds");
    assert_eq!(count, 0);
    assert!(created.adaptation.adapted(), "{:?}", created.adaptation);
    assert_eq!(created.session.design.tiers, candidate.tiers);
}

/// A material of a different index either adapts the angles (the gate passed, so
/// the stone is closed and some angle moved) or keeps the template's angles
/// exactly (the gate refused). It never leaves angles half-changed, and the chosen
/// material is the design's either way.
#[test]
fn another_material_adapts_or_keeps_the_angles_never_half_way() {
    let brilliant = named_template("Standard Round Brilliant");
    for spec_index in [
        brilliant,
        index_of(ShapeFamily::Oval),
        index_of(ShapeFamily::Cushion),
        named_template("Emerald Step Cut"),
        index_of(ShapeFamily::Princess),
    ] {
        let spec = template_spec(spec_index).expect("a template");
        let authored = spec.tiers();
        for material in ["Diamond", "Quartz", "Sapphire"] {
            let created =
                create_from_template(&choice(spec_index, spec.gear_teeth, selection(material)))
                    .expect("builds");
            let design = &created.session.design;
            assert_eq!(design.material.name.as_deref(), Some(material));
            let angles_moved = design
                .tiers
                .iter()
                .zip(&authored)
                .any(|(made, wanted)| made.angle_deg.to_bits() != wanted.angle_deg.to_bits());
            let label = format!("{} in {material}", spec.name);
            assert_eq!(design.tiers.len(), authored.len(), "{label}");
            if spec_index == brilliant && material == "Quartz" {
                assert!(
                    matches!(&created.adaptation, AngleAdaptation::Adapted { .. }),
                    "{label}: expected adaptation, got {:?}",
                    created.adaptation
                );
                design
                    .solve()
                    .unwrap_or_else(|error| panic!("{label}: {error}"));
            }
            match &created.adaptation {
                AngleAdaptation::NotNeeded => {
                    assert_eq!(material, spec.default_material, "{label}");
                    assert!(!angles_moved, "{label}");
                }
                AngleAdaptation::SafeAsAuthored { n_from, n_to } => {
                    assert!((n_from - spec.design_ri).abs() < f64::EPSILON, "{label}");
                    assert!(
                        !angles_moved,
                        "{label}: safe as authored, but an angle changed"
                    );
                    // The Shift's rule asks for no part of the change of this design.
                    let part = crate::retarget::plan::shift_part(
                        design,
                        spec.design_ri,
                        *n_to,
                        CrownShift::default(),
                    );
                    assert!(part <= 0.0, "{label}: part {part}");
                }
                AngleAdaptation::Adapted {
                    n_from, headline, ..
                } => {
                    assert!((n_from - spec.design_ri).abs() < f64::EPSILON, "{label}");
                    assert!(headline.starts_with("Valid"), "{label}: {headline}");
                    assert!(angles_moved, "{label}: adapted but nothing moved");
                    assert!(design.is_closed(), "{label}");
                }
                AngleAdaptation::KeptTemplateAngles { reason, .. } => {
                    assert!(!reason.is_empty(), "{label}");
                    assert!(!angles_moved, "{label}: kept, but an angle changed");
                }
            }
            if material != spec.default_material {
                assert_ne!(created.adaptation, AngleAdaptation::NotNeeded, "{label}");
            }
            assert!(created.session.history.peek_undo().is_none(), "{label}");
        }
    }
}

/// Created in another material, every template keeps its meet points.
///
/// Where the angles were adapted, every tier that met a point was put back through the point of
/// the same planes, so none floats at the template's own gear. Where they were not adapted, the
/// template is as authored and floats nowhere either.
///
/// The girdle line stays level where the template carries it through girdle corners that any
/// angle keeps: the round brilliants, the teaching designs, the cushion (its second breaks and
/// corner mains run level along the rounding and corner faces), the emerald and the princess.
/// The oval's crown keeps its girdle line level by angle relations (the side and end crown
/// mains' angles against their girdle distances), which a retarget's common crown scaling
/// need not keep. Its spread must still be finite.
#[test]
fn a_template_made_in_another_material_keeps_its_meet_points() {
    for (position, spec) in TEMPLATES.iter().enumerate() {
        for material in ["Quartz", "Sapphire", "Diamond", "Emerald"] {
            let label = format!("{} in {material}", spec.name);
            let created = create_from_template(&choice(
                session_index(position),
                spec.gear_teeth,
                selection(material),
            ))
            .expect("builds");
            if let AngleAdaptation::Adapted { headline, .. } = &created.adaptation {
                assert!(!headline.contains(MEETS_NOT_KEPT), "{label}: {headline}");
            }
            let design = &created.session.design;
            let solved = design
                .solve()
                .unwrap_or_else(|error| panic!("{label}: does not solve: {error}"));
            let meets = design
                .cut_meets(&solved)
                .unwrap_or_else(|| panic!("{label}: the stone does not close"));
            let floating = meets.floating(design);
            assert!(
                floating.is_empty(),
                "{label}: tiers with no meet point (tier, miss): {floating:?}"
            );
            let level = design
                .girdle_level(&solved)
                .unwrap_or_else(|| panic!("{label}: no girdle line"));
            let spread = 100.0 * (level.top.1 - level.top.0).max(level.bottom.1 - level.bottom.0)
                / level.width;
            assert!(
                spread.is_finite(),
                "{label}: invalid girdle line spread {spread}"
            );
            if spec.family != ShapeFamily::Oval {
                assert!(
                    level.is_level(),
                    "{label}: tiers {:?} cut into the girdle (spread {spread:.3} %)",
                    level.cut_in
                );
            }
        }
    }
}

/// "(none)" is a legacy index of 1.54, not diamond: a quartz-designed teaching
/// template cut from no material is left alone.
#[test]
fn no_material_counts_as_the_legacy_index() {
    let index = named_template("Simple Teaching Design");
    let created =
        create_from_template(&choice(index, 96, MaterialSelection::none())).expect("builds");
    assert_eq!(created.adaptation, AngleAdaptation::NotNeeded);
    let design = &created.session.design;
    assert_eq!(design.material, MaterialSelection::none());
    assert_eq!(
        design.effective_refractive_index(),
        design.meta.refractive_index
    );
    assert_eq!(design.meta.refractive_index, 1.54);
}

/// A typed index counts like a material of that index.
#[test]
fn a_typed_refractive_index_is_compared_too() {
    let oval = index_of(ShapeFamily::Oval);
    let same = MaterialSelection {
        refractive_index_override: Some(1.77),
        ..MaterialSelection::none()
    };
    let request = choice(oval, 96, same);
    let created = create_from_template(&request).expect("builds");
    assert_eq!(created.session.design.material, request.material);
    assert_eq!(created.session.design.effective_refractive_index(), 1.77);
    assert_eq!(created.adaptation, AngleAdaptation::NotNeeded);
    let other = MaterialSelection {
        refractive_index_override: Some(1.45),
        ..MaterialSelection::none()
    };
    let request = choice(oval, 96, other);
    let created = create_from_template(&request).expect("builds");
    assert_eq!(created.session.design.material, request.material);
    assert_eq!(created.session.design.effective_refractive_index(), 1.45);
    assert_ne!(created.adaptation, AngleAdaptation::NotNeeded);
}

#[test]
fn an_unnamed_template_uses_only_the_schedule_for_its_shift() {
    use crate::retarget::metrics::reference::count_columns;

    let request = choice(index_of(ShapeFamily::Oval), 96, MaterialSelection::none());
    let (created, count) = count_columns(|| create_from_template(&request));
    assert_eq!(count, 0);
    let created = created.expect("legacy geometry");
    let mut design = created.session.design;
    assert_eq!(design.material, request.material);
    let n_to = match created.adaptation {
        AngleAdaptation::Adapted { n_to, .. }
        | AngleAdaptation::KeptTemplateAngles { n_to, .. }
        | AngleAdaptation::SafeAsAuthored { n_to, .. } => n_to,
        AngleAdaptation::NotNeeded => panic!("the oval needs a different index"),
    };
    assert_eq!(n_to, design.meta.refractive_index);
    for index in [1.54, 1.91] {
        design.meta.refractive_index = index;
        let target = target_material_or_own_index(&design, &[]).expect("geometry alone");
        assert_eq!(target.n_d(), index);
        assert!(target.material().is_none());
    }
    design.meta.refractive_index = 0.0;
    assert_eq!(
        target_material_or_own_index(&design, &[]),
        Err(MaterialProblem::InvalidRefractiveIndex(0.0).sentence())
    );
}
