//! Tests of the material-pick rules: the undoable edit a pick makes, the named material of
//! an explicit pick, and the color fields a pick drops.

use super::{
    clear_colour_fields, combo_pick_edit, is_zoned_design, material_pick_edit, named_material,
    names_zoned_material, picked_selection, repeats_selection,
};
use crate::EditorSession;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    inclusions::bragg::StructurePattern,
    materials::{AbsorptionUnit, GemMaterial},
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_core::{
    Edit, MaterialSelection,
    material::{
        VariantChoice,
        pattern::{ColorPattern, PatternAxis, TemplateId, template},
    },
};

/// A stone-level color pattern, standing for the one a previous material left behind.
fn stone_pattern() -> ColorPattern {
    template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL)
}

/// A color variant, standing for one the previous material carried.
fn stone_variant() -> VariantChoice {
    VariantChoice {
        key: "sapphire.yellow".to_string(),
        label: "Yellow".to_string(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(450.0, 20.0, 0.04)],
            vec![AbsorptionBand::new(450.0, 20.0, 0.01)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
    }
}

/// A fresh design that names Diamond as its material.
fn diamond_session() -> EditorSession {
    let mut session = EditorSession::fresh();
    session.design.material.name = Some("Diamond".to_string());
    session
}

/// The session's current selection renamed to `name`.
fn selection_named(session: &EditorSession, name: &str) -> MaterialSelection {
    let mut selection = session.design.material.clone();
    selection.name = Some(name.to_string());
    selection
}

/// Picking precious opal switches its play-of-color on in the same undo step as the
/// material: one undo restores Diamond and the old effects.
#[test]
fn picking_precious_opal_switches_its_play_of_color_on_in_one_edit() {
    let mut session = diamond_session();
    let original_effects = session.design.render_effects;
    let edit = material_pick_edit(
        &session.design,
        selection_named(&session, "Precious Opal (White)"),
    );
    let Edit::Batch(steps) = &edit else {
        panic!("the pick is a batch of the material and its look: {edit:?}");
    };
    let [Edit::SetMaterial { .. }, Edit::SetRenderEffects { effects }] = steps.as_slice() else {
        panic!("the batch is the material first and the render effects second: {edit:?}");
    };
    let structure = effects.structure.expect("play-of-color on");
    assert_eq!(structure.pattern, StructurePattern::Harlequin);
    session.apply(edit).expect("the pick applies");
    assert_eq!(
        session.design.material.name.as_deref(),
        Some("Precious Opal (White)")
    );
    assert!(
        session.design.render_effects.structure.is_some(),
        "play-of-color on"
    );
    session.undo().expect("undoes").expect("something to undo");
    assert_eq!(session.design.material.name.as_deref(), Some("Diamond"));
    assert_eq!(session.design.render_effects, original_effects);
}

/// Leaving labradorite for sapphire takes the untouched schiller away in the same undo step,
/// so the sapphire does not keep it; one undo brings the schiller back.
#[test]
fn leaving_labradorite_for_sapphire_switches_the_schiller_off() {
    let mut session = diamond_session();
    let original_effects = session.design.render_effects;
    session
        .apply(material_pick_edit(
            &session.design,
            selection_named(&session, "Labradorite"),
        ))
        .expect("the pick applies");
    assert!(
        session.design.render_effects.structure.is_some(),
        "schiller on"
    );

    let edit = material_pick_edit(&session.design, selection_named(&session, "Sapphire"));
    assert!(
        matches!(&edit, Edit::Batch(steps) if steps.len() == 2),
        "{edit:?}"
    );
    session.apply(edit).expect("the pick applies");
    assert_eq!(session.design.material.name.as_deref(), Some("Sapphire"));
    assert!(
        session.design.render_effects.structure.is_none(),
        "the sapphire does not keep the schiller"
    );
    assert_eq!(session.design.render_effects, original_effects);
    session.undo().expect("undoes").expect("something to undo");
    assert_eq!(session.design.material.name.as_deref(), Some("Labradorite"));
    assert!(
        session.design.render_effects.structure.is_some(),
        "one undo brings the labradorite and its schiller back"
    );
}

/// Picking precious opal (or labradorite, moonstone) switches its look on in the same undo
/// step as the material; picking it again, or a material without a look, is the plain edit.
#[test]
fn a_pick_of_a_material_whose_look_is_an_effect_switches_it_on_in_one_undo_step() {
    let mut session = diamond_session();
    let original_effects = session.design.render_effects;
    let opal = selection_named(&session, "Precious Opal (White)");
    let edit = material_pick_edit(&session.design, opal.clone());
    assert!(matches!(edit, Edit::Batch(ref steps) if steps.len() == 2));
    session.apply(edit).expect("the pick applies");
    assert_eq!(
        session.design.material.name.as_deref(),
        Some("Precious Opal (White)")
    );
    assert!(
        session.design.render_effects.structure.is_some(),
        "play-of-color on"
    );
    session.undo().expect("undoes").expect("something to undo");
    assert_eq!(
        session.design.render_effects, original_effects,
        "one undo puts both back"
    );

    let sapphire = selection_named(&session, "Sapphire");
    assert!(matches!(
        material_pick_edit(&session.design, sapphire),
        Edit::SetMaterial { .. }
    ));
    session
        .apply(material_pick_edit(&session.design, opal.clone()))
        .expect("the pick applies");
    assert!(
        matches!(
            material_pick_edit(&session.design, opal),
            Edit::SetMaterial { .. }
        ),
        "the same material again switches nothing on"
    );
}

/// Leaving a material whose look is an effect takes the untouched look away in the same undo
/// step, so the next material does not keep it; a look the cutter changed stays.
#[test]
fn a_pick_away_from_a_material_takes_its_untouched_look_with_it() {
    let mut session = diamond_session();
    let original_effects = session.design.render_effects;
    session
        .apply(material_pick_edit(
            &session.design,
            selection_named(&session, "Labradorite"),
        ))
        .expect("the pick applies");
    assert!(
        session.design.render_effects.structure.is_some(),
        "schiller on"
    );

    let edit = material_pick_edit(&session.design, selection_named(&session, "Sapphire"));
    assert!(matches!(edit, Edit::Batch(ref steps) if steps.len() == 2));
    session.apply(edit).expect("the pick applies");
    assert_eq!(
        session.design.render_effects, original_effects,
        "the sapphire does not keep the schiller"
    );
    session.undo().expect("undoes").expect("something to undo");
    assert!(
        session.design.render_effects.structure.is_some(),
        "one undo brings the labradorite and its schiller back"
    );

    // A changed look is the cutter's own: it stays on the next material.
    let mut changed = session.design.render_effects;
    changed.inclusion_sigma_s += 0.25;
    session
        .apply(Edit::SetRenderEffects { effects: changed })
        .expect("the change applies");
    session
        .apply(material_pick_edit(
            &session.design,
            selection_named(&session, "Sapphire"),
        ))
        .expect("the pick applies");
    assert_eq!(
        session.design.render_effects.inclusion_sigma_s.to_bits(),
        changed.inclusion_sigma_s.to_bits(),
        "the haze the cutter set stays"
    );
}

/// An explicit material replaces the name and the color, drops every color override and
/// keeps the specific gravity; the outgoing material's RI is never pinned onto it.
#[test]
fn an_explicit_material_replaces_the_name_and_the_colour_and_keeps_the_gravity() {
    let current = MaterialSelection {
        name: Some("Sapphire".to_string()),
        specific_gravity_override: Some(4.0),
        refractive_index_override: Some(1.77),
        body_color_override: Some([0.2, 0.4, 2.8]),
        body_color_bands_override: Some(vec![[460.0, 45.0, 0.25]]),
        absorption_path_scale_override: Some(2.0),
        color_pattern_override: Some(stone_pattern()),
        color_variant_override: Some(stone_variant()),
    };
    let next = named_material(&current, 1.77, "Ruby color");
    assert_eq!(next.color_pattern_override, None);
    assert_eq!(next.color_variant_override, None);
    assert_eq!(next.name.as_deref(), Some("Ruby color"));
    assert_eq!(next.specific_gravity_override, Some(4.0));
    assert_eq!(next.body_color_override, None);
    assert_eq!(next.body_color_bands_override, None);
    assert_eq!(next.absorption_path_scale_override, None);
    // The outgoing material's RI is never pinned onto the incoming one.
    assert_eq!(next.refractive_index_override, None);
}

/// Choosing the material the design already names keeps the index typed for the design.
#[test]
fn an_explicit_pick_of_the_same_material_keeps_the_designs_index() {
    let current = MaterialSelection {
        name: Some("Sapphire".to_string()),
        refractive_index_override: Some(1.80),
        ..MaterialSelection::default()
    };
    let next = named_material(&current, 1.54, "Sapphire");
    assert_eq!(next.refractive_index_override, Some(1.80));
}

/// Picking a zoned material drops the color combo's override; a plain material of the same
/// list does not count as zoned.
#[test]
fn a_zoned_material_pick_clears_the_colour_fields() {
    let zoning = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
        Vec::new(),
    )));
    let mut zoned = GemMaterial::diamond().with_zoning(zoning);
    zoned.name = "Rough color".to_string();
    let mut plain = GemMaterial::diamond();
    plain.name = "Plain custom".to_string();
    let list = vec![zoned, plain];
    assert!(names_zoned_material(&list, Some("rough COLOR")));
    assert!(!names_zoned_material(&list, Some("Plain custom")));
    assert!(!names_zoned_material(&list, Some("Sapphire")));
    assert!(!names_zoned_material(&list, None));

    let mut material = MaterialSelection {
        name: Some("Rough color".to_string()),
        specific_gravity_override: Some(4.0),
        refractive_index_override: None,
        body_color_override: Some([0.2, 0.4, 2.8]),
        body_color_bands_override: Some(vec![[460.0, 45.0, 0.25]]),
        absorption_path_scale_override: Some(2.0),
        color_pattern_override: Some(stone_pattern()),
        color_variant_override: Some(stone_variant()),
    };
    clear_colour_fields(&mut material);
    assert_eq!(material.color_pattern_override, None);
    assert_eq!(material.color_variant_override, None);
    assert_eq!(material.body_color_override, None);
    assert_eq!(material.body_color_bands_override, None);
    assert_eq!(material.absorption_path_scale_override, None);
    assert_eq!(material.specific_gravity_override, Some(4.0));
}

