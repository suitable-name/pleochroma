//! Sizing the zones of the materials that scale with the stone for the context's stone width.

use crate::{bridge::render_thread::RenderContext, gui::color_pattern::follow};
use pleochroma::{optics::materials::GemMaterial, render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM};
use pleochroma_editor::color_pattern::records::install_decoded_zoning;
use std::sync::Arc;

/// The materials a sizing changes, by their place in the list, and what could not be scaled as
/// (material, sentence).
type Sizing = (Vec<(usize, GemMaterial)>, Vec<(String, String)>);

/// Sizes the zones of every material that scales with the stone for the context's stone width.
///
/// Does nothing when they have that size. Returns whether the list changed. A width of 0 or less
/// means the default width; zones that cannot be scaled leave their material in its base color
/// and are kept as a problem to tell. The scaling starts from the stored unit geometry each time.
///
/// It never puts a material into `material_override`: who chooses a view's material sizes the
/// list first and resolves the material from it afterwards.
pub fn size_relative_materials(ctx: &mut RenderContext) -> bool {
    let width = effective_width(ctx.stone_width_mm);
    if !ctx.relative_zones.needs(width) {
        return false;
    }
    let (sized, problems) = sized_entries(ctx, width);
    let changed = !sized.is_empty();
    // The list is copied only while a job holds it, and only when a size differs.
    if changed {
        let materials = Arc::make_mut(&mut ctx.custom_materials);
        for (at, material) in sized {
            materials[at] = material;
        }
        ctx.dirty = true;
    }
    ctx.relative_zones.sized(width, problems);
    if changed {
        // The zones were installed on the material's own axis; a pattern that follows the
        // Crystal Axis takes the design's axis again.
        follow::follow_context(ctx);
    }
    changed
}

fn effective_width(width_mm: f32) -> f64 {
    if width_mm > 0.0 {
        f64::from(width_mm)
    } else {
        f64::from(PHYSICS_DEFAULT_STONE_WIDTH_MM)
    }
}

/// The entries of the list that differ at a stone `width_mm` wide, and the problems of that size.
fn sized_entries(ctx: &RenderContext, width_mm: f64) -> Sizing {
    let mut changed = Vec::new();
    let mut problems = Vec::new();
    for (name, unit) in ctx.relative_zones.iter() {
        let Some((at, material)) = ctx
            .custom_materials
            .iter()
            .enumerate()
            .find(|(_, material)| material.name.eq_ignore_ascii_case(name))
        else {
            continue;
        };
        let mut sized = material.clone();
        if let Err(sentence) = install_decoded_zoning(&mut sized, unit, true, width_mm) {
            sized.zoning = None;
            problems.push((material.name.clone(), sentence));
        }
        if sized != *material {
            changed.push((at, sized));
        }
    }
    (changed, problems)
}

#[cfg(test)]
mod tests {
    use super::size_relative_materials;
    use crate::{
        bridge::render_thread::RenderContext,
        gui::rough_colour::test_store::{absorber, watermelon},
    };
    use pleochroma::optics::{
        materials::GemMaterial,
        zoning::{ZoneShape, ZonedAbsorption},
    };
    use pleochroma_cut_core::rough_plan::zoned_plan::make_relative;
    use pleochroma_editor::color_pattern::records::install_decoded_zoning;
    use std::sync::Arc;

    /// The rod of 3 mm for a stone 6 mm wide, as stored: half the width.
    fn unit() -> ZonedAbsorption {
        make_relative(&watermelon(), 6.0).expect("a unit rod")
    }

    fn named(name: &str) -> GemMaterial {
        let mut material = GemMaterial::diamond();
        material.name = name.to_owned();
        material
    }

    fn context() -> RenderContext {
        let mut fixed = named("Fixed").with_zoning(watermelon());
        fixed.name = "Fixed".to_owned();
        let mut ctx = RenderContext {
            custom_materials: Arc::new(vec![named("Layered"), fixed, named("Plain")]),
            ..RenderContext::default()
        };
        ctx.relative_zones.set("layered", Some(unit()));
        ctx.relative_zones.set("Gone", Some(unit()));
        ctx
    }

