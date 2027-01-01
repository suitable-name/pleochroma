//! The solid pair of the compare dialog, drawn on the page with `pleochroma_solid::preview`,
//! and the Overlay layout's difference layer from both pick buffers.

use std::{rc::Rc, sync::Arc};

use pleochroma_editor::compare_view::{
    overlay::pair_overlay, session::FrameKind, sizes::placeholder_rgba,
};
use pleochroma_solid::preview::{
    CameraPose, RenderedFrame, ViewMode,
    view::{ReplanBasis, ReplanInputs, plan_job},
};
use pleochroma_web_core::solid_refresh::plan_for_theme;
use slint::{ComponentHandle, Image};

use super::super::{SideState, with_session};
use crate::{CompareModel, app::Ctx, render::rgba_image};

/// One side's finished solid frame and whether its pick buffer holds a real solid.
struct SolidOut {
    image: Image,
    closed: bool,
}

/// Draws and shows the solid pair at the current view (and the difference layer in the
/// Overlay layout).
pub(super) fn redraw_solid(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let high_contrast = ui.global::<crate::Theme>().get_high_contrast();
    let result = with_session(|s| {
        if s.compare.is_none() || s.size_px.0 == 0 || s.size_px.1 == 0 {
            return None;
        }
        let size = s.size_px;
        let pose = s.pose;
        let mode = s.mode;
        let generation = s.frames.generation();
        let renderer = s.renderer;
        let custom = Rc::clone(&s.materials);
        let (before, after, overlay) = {
            let compare = s.compare.as_ref()?;
            let (shared0, shared1) = (compare.before.as_ref()?, compare.after.as_ref()?);
            let (first, rest) = s.sides.split_at_mut(1);
            let side0 = &mut first[0];
            let side1 = &mut rest[0];
            let before = draw_solid_side(side0, shared0, pose, size, &custom, high_contrast);
            let after = draw_solid_side(side1, shared1, pose, size, &custom, high_contrast);
            let overlay = if mode == 2 {
                Some(pair_overlay(
                    before.closed.then_some(side0.pick.as_slice()),
                    after.closed.then_some(side1.pick.as_slice()),
                    size,
                ))
            } else {
                None
            };
            (before, after, overlay)
        };
        let accepted = s.frames.accept(FrameKind::Solid, generation, renderer);
        let overlay = if s.frames.overlay_fits(generation) {
            overlay
        } else {
            None
        };
        Some((accepted, before.image, after.image, overlay, size))
    })
    .flatten();
    let Some((accepted, before_image, after_image, overlay, size)) = result else {
        return;
    };
    let model = ui.global::<CompareModel>();
    if accepted {
        model.set_before_image(before_image);
        model.set_after_image(after_image);
    }
    if let Some(bytes) = overlay {
        model.set_overlay_image(rgba_image(size.0, size.1, &bytes));
    }
}

/// One side's solid frame at `pose` and `size`: the placeholder hatch when it has no
/// drawable stone (no planes or a refused material), else the rasterized stone (or its
/// background when it does not close).
fn draw_solid_side(
    state: &mut SideState,
    shared: &pleochroma_editor::compare_view::session::CompareSide,
    pose: CameraPose,
    size: (u32, u32),
    custom: &[pleochroma::optics::materials::GemMaterial],
    high_contrast: bool,
) -> SolidOut {
    if shared.stone.planes.is_empty() || shared.material.is_err() {
        state.pipeline_planned = false;
        state.pick.clear();
        return SolidOut {
            image: rgba_image(size.0, size.1, &placeholder_rgba(size)),
            closed: false,
        };
    }
    let camera = pose;
    let frame = if state.pipeline_planned {
        let reprojected = state
            .pipeline
            .reproject(camera, size, ViewMode::Solid, None);
        reprojected.or_else(|| plan_and_render(state, camera, size, custom, high_contrast))
    } else {
        plan_and_render(state, camera, size, custom, high_contrast)
    };
    let Some(frame) = frame else {
        state.pipeline_planned = false;
        state.pick.clear();
        return SolidOut {
            image: rgba_image(size.0, size.1, &placeholder_rgba(size)),
            closed: false,
        };
    };
    state.pipeline_planned = true;
    let (width, height) = state.pipeline.size();
    let expected = width as usize * height as usize * 4;
    let rgba = state.pipeline.solid_rgba();
    if (width, height) != size || rgba.len() != expected {
        state.pick.clear();
        return SolidOut {
            image: rgba_image(size.0, size.1, &placeholder_rgba(size)),
            closed: false,
        };
    }
    let closed = frame.has_solid && frame.pick.pick().len() == width as usize * height as usize;
    if closed {
        state.pick = frame.pick.pick().to_vec();
    } else {
        state.pick.clear();
    }
    SolidOut {
        image: rgba_image(width, height, rgba),
        closed,
    }
}

/// Plans and renders the side's stone at `camera` and `size` through the page's solid
/// pipeline (the theme's palette).
fn plan_and_render(
    state: &mut SideState,
    camera: CameraPose,
    size: (u32, u32),
    custom: &[pleochroma::optics::materials::GemMaterial],
    high_contrast: bool,
) -> Option<RenderedFrame> {
    let masts = state.solved.clone()?;
    let job = plan_job(ReplanInputs {
        design: Arc::new((*state.design).clone()),
        generation: 0,
        basis: ReplanBasis::Current { masts },
        camera,
        size,
        selected_tier: None,
        custom_materials: custom,
        view_mode: ViewMode::Solid,
        tint_preform: false,
        enlarged_panel: None,
        cut_steps: None,
    });
    let planned = plan_for_theme(job, high_contrast);
    state.pipeline.render_planned(planned)
}
