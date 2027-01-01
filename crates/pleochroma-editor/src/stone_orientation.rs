//! A stone's crystal orientation for every consumer outside the live render.
//!
//! Every consumer that traces or scores a stone: the Optimize, Sweep, Tune, Baseline, Trials,
//! Retarget and Verdict scoring scenes, the tilt profile, Compare, the swatches, the command
//! line and the web app.
//!
//! The rule is the render's: the design's own Crystal Axis (its `[render_effects]`
//! override) beats the material's default, which beats the built-in's axis.
//! A custom material's default is baked into the material itself
//! (`pleochroma_cut_core::material::with_default_orientation`), so the only thing resolved
//! here is the design's own setting. With the override off the material comes back
//! untouched, which keeps a design that never set an axis byte-identical.
//!
//! The orientation step ([`with_orientation`]) mirrors the render's orientation step: the axis
//! filters, the isotropic guard, the biaxial-only Second Axis, the zoning follow and the
//! rebasing of a custom material's own inclusions when the stone is turned.
//!
//! It also measures a solved stone's width direction ([`width_azimuth_deg_of_planes`]) for the
//! Crystal Axis section's Along the Width preset.

use glam::{DVec3, Vec3};
use pleochroma::{
    cast::f64_to_f32,
    geometry::{
        GpuFacetPlane,
        stone_metrics::{caliper_frame, measure_solid_with_vertices},
    },
    optics::{
        birefringence::alpha_axis_from_turn,
        inclusions::CrystalFrame,
        materials::{GemMaterial, OpticalCharacter},
        zoning::ZoneFrame,
    },
    render_setup::materials::usable_axis,
};
use pleochroma_cut_core::{CrystalAxis, StoneRenderEffects, stone_orientation, width_azimuth_deg};

/// The pair `material_for_stone_oriented` takes.
///
/// It is `pleochroma::render_setup::material_for_stone_oriented`'s orientation: the Crystal Axis
/// (gamma) and the optional Second Axis (alpha).
pub type Orientation = (Vec3, Option<Vec3>);

/// The orientation `effects` gives `material`, or `None` when the stone keeps the material's
/// own axes: the override is off, or the material is isotropic (its axis is hidden everywhere).
///
/// The Crystal Axis is the slider vector ([`CrystalAxis::slider_direction`]), so a design
/// that already carried an axis renders with the same bits; an angle that is not finite
/// counts as zero, as in the sanitised orientation, so the vector is always finite. A Second
/// Axis turn is taken about the canonical axis line (`CrystalOrientation::alpha`). Alpha is
/// a line, so its sign does not matter, but a turn about the slider vector would run the
/// other way round at tilt 90 and azimuth 180 or more. An axis without a turn, on a material
/// with a baked Second Axis, gets that material's own completion (turn zero), never the
/// alpha of a different axis.
#[must_use]
pub fn orientation_override(
    effects: &StoneRenderEffects,
    material: &GemMaterial,
) -> Option<Orientation> {
    if material.optical_character == OpticalCharacter::Isotropic {
        return None;
    }
    let orientation = stone_orientation(effects, None)?;
    let narrow = |v: f64| if v.is_finite() { f64_to_f32(v) } else { 0.0 };
    let gamma = CrystalAxis::slider_direction(
        narrow(effects.c_axis_tilt_deg),
        narrow(effects.c_axis_azimuth_deg),
    );
    let alpha = match orientation.alpha() {
        Some(alpha) => Some(alpha),
        None if material.alpha_axis.is_some() => {
            Some(alpha_axis_from_turn(orientation.gamma(), 0.0))
        }
        None => None,
    };
    Some((gamma, alpha))
}

/// `material` with `orientation` applied under the render's own rules.
///
/// These are the orientation step of `pleochroma::render_setup::apply_material_overrides`
/// without its scattering, inclusion-spec, edge-rounding and size steps, so a scoring scene
/// keeps the unsized material's scale: the axes pass the render's filter ([`usable_axis`]),
/// an isotropic material ignores them, and only a biaxial one takes the Second Axis. Zones
/// that follow the Crystal Axis take the final axis, and a custom material's own inclusions
/// turn with the stone, as in the render.
#[must_use]
pub fn with_orientation(material: GemMaterial, orientation: Option<Orientation>) -> GemMaterial {
    let (c_axis_override, alpha_axis_override) = match orientation {
        Some((gamma, alpha)) => (Some(gamma), alpha),
        None => (None, None),
    };
    orient_by(
        material,
        c_axis_override.and_then(usable_axis),
        alpha_axis_override.and_then(usable_axis),
    )
}

