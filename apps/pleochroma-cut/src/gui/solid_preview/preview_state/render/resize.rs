//! Reuses a presented picture for a resize pulse that leaves its render inputs unchanged.

use super::super::{
    draw_state::SharedHandles,
    picture::{PictureSubject, PictureToken},
    plan_worker::draws_high_contrast,
    request::RedrawRequest,
    sink::{PresentationReceipt, PreviewFrame},
};
use pleochroma_solid::preview::{CameraPose, ViewMode, ViewSlot, is_provisional_generation};
use std::sync::{Arc, PoisonError, atomic::Ordering};

/// Inputs read by the rasterizer even when the camera and size stay the same.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct RasterEnvironment {
    caption_inset: u32,
    scale_bits: u32,
    high_contrast: bool,
    has_outlines: bool,
}

impl RasterEnvironment {
    pub(super) fn read(shared: &SharedHandles) -> Self {
        let outlines = shared.outlines.lock().unwrap_or_else(PoisonError::into_inner);
        Self {
            caption_inset: shared.caption_inset.load(Ordering::Relaxed),
            scale_bits: shared.display_scale.load(Ordering::Relaxed),
            high_contrast: draws_high_contrast(),
            has_outlines: !outlines.provisional.is_empty() || !outlines.moved.is_empty(),
        }
    }
}

/// A healthy editor picture with its actual raster inputs and its window's presentation receipt.
pub(super) struct ResizeBaseline {
    token: PictureToken,
    generation: u64,
    camera: CameraPose,
    size: (u32, u32),
    mode: ViewMode,
    environment: RasterEnvironment,
    pub(super) receipt: Arc<PresentationReceipt>,
}

impl ResizeBaseline {
    pub(super) fn from_frame(
        frame: &mut PreviewFrame,
        mode: ViewMode,
        environment: RasterEnvironment,
    ) -> Option<Self> {
        if frame.token.subject != PictureSubject::Design
            || frame.generation == 0
            || is_provisional_generation(frame.generation)
            || frame.freshness.held_over
            || frame.freshness.outdated
            || !frame.has_solid
            || (frame.image.is_none() && frame.diagram_image.is_none())
            || frame.tracer_planes.is_none()
            || !frame.status.is_empty()
            || environment.has_outlines
        {
            return None;
        }
        let geometry = frame.geometry.as_ref()?;
        let receipt = Arc::new(PresentationReceipt::new());
        frame.presentation = Some(Arc::clone(&receipt));
        Some(Self {
            token: frame.token,
            generation: frame.generation,
            camera: geometry.camera,
            size: geometry.size,
            mode,
            environment,
            receipt,
        })
    }

    /// The new serial still orders later work. Only a bare echo is eligible: a planned request
    /// or a coalesced facet overlay has work of its own even if it uses the same camera.
    pub(super) fn identical_view(
        &self,
        token: PictureToken,
        request: &RedrawRequest,
        environment: RasterEnvironment,
    ) -> Option<ViewSlot> {
        let RedrawRequest::Reproject {
            stone_generation, camera, size, view_mode, view_serial, echo: true, overlay: None, ..
        } = *request else {
            return None;
        };
        // At the same nonzero planned generation an echo retains the worker's stone and gear.
        (self.token == token
            && self.generation == stone_generation
            && self.camera == camera
            && self.size == size
            && self.mode == view_mode
            && self.environment == environment)
            .then_some(ViewSlot { camera, size, view_mode, serial: view_serial })
    }
}

#[cfg(test)]
mod tests;
