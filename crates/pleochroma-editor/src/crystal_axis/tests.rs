//! Tests of the Crystal Axis section's rules and edits.

use super::*;
use pleochroma::optics::inclusions::bragg::StructureSpec;
use pleochroma_cut_core::{
    ColorPresetId, EdgeAbrasionEffects, InclusionEffects, MaterialSelection, PrincipalDirection,
    StructureEffects, color_presets, orientation_through_table,
};

/// The section with the material's presets worked out for this one call.
fn axis_section(
    effects: &StoneRenderEffects,
    material: Option<&GemMaterial>,
    width: Option<f64>,
) -> AxisSection {
    let presets = material.map_or_else(Vec::new, color_presets);
    axis_section_with(effects, material, width, &presets)
}

/// The color preset edit with the material's presets worked out for this one call.
fn with_color_preset(
    effects: &StoneRenderEffects,
    material: &GemMaterial,
    index: usize,
) -> Result<StoneRenderEffects, AxisEditError> {
    with_color_preset_from(effects, material, &color_presets(material), index)
}

fn material(name: &str) -> GemMaterial {
    GemMaterial::by_name(name).expect("a built-in material")
}

fn tanzanite() -> GemMaterial {
    material("Tanzanite")
}

/// Effects with the axis set for this stone at `(tilt, azimuth)` and `second` as the Second
/// Axis turn.
fn set_axis(tilt: f64, azimuth: f64, second: Option<f64>) -> StoneRenderEffects {
    StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: tilt,
        c_axis_azimuth_deg: azimuth,
        c_axis_second_azimuth_deg: second,
        ..StoneRenderEffects::default()
    }
}

#[test]
fn set_for_this_stone_starts_from_the_materials_own_axis() {
    let off = StoneRenderEffects::default();
    let tourmaline = material("Tourmaline");
    let set = set_for_this_stone(&off, &tourmaline).expect("Tourmaline has an axis");
    assert!(set.c_axis_override_enabled);
    assert_eq!(set.c_axis_tilt_deg, 90.0);
    assert_eq!(set.c_axis_azimuth_deg, 0.0);
    let sapphire = material("Sapphire");
    let set = set_for_this_stone(&off, &sapphire).expect("Sapphire has an axis");
    assert!(set.c_axis_override_enabled);
    assert_eq!(set.c_axis_tilt_deg, 0.0);
    assert_eq!(set.c_axis_azimuth_deg, 0.0);
    assert_eq!(
        set_for_this_stone(&off, &material("Diamond")),
        Err(AxisEditError::NoAxis)
    );
    // A second call changes nothing.
    let again = set_for_this_stone(&set, &sapphire).expect("still an axis");
    assert_eq!(again, set);
}

#[test]
fn a_geometry_preset_leaves_the_second_axis_alone() {
    let tanzanite = tanzanite();
    let effects = set_axis(12.0, 34.0, Some(40.0));
    let next = with_geometry_preset(&effects, &tanzanite, AxisPreset::InTheTablePlane, None)
        .expect("a geometry preset needs no width");
    assert_eq!(next.c_axis_second_azimuth_deg, Some(40.0));
    assert_eq!(next.c_axis_tilt_deg, 90.0);
    assert_eq!(next.c_axis_azimuth_deg, 0.0);
    assert!(next.c_axis_override_enabled);
}

/// The width direction azimuth of a template's solved stone.
fn template_width_azimuth(template_index: i32) -> Option<f64> {
    let spec = crate::templates::template_spec(template_index)?;
    let session = crate::EditorSession::from_template(
        spec.fresh_spec(MaterialSelection::none()),
        template_index,
    );
    let solved = session.design.solve().ok()?;
    let planes = crate::solve_policy::design_to_gpu_planes_from_solved(&session.design, &solved);
    crate::stone_orientation::width_azimuth_deg_of_planes(&planes)
}

#[test]
fn along_the_width_needs_a_measured_width() {
    let tanzanite = tanzanite();
    let effects = set_axis(30.0, 10.0, None);
    assert_eq!(
        with_geometry_preset(&effects, &tanzanite, AxisPreset::AlongTheWidth, None),
        Err(AxisEditError::NoWidth)
    );
    let width = template_width_azimuth(8).expect("the template has a width direction");
    let next = with_geometry_preset(&effects, &tanzanite, AxisPreset::AlongTheWidth, Some(width))
        .expect("a measured width sets the preset");
    assert_eq!(next.c_axis_tilt_deg, 90.0);
    assert!(
        (next.c_axis_azimuth_deg - width).abs() < 1e-6,
        "azimuth {} against the width {width}",
        next.c_axis_azimuth_deg
    );
    // Along the Width lights for a width off the table axes; a width along +X is the same
    // line as In the Table Plane, which is listed first.
    assert_eq!(
        active_preset(&set_axis(90.0, 33.0, None), Some(33.0), &[]),
        Some(PresetChoice::Geometry(AxisPreset::AlongTheWidth))
    );
}