/// A combo pick of a zoned custom material drops the color fields; a plain custom material
/// keeps them, and a pick on a design that already names a material never pins the outgoing
/// refractive index.
#[test]
fn a_combo_pick_of_a_zoned_material_drops_the_color_fields() {
    let zoning = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
        Vec::new(),
    )));
    let mut zoned = GemMaterial::diamond().with_zoning(zoning);
    zoned.name = "Rough color".to_string();
    let mut plain = GemMaterial::diamond();
    plain.name = "Plain custom".to_string();
    let custom = vec![zoned, plain];
    let picked = |name: &str| {
        let mut session = diamond_session();
        let selection = MaterialSelection {
            body_color_override: Some([0.2, 0.4, 2.8]),
            specific_gravity_override: Some(4.0),
            ..selection_named(&session, name)
        };
        let edit = combo_pick_edit(&session.design, selection, &custom);
        session.apply(edit).expect("the pick applies");
        session.design.material
    };
    let material = picked("Rough color");
    assert_eq!(material.body_color_override, None);
    assert_eq!(material.specific_gravity_override, Some(4.0));
    assert_eq!(material.refractive_index_override, None);
    assert_eq!(
        picked("Plain custom").body_color_override,
        Some([0.2, 0.4, 2.8])
    );
}

/// A pick of what the design already has is told apart from a real pick, so that a
/// front end makes no undo step for it. Fails when the same row counts as a change.
#[test]
fn a_pick_of_the_current_selection_repeats_it() {
    let session = diamond_session();
    let same = combo_pick_edit(&session.design, session.design.material.clone(), &[]);
    assert!(repeats_selection(&session.design, &same));
    let mut other = session.design.material.clone();
    other.specific_gravity_override = Some(4.0);
    let changed = combo_pick_edit(&session.design, other, &[]);
    assert!(!repeats_selection(&session.design, &changed));
}

