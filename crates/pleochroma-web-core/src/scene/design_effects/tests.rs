use super::*;
use pleochroma_cut_core::{EdgeAbrasionEffects, InclusionEffects, PreformSpec};

fn design() -> Design {
    Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62)
}

#[test]
fn a_design_with_nothing_set_gives_the_default_record() {
    let spec = design_effects_spec(
        &design(),
        Some("Sapphire"),
        &[],
        None,
        MachineSpec::default(),
    );
    assert_eq!(spec, EffectsSpec::default());
    assert!(spec.is_none());
}

#[test]
fn the_inclusion_choice_and_the_abraded_edge_reach_the_record() {
    let mut design = design();
    design.render_effects.inclusions = InclusionEffects::of_preset("Fine Silk");
    design.render_effects.edge_abrasion = EdgeAbrasionEffects {
        width: 0.01,
        alpha: 0.3,
        halo_rq_nm: 0.0,
    };
    let spec = design_effects_spec(&design, Some("Sapphire"), &[], None, MachineSpec::default());
    assert_eq!(
        spec.inclusions.as_ref().map(|s| s.preset.as_str()),
        Some("Fine Silk")
    );
    assert!(spec.edge.width > 0.0);
    assert!(spec.facet_surfaces.is_empty(), "no solve, no surface words");
    assert_eq!(spec.machine, MachineSpec::default());
    // The record applies to a material exactly as the desktop's does.
    let sapphire = GemMaterial::sapphire();
    assert!(spec.apply_to_material(&sapphire).inclusions.is_some());
}

#[test]
fn the_stored_second_axis_is_read_for_a_uniaxial_stone_and_never_for_a_biaxial_one() {
    let mut design = design();
    design.render_effects.inclusions = InclusionEffects::of_preset("Fine Silk");
    design.render_effects.c_axis_override_enabled = true;
    design.render_effects.c_axis_tilt_deg = 30.0;
    design.render_effects.c_axis_azimuth_deg = 40.0;
    design.render_effects.c_axis_second_azimuth_deg = Some(10.0);

    let sapphire = GemMaterial::sapphire();
    let expected = orientation_override(&design.render_effects, &sapphire)
        .and_then(|(_, alpha)| alpha)
        .map(|axis| axis.to_array());
    assert!(expected.is_some());
    let spec = design_effects_spec(&design, Some("Sapphire"), &[], None, MachineSpec::default());
    assert_eq!(spec.inclusion_second_axis, expected);

    // A custom material is found by name among the session's (and only there).
    let mut custom = GemMaterial::sapphire();
    custom.name = "My Corundum".to_owned();
    let found = design_effects_spec(
        &design,
        Some("My Corundum"),
        &[custom],
        None,
        MachineSpec::default(),
    );
    assert_eq!(found.inclusion_second_axis, expected);
    assert_eq!(
        design_effects_spec(
            &design,
            Some("My Corundum"),
            &[],
            None,
            MachineSpec::default()
        )
        .inclusion_second_axis,
        None
    );

    // A biaxial stone carries its own Second Axis, and an unresolved name leaves it unset.
    let biaxial = design_effects_spec(
        &design,
        Some("Alexandrite"),
        &[],
        None,
        MachineSpec::default(),
    );
    assert_eq!(biaxial.inclusion_second_axis, None);
    assert_eq!(
        design_effects_spec(&design, None, &[], None, MachineSpec::default()).inclusion_second_axis,
        None
    );
    assert_eq!(
        design_effects_spec(
            &design,
            Some("No Such Stone"),
            &[],
            None,
            MachineSpec::default(),
        )
        .inclusion_second_axis,
        None
    );
}

/// The browser's Faceting Machine preference travels with the design's effects record and
/// reaches the surface scene the tracer takes.
#[test]
fn the_effects_carry_the_given_machine() {
    use pleochroma::optics::raytracer::surface::FacetingMachine;
    use pleochroma_cut_core::{SurfaceFinish, SurfaceGrade, TierSurface, templates::TEMPLATES};
    use pleochroma_editor::EditorSession;

    let template = &TEMPLATES[4];
    let mut design = EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        5,
    )
    .design;
    let index = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the template has a Pavilion Main tier");
    let id = design.tier_id_at(index).expect("the tier has an id");
    design.tier_surfaces.insert(
        id,
        TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Prepolish)),
    );
    assert!(design.has_surface());
    let solved = design.solve().expect("the template solves");
    let machine = FacetingMachine {
        arm_offset_deg: 90.0,
        ..FacetingMachine::DEFAULT
    };
    let spec = design_effects_spec(
        &design,
        None,
        &[],
        Some(&solved),
        MachineSpec::from_machine(&machine),
    );
    assert!(
        !spec.facet_surfaces.is_empty(),
        "the Prepolish tier writes surface words"
    );
    assert_eq!(spec.machine.arm_offset_deg, 90.0);
    let words = spec.surfaces();
    assert_eq!(
        spec.surface_scene(&words).machine.arm_offset_deg,
        90.0,
        "the surface scene traces with the given machine"
    );
}