/// [`with_orientation`] with the two axes already through [`usable_axis`].
///
/// `c_axis` is the usable Crystal Axis, `alpha_override` the usable Second Axis.
fn orient_by(
    mut material: GemMaterial,
    c_axis: Option<Vec3>,
    alpha_override: Option<Vec3>,
) -> GemMaterial {
    let c_turned = if let Some(axis) = c_axis
        && material.optical_character != OpticalCharacter::Isotropic
    {
        material.c_axis = axis;
        true
    } else {
        false
    };
    let alpha_turned = if let Some(alpha) = alpha_override
        && material.biaxial_delta_beta_alpha.is_some()
    {
        material.alpha_axis = Some(alpha);
        true
    } else {
        false
    };
    if let Some(zoning) = material.zoning.as_mut()
        && zoning.follows_axis
    {
        zoning.frame = ZoneFrame::along_axis(material.c_axis.as_dvec3());
    }
    if (c_turned || alpha_turned)
        && let Some(set) = material.inclusions
    {
        let second = if material.biaxial_delta_beta_alpha.is_some() {
            material.alpha_axis
        } else {
            alpha_override
        };
        let to = CrystalFrame::new(material.c_axis, second);
        material = material.with_inclusions(set.rebased(&to));
    }
    material
}

/// `material` carrying the Crystal Axis of `effects` ([`orientation_override`]); the material
/// itself when the design sets none.
#[must_use]
pub fn oriented_for_effects(material: GemMaterial, effects: &StoneRenderEffects) -> GemMaterial {
    let orientation = orientation_override(effects, &material);
    with_orientation(material, orientation)
}