#[test]
fn a_color_preset_sets_both_axes() {
    let tanzanite = tanzanite();
    let presets = color_presets(&tanzanite);
    let index = presets
        .iter()
        .position(|preset| preset.id == ColorPresetId::BestBlueFaceUp)
        .expect("Tanzanite offers Best Blue Face-Up");
    let preset = presets[index];
    let next = with_color_preset(&StoneRenderEffects::default(), &tanzanite, index)
        .expect("the preset applies");
    assert!(next.c_axis_override_enabled);
    let tilt = preset.orientation.axis.tilt_deg();
    let azimuth = preset.orientation.axis.azimuth_deg();
    let turn = preset.orientation.second_turn_deg.expect("a turn");
    assert!(
        (next.c_axis_tilt_deg - tilt).abs() < 1e-6,
        "tilt {} against the preset's {tilt}",
        next.c_axis_tilt_deg
    );
    assert!(
        (next.c_axis_azimuth_deg - azimuth).abs() < 1e-6,
        "azimuth {} against the preset's {azimuth}",
        next.c_axis_azimuth_deg
    );
    let stored = next
        .c_axis_second_azimuth_deg
        .expect("the preset sets the Second Axis");
    assert!(
        (stored - turn).abs() < 1e-6,
        "turn {stored} against the preset's {turn}"
    );
    let active = active_preset(&next, None, &presets);
    assert_eq!(active, Some(PresetChoice::Color(index)));
    let expected_index = 3 + i32::try_from(index).expect("a small index");
    assert_eq!(active.map(PresetChoice::model_index), Some(expected_index));
    // No preset at or past the end of the list.
    assert_eq!(
        with_color_preset(&StoneRenderEffects::default(), &tanzanite, presets.len()),
        Err(AxisEditError::Unavailable)
    );
}

#[test]
fn as_material_keeps_the_angles_and_lights_no_preset() {
    let tanzanite = tanzanite();
    let presets = color_presets(&tanzanite);
    let effects = set_axis(90.0, 0.0, Some(40.0));
    let off = as_material(&effects);
    assert!(!off.c_axis_override_enabled);
    assert_eq!(off.c_axis_tilt_deg, 90.0);
    assert_eq!(off.c_axis_azimuth_deg, 0.0);
    assert_eq!(off.c_axis_second_azimuth_deg, Some(40.0));
    assert_eq!(active_preset(&off, Some(33.0), &presets), None);
    assert_eq!(second_turn(&off), None);
    assert_eq!(second_turn(&effects), Some(40.0));
    // Set for this stone, the axis lights the geometry preset it equals.
    assert_eq!(
        active_preset(&set_axis(90.0, 0.0, None), None, &presets),
        Some(PresetChoice::Geometry(AxisPreset::InTheTablePlane))
    );
}

#[test]
fn the_second_axis_note_shows_only_while_set_without_a_second_axis() {
    let tanzanite = tanzanite();
    let effects = as_material(&set_axis(90.0, 0.0, None));
    let off = axis_section(&effects, Some(&tanzanite), None);
    assert_eq!(off.note, "");
    assert!(!off.set_for_stone);
    let set = set_for_this_stone(&effects, &tanzanite).expect("Tanzanite has an axis");
    let section = axis_section(&set, Some(&tanzanite), None);
    assert_eq!(section.note, SECOND_AXIS_NOTE);
    assert!(section.set_for_stone);
    assert!(section.offers.available);
    assert!(section.offers.biaxial);
    assert!(!section.offers.width_preset_available);
    assert_eq!(section.second, None);
    let turned = with_second_axis(&set, &tanzanite, Some(40.0)).expect("Tanzanite is biaxial");
    let section = axis_section(&turned, Some(&tanzanite), None);
    assert_eq!(section.note, "");
    assert_eq!(section.second, Some(40.0));
    // Peridot is biaxial and pleochroic only weakly: no note.
    let peridot = material("Peridot");
    let set = set_for_this_stone(&StoneRenderEffects::default(), &peridot).expect("an axis");
    assert_eq!(axis_section(&set, Some(&peridot), None).note, "");
}

