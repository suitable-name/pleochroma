//! "Follows Crystal Axis": a pattern whose zones turn with the stone's Crystal Axis.
//!
//! The pattern is stored with the table-normal frame (`PatternAxis::FollowsCrystalAxis::frame`),
//! so a consumer that knows nothing of the stone's axis draws it the way it always drew a
//! pattern. This module turns the zones to the axis wherever the axis is known
//! (`pleochroma_cut_core::material::pattern::follow_c_axis`: the zones' `+Y` goes onto the axis
//! line). The mode is stored on the zones themselves (`ZonedAbsorption::follows_axis`, set by
//! `ColorPattern::to_zoned`), so every surface turns the zones the same way, with no library
//! read.
//!
//! # Where the zones are turned
//!
//! The axis is the resolved material's own `c_axis`: the design's setting when it has one,
//! else the custom material's stored default, else the built-in's.
//!
//! * [`reframe_material`]: a material whose axis is already resolved (the catalogue
//!   thumbnails and the material editor's save). Stored-zone installs, and with them the
//!   sizing for a stone width, turn the zones the same way inside the editor's
//!   `install_decoded_zoning`.
//! * [`axis_applied`]: the live render context, whenever the design's axis changes (the Stone
//!   tab, the editor refresh, a Color Pattern save). The controls and the presets turn the
//!   zones inside `apply_control_values_to_context`. A sizing of the material list
//!   (`material_zones::size_relative_materials`) turns the zones it installed.
//! * The Current Design preview of the Color Pattern window re-frames the material it renders
//!   (`preview::render_design`) with the same [`pleochroma_cut_core::material::pattern`] function.
//!
//! A pattern that does not follow is never touched, so every old pattern renders as it did.

use crate::bridge::render_thread::RenderContext;
use glam::Vec3;
use pleochroma::optics::{materials::GemMaterial, zoning::ZoneFrame};
use pleochroma_cut_core::material::pattern::{crystal_axis_frame, follow_noted_pattern};
use std::sync::{Arc, Mutex};

/// The frame the zones of `material` must take, when its pattern follows the axis and the
/// zones are not on it yet.
fn missing_turn(material: &GemMaterial, override_axis: Option<Vec3>) -> Option<ZoneFrame> {
    let zoning = material
        .zoning
        .as_ref()
        .filter(|zoning| zoning.follows_axis)?;
    let frame = crystal_axis_frame(override_axis.unwrap_or(material.c_axis));
    (zoning.frame != frame).then_some(frame)
}

/// Turns the zones when they have to turn; whether they did.
fn turn(material: &mut GemMaterial, override_axis: Option<Vec3>) -> bool {
    let frame = missing_turn(material, override_axis);
    if let (Some(frame), Some(zoning)) = (frame, material.zoning.as_mut()) {
        zoning.frame = frame;
        return true;
    }
    false
}

/// Turns the zones of every pattern that follows the Crystal Axis to the axis the context
/// traces with.
///
/// This covers the render context's material list and its material override. The axis is the
/// design's override axis, else the material's own. The mode is read off the zones
/// (`ZonedAbsorption::follows_axis`), so it needs no library and can run wherever the context is
/// already locked. Every path that changes the axis, installs a material or saves one calls it.
/// Returns how many materials moved; the context is marked dirty when any did.
pub fn follow_context(ctx: &mut RenderContext) -> usize {
    let override_axis = ctx.c_axis_override;
    let mut moved = 0;
    // The list is shared with frames and jobs: it is copied only when a zone really turns.
    let list_turns = ctx
        .custom_materials
        .iter()
        .any(|material| missing_turn(material, override_axis).is_some());
    if list_turns {
        for material in Arc::make_mut(&mut ctx.custom_materials) {
            moved += usize::from(turn(material, override_axis));
        }
    }
    if let Some(material) = ctx.material_override.as_mut() {
        moved += usize::from(turn(material, override_axis));
    }
    if moved > 0 {
        ctx.dirty = true;
    }
    moved
}

/// Turns the zones of `material` to its own Crystal Axis when its pattern follows the axis.
/// Returns whether the zones were turned (`false`: a material without zones or without a
/// following pattern, or zones already on the axis).
pub fn reframe_material(material: &mut GemMaterial) -> bool {
    follow_noted_pattern(material)
}