    fn radius(material: &GemMaterial) -> f64 {
        let zoning = material.zoning.as_ref().expect("zones");
        let ZoneShape::CoaxialCylinder { r_out, .. } = zoning.zones[0].shape else {
            panic!("the rod is a cylinder");
        };
        r_out
    }

    #[test]
    fn a_new_width_scales_the_zones_in_memory_from_their_stored_size() {
        let mut ctx = context();
        let others = ctx.custom_materials[1..].to_vec();
        let mut at_first = None;
        for (step, (width, expected, changes)) in [
            (13.0_f32, 6.5, true),
            (7.0, 3.5, true),
            (13.0, 6.5, true),
            (0.0, 3.5, true),
            (-1.0, 3.5, false),
        ]
        .into_iter()
        .enumerate()
        {
            ctx.stone_width_mm = width;
            ctx.dirty = false;
            assert_eq!(size_relative_materials(&mut ctx), changes, "{step}");
            assert_eq!(ctx.dirty, changes, "{step}");
            let layered = &ctx.custom_materials[0];
            assert!((radius(layered) - expected).abs() < 1e-9, "{step}");
            match step {
                0 => at_first = Some(layered.clone()),
                2 => assert_eq!(Some(layered), at_first.as_ref()),
                _ => {}
            }
            assert_eq!(ctx.custom_materials[1..], others[..]);
            assert_eq!(ctx.custom_materials.len(), 3, "a name without a material adds none");
            assert_eq!(ctx.relative_zones.take_problems(), [] as [(String, String); 0]);
            assert!(ctx.material_override.is_none());
        }
    }

    #[test]
    fn the_same_width_changes_nothing() {
        let mut ctx = context();
        ctx.stone_width_mm = 13.0;
        assert!(size_relative_materials(&mut ctx));
        let held = Arc::clone(&ctx.custom_materials);
        ctx.dirty = false;
        assert!(!size_relative_materials(&mut ctx));
        assert!(Arc::ptr_eq(&held, &ctx.custom_materials) && !ctx.dirty);

        ctx.relative_zones.set("Layered", Some(unit()));
        assert!(!size_relative_materials(&mut ctx));
        assert!(Arc::ptr_eq(&held, &ctx.custom_materials) && !ctx.dirty);

        let mut plain = RenderContext {
            custom_materials: Arc::new(vec![named("Plain")]),
            stone_width_mm: 13.0,
            ..RenderContext::default()
        };
        plain.dirty = false;
        assert!(!size_relative_materials(&mut plain));
        assert!(!plain.dirty);
        assert!(!plain.relative_zones.needs(13.0));
    }

    #[test]
    fn zones_that_cannot_be_scaled_are_told_and_come_back() {
        let mut soft = unit();
        soft.boundary_softness_mm = 100.0;
        let mut material = named("Soft");
        install_decoded_zoning(&mut material, &soft, true, 7.0).expect("fits 7 mm");
        let mut ctx = RenderContext {
            custom_materials: Arc::new(vec![material]),
            ..RenderContext::default()
        };
        ctx.relative_zones.set("Soft", Some(soft));

        ctx.stone_width_mm = 13.0;
        assert!(size_relative_materials(&mut ctx));
        let entry = &ctx.custom_materials[0];
        assert!(entry.zoning.is_none());
        assert_eq!(entry.absorption, absorber(480.0, 0.05).tensor);
        assert_eq!(
            ctx.relative_zones.take_problems(),
            [(
                "Soft".to_owned(),
                "The zones of 'Soft' cannot be scaled to a stone 13 mm wide".to_owned()
            )]
        );
        assert_eq!(ctx.relative_zones.take_problems(), [] as [(String, String); 0]);

        ctx.stone_width_mm = 7.0;
        assert!(size_relative_materials(&mut ctx));
        assert!(ctx.custom_materials[0].zoning.is_some());
        assert_eq!(ctx.relative_zones.take_problems(), [] as [(String, String); 0]);
    }
}