#[test]
fn a_missing_or_isotropic_material_has_no_section_controls() {
    let set = set_axis(30.0, 120.0, Some(40.0));
    let diamond = material("Diamond");
    for section in [
        axis_section(&set, None, Some(12.0)),
        axis_section(&set, Some(&diamond), Some(12.0)),
    ] {
        assert!(!section.offers.available);
        assert!(!section.offers.biaxial);
        assert!(!section.offers.width_preset_available);
        assert_eq!(section.biaxial_text, "");
        assert_eq!(section.color_presets, [] as [ColorPreset; 0]);
        assert_eq!(section.active, None);
        assert_eq!(section.note, "");
        assert_eq!(section.axis_angle_deg, None);
        assert_eq!(section.tilt_deg, 30.0);
        assert_eq!(section.azimuth_deg, 120.0);
        assert!(section.set_for_stone);
        assert_eq!(section.second, Some(40.0));
    }
    let sapphire = material("Sapphire");
    let section = axis_section(&set_axis(30.0, 120.0, None), Some(&sapphire), Some(12.0));
    assert!(section.offers.available);
    assert!(!section.offers.biaxial);
    assert_eq!(section.biaxial_text, "");
    assert!(section.offers.width_preset_available);
    let angle = section.axis_angle_deg.expect("an axis angle");
    assert!((angle - 30.0).abs() < 0.01, "{angle}");
}

#[test]
fn effects_edits_never_touch_the_render_physics() {
    let tanzanite = tanzanite();
    let physics = StoneRenderEffects {
        inclusion_sigma_s: 0.75,
        girdle_frosted: true,
        edge_rounding_radius: 0.012,
        inclusions: InclusionEffects::of_preset("Fine Silk"),
        structure: Some(StructureEffects::from_spec(
            &StructureSpec::default_for("Labradorite").expect("a structure spec"),
        )),
        edge_abrasion: EdgeAbrasionEffects {
            width: 0.02,
            alpha: 0.3,
            halo_rq_nm: 0.0,
        },
        ..StoneRenderEffects::default()
    };
    let keeps = |next: &StoneRenderEffects| {
        assert_eq!(next.inclusion_sigma_s, physics.inclusion_sigma_s);
        assert_eq!(next.girdle_frosted, physics.girdle_frosted);
        assert_eq!(next.edge_rounding_radius, physics.edge_rounding_radius);
        assert_eq!(next.inclusions, physics.inclusions);
        assert_eq!(next.structure, physics.structure);
        assert_eq!(next.edge_abrasion, physics.edge_abrasion);
    };
    let set = set_for_this_stone(&physics, &tanzanite).expect("an axis");
    keeps(&set);
    keeps(&as_material(&set));
    keeps(&with_angles(&physics, &tanzanite, 30.0, 120.0).expect("angles"));
    keeps(
        &with_geometry_preset(&physics, &tanzanite, AxisPreset::ThroughTheTable, None)
            .expect("a geometry preset"),
    );
    keeps(&with_color_preset(&physics, &tanzanite, 0).expect("a color preset"));
    keeps(&with_second_axis(&physics, &tanzanite, Some(40.0)).expect("a biaxial turn"));
}

#[test]
fn the_edit_errors_carry_their_messages() {
    assert_eq!(
        AxisEditError::NoAxis.message(),
        concat!("This material has no crystal axis to orient", ".")
    );
    assert_eq!(
        AxisEditError::NoWidth.message(),
        concat!(
            "Solve the design first: the width of the stone is not known yet",
            "."
        )
    );
    assert_eq!(
        AxisEditError::Unavailable.message(),
        concat!("That orientation is not available for this material", ".")
    );
    assert_eq!(
        SECOND_AXIS_NOTE,
        concat!(
            "Second axis not set; the color across the first axis is approximate",
            "."
        )
    );
    // A uniaxial material has a crystal axis but no Second Axis; an isotropic one has none.
    let sapphire = material("Sapphire");
    assert_eq!(
        with_second_axis(&StoneRenderEffects::default(), &sapphire, Some(20.0)),
        Err(AxisEditError::Unavailable)
    );
    assert_eq!(
        with_angles(
            &StoneRenderEffects::default(),
            &material("Diamond"),
            10.0,
            20.0
        ),
        Err(AxisEditError::NoAxis)
    );
}