/// Applies the pick of `name` in a material list and answers the selection the design has after.
fn pick_row(session: &mut EditorSession, name: Option<&str>) -> MaterialSelection {
    let selection = picked_selection(&session.design, name);
    let edit = combo_pick_edit(&session.design, selection, &[]);
    session.apply(edit).expect("the pick applies");
    session.design.material.clone()
}

/// The color fields of `material` are all unset.
fn assert_no_color(material: &MaterialSelection) {
    assert_eq!(material.body_color_override, None);
    assert_eq!(material.body_color_bands_override, None);
    assert_eq!(material.absorption_path_scale_override, None);
    assert_eq!(material.color_variant_override, None);
    assert_eq!(material.color_pattern_override, None);
}

/// An index belongs to the material it was set for: another material never gets it.
#[test]
fn a_second_pick_leaves_the_first_materials_index_behind() {
    let mut session = EditorSession::fresh();
    session.design.meta.refractive_index = 1.76;

    let quartz = pick_row(&mut session, Some("Quartz"));
    assert_eq!(quartz.name.as_deref(), Some("Quartz"));
    assert_eq!(quartz.refractive_index_override, Some(1.76));

    let diamond = pick_row(&mut session, Some("Diamond"));
    assert_eq!(diamond.refractive_index_override, None);
    let own = pleochroma_cut_core::built_in_refractive_index("Diamond").expect("built in");
    assert!((session.design.effective_refractive_index() - own).abs() < 1e-6);

    session.design.material.refractive_index_override = Some(2.0);
    session.design.material.specific_gravity_override = Some(4.0);
    session.design.material.body_color_override = Some([0.2, 0.4, 2.8]);
    let spelled = picked_selection(&session.design, Some("DIAMOND"));
    assert_eq!(spelled.name.as_deref(), Some("DIAMOND"));
    assert_eq!(spelled.refractive_index_override, Some(2.0));
    assert_eq!(spelled.body_color_override, Some([0.2, 0.4, 2.8]));

    let ruby = picked_selection(&session.design, Some("Ruby"));
    assert_eq!(ruby.refractive_index_override, None);
    assert_no_color(&ruby);
    assert_eq!(ruby.specific_gravity_override, Some(4.0));

    let none = picked_selection(&session.design, None);
    assert_eq!(none.name, None);
    assert_eq!(none.refractive_index_override, None);
    assert_no_color(&none);
    assert_eq!(none.specific_gravity_override, Some(4.0));

    let mut nameless = EditorSession::fresh();
    nameless.design.meta.refractive_index = 1.76;
    nameless.design.material.name = None;
    nameless.design.material.refractive_index_override = Some(1.9);
    let none = picked_selection(&nameless.design, None);
    assert_eq!(none.refractive_index_override, None);
}

