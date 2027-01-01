//! Camera redraws of the stone named by the render context.

use super::pose_camera::solid_camera;
use crate::{
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::solid_preview::preview_state::{PictureSubject, StoneRedraw},
};
use pleochroma_solid::preview::{GearWheel, StoneGeometryBuf};

/// Copies the claimed planes, preform face count and concave tools together for the worker.
pub fn active_stone(ctx: &RenderContext) -> StoneGeometryBuf {
    StoneGeometryBuf {
        planes: ctx.active_planes.as_ref().clone(),
        tools: ctx.active_tools.as_ref().clone(),
        placements: ctx.active_placements.clone(),
        frosted: ctx.active_frosted.as_ref().clone(),
        preform_plane_count: ctx.active_preform_planes,
    }
}

pub(in crate::gui) fn design_redraw(
    ctx: &RenderContext,
    size: (u32, u32),
    view_mode: u8,
) -> StoneRedraw {
    let generation = match ctx.planes_owner {
        PlanesOwner::Editor { generation } => generation,
        PlanesOwner::Builtin | PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. } => 0,
    };
    StoneRedraw {
        subject: PictureSubject::from(ctx.planes_owner),
        geometry: active_stone(ctx),
        generation,
        camera: solid_camera(ctx),
        size,
        view_mode,
        wheel: ctx.design_gear.map(|(teeth, offset)| GearWheel::teeth_only(teeth, offset)),
        echo: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use pleochroma::geometry::GpuFacetPlane;
    use std::sync::Arc;

    #[test]
    fn the_redraw_of_the_picture_names_its_owner() {
        let planes = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z]
            .into_iter()
            .map(|normal| GpuFacetPlane::try_new(normal, -0.6).expect("a box plane"))
            .collect::<Vec<_>>();
        let planes = Arc::new(planes);
        for (owner, subject, generation) in [
            (PlanesOwner::Builtin, PictureSubject::Placeholder, 0),
            (PlanesOwner::Editor { generation: 7 }, PictureSubject::Design, 7),
            (PlanesOwner::Catalogue { entry_id: 3 }, PictureSubject::Library { entry_id: 3 }, 0),
            (PlanesOwner::Job { job_id: 5 }, PictureSubject::Job { job_id: 5 }, 0),
        ] {
            let mut ctx = RenderContext::default();
            if owner != PlanesOwner::Builtin {
                assert!(ctx.claim_active_geometry(
                    Arc::clone(&planes), Arc::new(Vec::new()), Vec::new(), 0, Some((96, 0.0)), owner,
                ));
            }
            let redraw = design_redraw(&ctx, (64, 48), 3);
            assert_eq!(redraw.subject, subject);
            assert_eq!(redraw.generation, generation);
            assert_eq!(redraw.size, (64, 48));
            assert_eq!(redraw.view_mode, 3);
            assert_eq!(redraw.camera, solid_camera(&ctx));
            assert!(redraw.echo);
            if owner != PlanesOwner::Builtin {
                assert_eq!(redraw.geometry.planes.len(), 6);
                assert_eq!(redraw.wheel, Some(GearWheel::teeth_only(96, 0.0)));
            }
        }
    }
}