/// The design's Crystal Axis changed (or a material list was rebuilt): turns the zones of every
/// pattern that follows the axis, in the render context's material list and in the override that
/// names one, and restarts the render when anything moved. Returns how many materials moved.
pub fn axis_applied(render_ctx: &Arc<Mutex<RenderContext>>) -> usize {
    let mut ctx = RenderContext::lock(render_ctx);
    follow_context(&mut ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};

    fn zoned_material(name: &str, axis: PatternAxis) -> GemMaterial {
        let mut pattern = template(TemplateId::Bicolor, axis);
        for at in pattern.unsolved_colors() {
            pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]);
        }
        let mut material = GemMaterial::diamond();
        material.name = name.to_owned();
        material.zoning = pattern.to_zoned().expect("converts");
        material
    }

    #[test]
    fn a_following_pattern_turns_with_the_materials_axis() {
        let mut material = zoned_material("Fan", PatternAxis::FollowsCrystalAxis);
        // Through the table: the stored frame, nothing to turn.
        assert!(!reframe_material(&mut material));

        material.c_axis = Vec3::X;
        assert!(reframe_material(&mut material));
        let frame = material.zoning.as_ref().expect("zoned").frame;
        assert!((frame.direction(DVec3::Y) - DVec3::X).length() < 1e-9);
        assert!(!reframe_material(&mut material), "already on the axis");
    }

    #[test]
    fn a_fixed_pattern_never_moves() {
        let mut material = zoned_material("Fixed", PatternAxis::ACROSS);
        let before = material.zoning.clone();
        material.c_axis = Vec3::X;
        assert!(!reframe_material(&mut material));
        assert_eq!(material.zoning, before);
    }

    #[test]
    fn the_context_turns_a_following_pattern_to_the_design_axis_without_a_library() {
        let material = zoned_material("Ctx Fan", PatternAxis::FollowsCrystalAxis);
        // The same name and a fixed pattern: the zones' own flag decides, not the name.
        let fixed = zoned_material("Ctx Fan", PatternAxis::ACROSS);

        let mut ctx = RenderContext {
            custom_materials: Arc::new(vec![material, fixed.clone()]),
            dirty: false,
            ..Default::default()
        };
        // No override: the material's own axis (through the table) is the stored frame.
        assert_eq!(follow_context(&mut ctx), 0);
        assert!(!ctx.dirty);

        ctx.c_axis_override = Some(Vec3::X);
        assert_eq!(
            follow_context(&mut ctx),
            1,
            "only the following pattern moves"
        );
        assert!(ctx.dirty);
        let turned = ctx.custom_materials[0]
            .zoning
            .as_ref()
            .expect("zoned")
            .frame;
        assert!((turned.direction(DVec3::Y) - DVec3::X).length() < 1e-9);
        assert_eq!(
            ctx.custom_materials[1], fixed,
            "a fixed pattern is untouched"
        );
        assert_eq!(follow_context(&mut ctx), 0, "already on the axis");

        // The override goes away: the zones go back to the material's own axis.
        ctx.c_axis_override = None;
        assert_eq!(follow_context(&mut ctx), 1);
        let back = ctx.custom_materials[0]
            .zoning
            .as_ref()
            .expect("zoned")
            .frame;
        assert_eq!(back, ZoneFrame::IDENTITY);
    }

    #[test]
    fn an_axis_step_that_turns_nothing_copies_no_material_list() {
        let mut ctx = RenderContext {
            custom_materials: Arc::new(vec![
                zoned_material("Fan", PatternAxis::FollowsCrystalAxis),
                zoned_material("Fixed", PatternAxis::ACROSS),
            ]),
            dirty: false,
            ..Default::default()
        };
        let held = Arc::clone(&ctx.custom_materials);
        assert_eq!(follow_context(&mut ctx), 0);
        assert!(Arc::ptr_eq(&held, &ctx.custom_materials));
        assert!(!ctx.dirty);

        ctx.c_axis_override = Some(Vec3::X);
        assert_eq!(follow_context(&mut ctx), 1);
        assert!(!Arc::ptr_eq(&held, &ctx.custom_materials));
        assert!(ctx.dirty);
        assert_eq!(
            held[0].zoning.as_ref().expect("zoned").frame,
            ZoneFrame::IDENTITY
        );

        let turned = Arc::clone(&ctx.custom_materials);
        assert_eq!(follow_context(&mut ctx), 0);
        assert!(Arc::ptr_eq(&turned, &ctx.custom_materials));
    }

    #[test]
    fn the_override_turns_with_the_axis() {
        let context = |material_override| RenderContext {
            material_override,
            c_axis_override: Some(Vec3::X),
            ..Default::default()
        };
        let mut ctx = context(Some(zoned_material(
            "Fan",
            PatternAxis::FollowsCrystalAxis,
        )));
        assert_eq!(follow_context(&mut ctx), 1);
        assert_eq!(follow_context(&mut ctx), 0);
        let mut ctx = context(Some(GemMaterial::diamond()));
        assert_eq!(follow_context(&mut ctx), 0);
        let mut ctx = context(None);
        assert_eq!(follow_context(&mut ctx), 0);
    }

    #[test]
    fn the_stored_zones_of_a_following_pattern_have_the_table_normal_frame() {
        let material = zoned_material("Fan", PatternAxis::FollowsCrystalAxis);
        let zoned = material.zoning.expect("has zones");
        assert_eq!(zoned.frame, ZoneFrame::IDENTITY);
        assert!(zoned.follows_axis, "the mode travels on the zones");
    }
}