/// The optic-axis angle meets its limits and a textbook value: forsterite-rich peridot
/// (1.654, 1.672, 1.690) has 2V close to 90 degrees.
#[test]
fn the_optic_axis_angle_meets_its_limits() {
    let degrees = |n: [f32; 3]| optic_axis_angle(n[0], n[1], n[2]).map(f32::to_degrees);
    assert!(degrees([1.5, 1.5, 1.6]).is_some_and(|v| v.abs() < 1e-3));
    assert!(degrees([1.5, 1.6, 1.6]).is_some_and(|v| (v - 90.0).abs() < 1e-3));
    assert!(degrees([1.654, 1.672, 1.690]).is_some_and(|v| (v - 45.0).abs() < 1.5));
    assert_eq!(optic_axis_angle(1.6, 1.6, 1.6), None);
}

/// The two optic axes lie in the gamma-alpha plane at V either side of gamma, and the middle
/// principal direction is perpendicular to both gamma and alpha.
#[test]
fn the_optic_axes_and_middle_direction_follow_the_frame() {
    let axes = EffectiveAxes {
        gamma: Vec3::Y,
        alpha: Some(Vec3::X),
        optic_half_angle: Some(30.0_f32.to_radians()),
    };
    let [first, second] = axes.optic_axes().expect("a biaxial stone");
    assert!((first.dot(Vec3::Y) - 30.0_f32.to_radians().cos()).abs() < 1e-6);
    assert!((first.x + second.x).abs() < 1e-6 && first.z.abs() < 1e-6);
    let beta = axes.beta().expect("a biaxial stone");
    assert!(beta.dot(Vec3::Y).abs() < 1e-6 && beta.dot(Vec3::X).abs() < 1e-6);
    let uniaxial = EffectiveAxes {
        gamma: Vec3::Y,
        alpha: None,
        optic_half_angle: None,
    };
    assert_eq!(uniaxial.optic_axes(), None);
    assert_eq!(uniaxial.beta(), None);
}

#[test]
fn the_geometry_presets_light_up_for_the_axis_they_set() {
    let width = Some(33.0);
    let lit = |tilt, azimuth| active_preset(&set_axis(tilt, azimuth, None), width, &[]);
    assert_eq!(
        lit(0.0, 0.0),
        Some(PresetChoice::Geometry(AxisPreset::ThroughTheTable))
    );
    // The azimuth means nothing at tilt 0.
    assert_eq!(
        lit(0.0, 123.0),
        Some(PresetChoice::Geometry(AxisPreset::ThroughTheTable))
    );
    assert_eq!(
        lit(90.0, 0.0),
        Some(PresetChoice::Geometry(AxisPreset::InTheTablePlane))
    );
    assert_eq!(
        lit(90.0, 33.0),
        Some(PresetChoice::Geometry(AxisPreset::AlongTheWidth))
    );
    // The same line from the other side.
    assert_eq!(
        lit(90.0, 213.0),
        Some(PresetChoice::Geometry(AxisPreset::AlongTheWidth))
    );
    assert_eq!(lit(45.0, 10.0), None);
    // "As Material" lights nothing, and without a width the third preset cannot light.
    assert_eq!(
        active_preset(&StoneRenderEffects::default(), width, &[]),
        None
    );
    assert_eq!(active_preset(&set_axis(90.0, 33.0, None), None, &[]), None);
}

#[test]
fn a_color_preset_lights_up_only_with_its_second_axis() {
    let presets = color_presets(&tanzanite());
    assert_eq!(presets.len(), 2, "Best Blue Face-Up and Violet Face-Up");
    let blue = presets[0];
    let axis = (
        blue.orientation.axis.tilt_deg(),
        blue.orientation.axis.azimuth_deg(),
    );
    let turn = blue.orientation.second_turn_deg.expect("a turn");
    assert_eq!(
        active_preset(&set_axis(axis.0, axis.1, Some(turn)), None, &presets),
        Some(PresetChoice::Color(0))
    );
    // The same axis with another turn is a different orientation: no color preset, and the
    // axis is in the table plane, so the geometry preset "In the Table Plane" lights.
    assert_eq!(
        active_preset(
            &set_axis(axis.0, axis.1, Some(turn + 40.0)),
            Some(10.0),
            &presets
        ),
        Some(PresetChoice::Geometry(AxisPreset::InTheTablePlane))
    );
    // Violet Face-Up (gamma through the table) wins over Through the Table.
    let violet = presets[1];
    let violet_axis = (
        violet.orientation.axis.tilt_deg(),
        violet.orientation.axis.azimuth_deg(),
    );
    let violet_turn = violet.orientation.second_turn_deg.expect("a turn");
    assert_eq!(
        active_preset(
            &set_axis(violet_axis.0, violet_axis.1, Some(violet_turn)),
            None,
            &presets
        ),
        Some(PresetChoice::Color(1))
    );
    assert_eq!(
        active_preset(
            &set_axis(violet_axis.0, violet_axis.1, None),
            None,
            &presets
        ),
        Some(PresetChoice::Geometry(AxisPreset::ThroughTheTable))
    );
}