/// The edit of a pick applies the index it is given; only the selection pins a schedule index.
#[test]
fn a_pick_with_an_index_of_its_own_is_applied_as_it_is() {
    let mut session = EditorSession::fresh();
    session.design.meta.refractive_index = 1.76;
    session.design.material.name = None;
    let selection = MaterialSelection {
        name: Some("Quartz".into()),
        ..MaterialSelection::none()
    };
    let edit = combo_pick_edit(&session.design, selection, &[]);
    let Edit::SetMaterial { material } = &edit else {
        panic!("quartz has no look: {edit:?}");
    };
    assert_eq!(material.refractive_index_override, None);

    let named = named_material(&session.design.material, 1.76, "Quartz");
    assert_eq!(named.refractive_index_override, Some(1.76));
}

/// A design on the built-in zoned Ametrine, or with a stone color pattern of its own, is
/// zoned and grays its color tiles out; Sapphire and a plain custom material are not.
#[test]
fn a_zoned_design_disables_the_color() {
    let mut design = EditorSession::fresh().design;
    design.material.name = Some("Ametrine".to_string());
    assert!(
        is_zoned_design(&design, &[]),
        "Ametrine is a zoned built-in"
    );
    design.material.name = Some("SAPPHIRE".to_string());
    assert!(!is_zoned_design(&design, &[]));
    design.material.color_pattern_override = Some(stone_pattern());
    assert!(is_zoned_design(&design, &[]), "a stone pattern is zoned");
    design.material.color_pattern_override = None;
    assert!(!is_zoned_design(&design, &[]));
    // A custom material with zones is zoned by name; a plain one is not.
    let zoning = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
        Vec::new(),
    )));
    let mut zoned = GemMaterial::diamond().with_zoning(zoning);
    zoned.name = "Rough color".to_string();
    let mut plain = GemMaterial::diamond();
    plain.name = "Plain custom".to_string();
    let custom = vec![zoned, plain];
    design.material.name = Some("rough color".to_string());
    assert!(is_zoned_design(&design, &custom));
    design.material.name = Some("Plain custom".to_string());
    assert!(!is_zoned_design(&design, &custom));
    design.material.name = None;
    assert!(!is_zoned_design(&design, &custom));
}