/// The azimuth, in degrees `[0, 180)`, of the width direction of the stone `planes` bound: the
/// rotating-caliper minimum width of its outline (`CaliperFrame::width_dir`), or `None` without
/// a closed stone.
///
/// The width direction is the direction of a facet index (`width_azimuth_deg`), the direction
/// of `pleochroma_cut_core::AxisPreset::AlongTheWidth`.
#[must_use]
pub fn width_azimuth_deg_of_planes(planes: &[GpuFacetPlane]) -> Option<f64> {
    let converted: Vec<(DVec3, f64)> = planes
        .iter()
        .map(|plane| {
            (
                DVec3::new(
                    f64::from(plane.normal[0]),
                    f64::from(plane.normal[1]),
                    f64::from(plane.normal[2]),
                ),
                -f64::from(plane.d),
            )
        })
        .collect();
    let (_, vertices) = measure_solid_with_vertices(&converted)?;
    let outline: Vec<(f64, f64)> = vertices.iter().map(|v| (v.x, v.z)).collect();
    width_azimuth_deg(caliper_frame(&outline)?.width_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis_on(tilt: f64, azimuth: f64, second: Option<f64>) -> StoneRenderEffects {
        StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_tilt_deg: tilt,
            c_axis_azimuth_deg: azimuth,
            c_axis_second_azimuth_deg: second,
            ..StoneRenderEffects::default()
        }
    }

    fn built_in(name: &str) -> GemMaterial {
        GemMaterial::by_name(name).expect("a built-in material")
    }

    /// A design that never set an axis leaves every material exactly as it was.
    #[test]
    fn a_design_without_an_axis_changes_nothing() {
        let effects = StoneRenderEffects::default();
        for name in ["Diamond", "Sapphire", "Tourmaline", "Tanzanite"] {
            let material = built_in(name);
            assert_eq!(orientation_override(&effects, &material), None, "{name}");
            assert_eq!(
                oriented_for_effects(material.clone(), &effects),
                material,
                "{name}"
            );
        }
    }

    /// The axis of an enabled override is the slider vector, bit for bit.
    #[test]
    fn an_enabled_axis_is_the_slider_vector() {
        let effects = axis_on(30.0, 120.0, None);
        let (gamma, alpha) =
            orientation_override(&effects, &built_in("Sapphire")).expect("sapphire is anisotropic");
        let expected = CrystalAxis::slider_direction(30.0, 120.0);
        assert_eq!(
            gamma.to_array().map(f32::to_bits),
            expected.to_array().map(f32::to_bits)
        );
        assert_eq!(alpha, None);
        assert_eq!(
            oriented_for_effects(built_in("Sapphire"), &effects).c_axis,
            expected
        );
    }

    /// An isotropic material hides the axis: nothing reaches it.
    #[test]
    fn an_isotropic_material_ignores_the_axis() {
        let effects = axis_on(30.0, 120.0, Some(40.0));
        let diamond = built_in("Diamond");
        assert_eq!(orientation_override(&effects, &diamond), None);
        assert_eq!(oriented_for_effects(diamond.clone(), &effects), diamond);
    }

    /// The Second Axis reaches a biaxial material only, and is perpendicular to the axis.
    #[test]
    fn the_second_axis_reaches_a_biaxial_material_only() {
        let effects = axis_on(90.0, 0.0, Some(37.0));

        let tanzanite = oriented_for_effects(built_in("Tanzanite"), &effects);
        let alpha = tanzanite.alpha_axis.expect("tanzanite is biaxial");
        assert!(alpha.dot(tanzanite.c_axis).abs() < 1e-5);
        assert!((alpha.length() - 1.0).abs() < 1e-5);

        let sapphire = oriented_for_effects(built_in("Sapphire"), &effects);
        assert_eq!(
            sapphire.alpha_axis, None,
            "a uniaxial material has no alpha"
        );
        assert_eq!(sapphire.c_axis, CrystalAxis::slider_direction(90.0, 0.0));
    }

    /// With a turn of zero the Second Axis is the material's own completion.
    #[test]
    fn turn_zero_is_the_materials_own_completion() {
        let effects = axis_on(40.0, 10.0, Some(0.0));
        let tanzanite = oriented_for_effects(built_in("Tanzanite"), &effects);
        let alpha = tanzanite.alpha_axis.expect("tanzanite is biaxial");
        // The turn is taken about the canonical (f64) axis line, not the f32 slider vector, so
        // the two completions agree as lines to rounding, not bit for bit.
        let completion = alpha_axis_from_turn(tanzanite.c_axis, 0.0);
        assert!(
            alpha.dot(completion).abs() > 1.0 - 1e-6,
            "{alpha:?} vs {completion:?}"
        );
    }

    /// With no axis set the size rule through the design is the plain one, bit for bit; with
    /// an axis set the stone is oriented.
    #[test]
    fn the_design_size_rule_is_plain_without_an_axis_and_oriented_with_one() {
        use crate::material_lookup::design_stone_material;
        use pleochroma::render_setup::{material_for_stone, material_for_stone_oriented};

        let mut design = crate::EditorSession::fresh().design;
        design.girdle_diameter_mm = Some(8.0);
        for name in ["Tourmaline", "Sapphire", "Tanzanite", "Diamond"] {
            let material = built_in(name);
            design.material.name = Some(name.to_owned());
            let stone = design_stone_material(&design, &[]).expect("a built-in material");
            assert_eq!(
                stone.rated(&design, &[]),
                material_for_stone(material.clone(), 8.0, &[]),
                "{name}: no axis"
            );
            assert_eq!(
                material_for_stone(material.clone(), 8.0, &[]),
                material_for_stone_oriented(material, 8.0, &[], None),
                "{name}: the plain rule is the oriented rule with none"
            );
        }

        design.render_effects = axis_on(0.0, 0.0, None);
        let tourmaline = built_in("Tourmaline");
        design.material.name = Some(tourmaline.name.clone());
        let oriented = design_stone_material(&design, &[])
            .expect("tourmaline")
            .rated(&design, &[]);
        assert_eq!(
            oriented.c_axis,
            Vec3::Y,
            "tilt 0 stands the axis through the table"
        );
        assert_ne!(oriented, material_for_stone(tourmaline, 8.0, &[]));
    }

    /// A pattern that follows the Crystal Axis is turned to the design's axis by every scoring
    /// scene; a pattern that does not follow is never touched.
    #[test]
    fn a_following_pattern_takes_the_designs_axis_in_the_scoring_scenes() {
        use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
        let zoned = |name: &str, axis: PatternAxis| {
            let mut pattern = template(TemplateId::Bicolor, axis);
            for at in pattern.unsolved_colors() {
                pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]);
            }
            let mut material = built_in("Sapphire");
            material.name = name.to_owned();
            material.zoning = pattern.to_zoned().expect("converts");
            material
        };
        let effects = axis_on(90.0, 0.0, None);

        let fan = oriented_for_effects(
            zoned("Scoring Follow Fan", PatternAxis::FollowsCrystalAxis),
            &effects,
        );
        let frame = fan.zoning.as_ref().expect("zoned").frame;
        // A line: either end of it counts.
        assert!(
            frame
                .direction(glam::DVec3::Y)
                .dot(fan.c_axis.as_dvec3())
                .abs()
                > 1.0 - 1e-6,
            "the zones' axis lies on the design's Crystal Axis"
        );

        // The same name and a fixed pattern: the zones' own flag decides, not the name.
        let fixed =
            oriented_for_effects(zoned("Scoring Follow Fan", PatternAxis::ACROSS), &effects);
        assert_eq!(
            fixed.zoning,
            zoned("Scoring Follow Fan", PatternAxis::ACROSS).zoning,
            "a pattern that does not follow is not touched"
        );
    }

    /// The Second Axis is the same LINE whichever side of the table the slider vector points
    /// to: at tilt 90 an azimuth of 200 is the axis line of azimuth 20.
    #[test]
    fn the_second_axis_is_the_same_line_for_either_end_of_the_axis() {
        let tanzanite = built_in("Tanzanite");
        let (_, alpha_a) =
            orientation_override(&axis_on(90.0, 200.0, Some(30.0)), &tanzanite).expect("biaxial");
        let (_, alpha_b) =
            orientation_override(&axis_on(90.0, 20.0, Some(30.0)), &tanzanite).expect("biaxial");
        let (alpha_a, alpha_b) = (
            alpha_a.expect("a turn is set"),
            alpha_b.expect("a turn is set"),
        );
        assert!(
            alpha_a.dot(alpha_b).abs() > 1.0 - 1e-5,
            "{alpha_a:?} vs {alpha_b:?}"
        );
    }

    /// A design with an axis and no turn, on a material that holds a baked Second Axis, gets
    /// the completion of ITS axis, never the baked alpha of a different one.
    #[test]
    fn a_baked_second_axis_does_not_follow_a_different_design_axis() {
        let mut material = built_in("Tanzanite");
        material.alpha_axis = Some(alpha_axis_from_turn(Vec3::Y, 60.0));
        let effects = axis_on(90.0, 0.0, None);
        let resolved = oriented_for_effects(material, &effects);
        // The completion of the design's axis, as a line and to rounding (the turn is built about
        // the canonical axis line, which differs from the f32 slider vector in the last bits).
        let alpha = resolved.alpha_axis.expect("tanzanite is biaxial");
        let completion = alpha_axis_from_turn(resolved.c_axis, 0.0);
        assert!(
            alpha.dot(completion).abs() > 1.0 - 1e-6,
            "{alpha:?} vs {completion:?}"
        );
    }

    /// An angle that is not finite counts as zero, as in the sanitised orientation: the slider
    /// vector stays finite and equals the one for angles 0 and the other angle.
    #[test]
    fn a_non_finite_angle_gives_a_finite_axis() {
        let effects = axis_on(f64::NAN, 30.0, None);
        let (gamma, _) =
            orientation_override(&effects, &built_in("Sapphire")).expect("sapphire is anisotropic");
        assert!(gamma.is_finite(), "{gamma:?}");
        let expected = CrystalAxis::slider_direction(0.0, 30.0);
        assert_eq!(
            gamma.to_array().map(f32::to_bits),
            expected.to_array().map(f32::to_bits)
        );
    }

    /// A custom material's own inclusions turn with the stone: the oriented set equals the one
    /// the render's full override stack gives for the same Crystal Axis.
    #[test]
    fn a_custom_materials_own_inclusions_turn_with_the_stone() {
        use pleochroma::{
            optics::inclusions::{CrystalDir, CrystalFrame, Family, FamilyKind},
            render_setup::{MaterialOverrides, apply_material_overrides_with_inclusions},
        };

        let families = [Family {
            kind: FamilyKind::Needle,
            dir: CrystalDir::AlongC,
            sigma: 0.2,
            p: 2,
            lobe: 0.05,
            rho: 0.0,
        }];
        let stored = CrystalFrame::new(Vec3::Y, Some(Vec3::X)).resolve(&families);
        let custom = built_in("Sapphire").with_inclusions(stored);
        assert!(custom.inclusions.is_some(), "the custom carries a set");
        let effects = axis_on(90.0, 0.0, None);
        let (gamma, alpha) = orientation_override(&effects, &custom).expect("anisotropic");
        let expected = apply_material_overrides_with_inclusions(
            custom.clone(),
            &MaterialOverrides {
                inclusion_sigma_s: 0.0,
                c_axis_override: Some(gamma),
                alpha_axis_override: alpha,
                edge_rounding_radius: 0.0,
                stone_width_mm: 0.0,
            },
            None,
            None,
        );
        let oriented = oriented_for_effects(custom.clone(), &effects);
        assert_eq!(oriented.inclusions, expected.inclusions);
        assert_ne!(
            oriented.inclusions, custom.inclusions,
            "the set turned with the stone"
        );
    }
}
