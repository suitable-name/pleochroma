//! What one drawing leaves for the next, and what the controller shares with the drawing.

use super::{
    MeshCache, SolidRasterizer,
    plan_worker::draws_high_contrast,
    render::{SharedTables, render_request_shared},
    request::RedrawRequest,
    sink::PreviewFrame,
    state::WorkerMemory,
};
use pleochroma_solid::preview::{SharedOutlines, forget_document};
use std::sync::{Arc, atomic::AtomicU32};

/// What the controller shares with the drawing.
#[derive(Clone)]
pub(super) struct SharedHandles {
    pub(super) outlines: SharedOutlines,
    pub(super) caption_inset: Arc<AtomicU32>,
    pub(super) display_scale: Arc<AtomicU32>,
}

/// The buffers and the memory one drawing leaves for the next.
pub(super) struct DrawState {
    mesh_cache: MeshCache,
    tables: SharedTables,
    rasterizer: SolidRasterizer,
    edges_rasterizer: SolidRasterizer,
    pub(super) memory: WorkerMemory,
}

impl DrawState {
    /// Fresh buffers and an empty memory over the handles of the controller.
    pub(super) fn new(shared: &SharedHandles) -> Self {
        Self {
            mesh_cache: MeshCache::default(),
            tables: SharedTables::default(),
            rasterizer: SolidRasterizer::one_pixel(),
            edges_rasterizer: SolidRasterizer::one_pixel(),
            // The provisional-slice and drag-follower outlines are read from the
            // controller's shared handle at draw time (`SolidPreviewState::outlines`).
            memory: WorkerMemory::with_shared(
                Some(Arc::clone(&shared.outlines)),
                Some(Arc::clone(&shared.caption_inset)),
            )
            .with_display_scale(Arc::clone(&shared.display_scale))
            .with_theme(draws_high_contrast),
        }
    }

    /// Draws `request`; `None` for a highlight that arrives before the first frame.
    pub(super) fn draw(&mut self, request: RedrawRequest) -> Option<PreviewFrame> {
        render_request_shared(
            &mut self.mesh_cache,
            &mut self.rasterizer,
            &mut self.edges_rasterizer,
            &mut self.memory,
            &mut self.tables,
            request,
        )
    }

    /// Forgets the stone drawn last, for a picture of another one.
    pub(super) fn forget_document(&mut self) {
        forget_document(&mut self.mesh_cache, &mut self.memory);
        self.tables = SharedTables::default();
    }
}