#[test]
fn the_color_preset_orientations_put_the_named_direction_through_the_table() {
    let presets = color_presets(&tanzanite());
    for preset in presets {
        let wanted = orientation_through_table(preset.through_table);
        assert_eq!(preset.orientation, wanted);
    }
    assert_eq!(
        color_presets(&tanzanite())[0].id,
        ColorPresetId::BestBlueFaceUp
    );
    assert_eq!(
        color_presets(&tanzanite())[0].through_table,
        PrincipalDirection::Alpha
    );
}

#[test]
fn the_second_axis_note_is_for_the_trichroic_materials_and_pleochroic_custom_ones() {
    assert!(needs_second_axis_note(&tanzanite()));
    for name in ["Alexandrite", "Andalusite"] {
        let material = GemMaterial::by_name(name).expect("a built-in material");
        assert!(needs_second_axis_note(&material), "{name}");
    }
    // Peridot is biaxial and pleochroic but weakly so: no note. Uniaxial: nothing to set.
    for name in ["Peridot", "Sapphire", "Topaz", "Diamond"] {
        let material = GemMaterial::by_name(name).expect("a built-in material");
        assert!(!needs_second_axis_note(&material), "{name}");
    }
    // A custom biaxial material with a pleochroic tensor gets it.
    let mut custom = tanzanite();
    custom.name = "My Tanzanite".to_string();
    assert!(needs_second_axis_note(&custom));
    // A custom biaxial material whose tensor has equal sets and no middle ray gets none.
    custom.absorption = pleochroma::optics::absorption::AbsorptionTensor::isotropic(
        custom.absorption.o_ray.clone(),
    );
    assert!(!needs_second_axis_note(&custom));
}

#[test]
fn the_angle_to_the_table_normal_is_the_tilt_of_the_line() {
    assert!(angle_to_table_normal_deg(Vec3::Y).abs() < 1e-4);
    assert!(angle_to_table_normal_deg(Vec3::NEG_Y).abs() < 1e-4);
    assert!((angle_to_table_normal_deg(Vec3::X) - 90.0).abs() < 1e-3);
    let tilted = CrystalAxis::slider_direction(35.0, 200.0);
    assert!((angle_to_table_normal_deg(tilted) - 35.0).abs() < 1e-2);
    assert!((angle_to_table_normal_deg(-tilted) - 35.0).abs() < 1e-2);
    assert!(angle_to_table_normal_deg(Vec3::ZERO).abs() < 1e-4);
}

#[test]
fn the_section_and_the_color_preset_edit_take_a_worked_out_list() {
    let tanzanite = tanzanite();
    let presets = color_presets(&tanzanite);
    let off = StoneRenderEffects::default();
    let width = Some(33.0);
    let section = axis_section_with(&off, Some(&tanzanite), width, &presets);
    assert_eq!(section.color_presets, presets);
    // A shorter list is shown as passed: the section works nothing out itself.
    let one = axis_section_with(&off, Some(&tanzanite), width, &presets[..1]);
    assert_eq!(one.color_presets, presets[..1]);
    assert_eq!(
        with_color_preset_from(&off, &tanzanite, &presets[..1], 1),
        Err(AxisEditError::Unavailable)
    );
    assert_eq!(
        with_color_preset_from(&off, &tanzanite, &presets, presets.len()),
        Err(AxisEditError::Unavailable)
    );
    // An isotropic material has no controls, whatever list the caller passes.
    let diamond = material("Diamond");
    let passed = color_presets(&tanzanite);
    assert_eq!(
        axis_section_with(&off, Some(&diamond), width, &passed),
        axis_section_with(&off, Some(&diamond), width, &[])
    );
    assert_eq!(
        with_color_preset_from(&off, &diamond, &passed, 0),
        Err(AxisEditError::NoAxis)
    );
}
