//! What the live view of the newest window shows: its owner, camera and render settings
//! (`ui-harness` only).

use super::REGISTERED;
use crate::bridge::render_thread::{PlanesOwner, RenderContext};
use std::sync::Weak;

/// The picture of the live view.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownPicture {
    /// The render job whose view shows; `None` for every other picture.
    pub job: Option<i64>,
    /// The orbit distance of the camera.
    pub distance: f32,
    /// The app's own shift of the stone, in image half-heights.
    pub frame_shift: f32,
    /// Whether the Ray-Traced engine is set.
    pub ray_traced: bool,
    /// The render resolution, width and height.
    pub size: (u32, u32),
    /// The samples the live picture accumulates to.
    pub target_samples: u32,
    /// The bounce cap.
    pub max_bounces: u32,
    /// The name of the material.
    pub material: String,
}

/// The picture of the window built last; `None` without one. UI thread only.
#[must_use]
pub fn shown_picture() -> Option<ShownPicture> {
    let render_ctx = REGISTERED.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|registered| registered.render_ctx.as_ref())
            .and_then(Weak::upgrade)
    })?;
    let ctx = RenderContext::lock(&render_ctx);
    let picture = ShownPicture {
        job: match ctx.planes_owner {
            PlanesOwner::Job { job_id } => Some(job_id),
            _ => None,
        },
        distance: ctx.distance,
        frame_shift: ctx.frame_shift,
        ray_traced: ctx.engine.is_ray(),
        size: (ctx.width, ctx.height),
        target_samples: ctx.target_samples,
        max_bounces: ctx.max_bounces,
        material: ctx.material_name.clone(),
    };
    drop(ctx);
    Some(picture)
}
