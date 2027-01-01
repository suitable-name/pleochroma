//! The local lanes: the panic-contained render of one view and the lane runner that claims
//! designs from the shared queue, on the processor. The graphics card of the batch's stream
//! ([`LocalGpu`]) lives here too.

#[cfg(test)]
use super::BatchContext;
use super::{
    LaneShared, PreviewItem, RecordRevision, ResolvedDesign,
    progress::{BusyLane, Origin},
    resolve_design,
    save::finish_from,
};
use crate::{
    MainWindow,
    bridge::preview_render::{self, PreviewView, SolidPreviewError, StandIn},
    gui::background::panic_text,
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use slint::Weak;
use std::{
    panic::{self, AssertUnwindSafe},
    sync::{Arc, OnceLock, atomic::Ordering},
};
use tracing::warn;

/// Runs `f` (one local view's render) under `catch_unwind`, so a panic cannot take the rest of
/// the batch down (see `gui::batch::preview`'s module doc): it is logged and the view has no
/// picture.
pub(super) fn catch_local_render<T>(
    view: PreviewView,
    f: impl FnOnce() -> Option<T>,
) -> Option<T> {
    panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|payload| {
        let message = panic_text(&*payload);
        warn!("Preview render panicked for a {view:?} view: {message}");
        None
    })
}

/// Renders `resolved`'s `view` on the processor (the solid rasterizer, or
/// `bridge::preview_render::render_view`).
///
/// In a solid batch the design's first view fills `stand_in` and the later one draws from it, so
/// the mesh is built once; a refusal is reported for each view. A panicking drawing empties
/// `stand_in`: a half-drawn rasterizer is not used again.
fn render_item_local(
    shared: &LaneShared<'_>,
    resolved: &ResolvedDesign,
    view: PreviewView,
    stand_in: &mut Option<Result<StandIn, SolidPreviewError>>,
) -> Option<Vec<u8>> {
    let ctx = shared.ctx;
    if ctx.solid {
        let drawn = catch_local_render(view, || {
            let made = stand_in.get_or_insert_with(|| {
                StandIn::new(&resolved.planes, &resolved.tools, ctx.preview_size)
            });
            Some(
                made.as_mut()
                    .map_err(|error| *error)
                    .and_then(|stand_in| stand_in.png(view)),
            )
        });
        if drawn.is_none() {
            *stand_in = None;
        }
        return shared.tally.solid_picture(view, drawn?);
    }
    let job = resolved.job(ctx);
    let drawn = catch_local_render(view, || {
        #[cfg(test)]
        note_trace(ctx);
        preview_render::render_view(&job, view, shared.cancel)
    });
    drawn.map(|drawn| shared.tally.traced_picture(drawn))
}

/// Runs the test's hook of [`BatchContext::on_trace`].
#[cfg(test)]
pub(super) fn note_trace(ctx: &BatchContext<'_>) {
    if let Some(hook) = ctx.on_trace {
        hook();
    }
}

/// Whether the batch's cancel cut this view off: it has no picture and counts as neither
/// generated nor failed.
pub(super) fn cut_off(shared: &LaneShared<'_>, picture: Option<&Vec<u8>>) -> bool {
    picture.is_none() && shared.cancel.load(Ordering::Relaxed)
}

/// The graphics card of the batch's stream, acquired on a thread of its own, so that neither
/// the remote dispatchers nor the first pictures wait for the adapter and the shader build.
pub(in super::super) struct LocalGpu {
    /// Set once, by [`Self::acquire`].
    acquired: OnceLock<Arc<GpuBackend>>,
}

impl LocalGpu {
    /// A GPU not acquired yet.
    pub(in super::super) const fn new() -> Self {
        Self {
            acquired: OnceLock::new(),
        }
    }

    /// Acquires the adapter and compiles the megakernel. Slow: called once per batch, on a
    /// thread of its own.
    pub(in super::super) fn acquire(&self) {
        let _ = self.acquired.set(Arc::new(GpuBackend::acquire()));
    }

    /// The acquired backend, shared, for opening a stream; `None` until it is ready.
    #[cfg(feature = "gpu")]
    pub(super) fn current_arc(&self) -> Option<&Arc<GpuBackend>> {
        self.acquired.get()
    }
}

/// Runs one local lane: claims designs via `WorkQueue::next_local_design` (remote-failed items
/// first, then fresh ones) until nothing is left and nothing can come back (see
/// `gui::batch::batch_queue`).
pub(super) fn run_local_lane(shared: &LaneShared<'_>, ui_weak: &Weak<MainWindow>) {
    while let Some(items) = shared
        .queue
        .next_local_design(shared.cancel, |a: &PreviewItem, b: &PreviewItem| {
            a.entry_id == b.entry_id
        })
    {
        let _busy = BusyLane::enter(shared, ui_weak);
        draw_design(shared, ui_weak, &items);
    }
}

/// Resolves one claimed design once and draws its views one after the other.
///
/// A design that does not resolve finishes each view without a picture. A raised cancel leaves
/// the views that were not begun alone and records nothing for a view it cut off.
fn draw_design(shared: &LaneShared<'_>, ui_weak: &Weak<MainWindow>, items: &[PreviewItem]) {
    let Some(first) = items.first() else {
        return;
    };
    let resolved = resolve_design(shared.ctx, first.entry_id, shared.cancel);
    let revision = resolved
        .as_ref()
        .map_or(RecordRevision::Unknown, |r| r.revision);
    let mut stand_in = None;
    for item in items {
        if shared.cancel.load(Ordering::Relaxed) {
            break;
        }
        let bytes = resolved
            .as_ref()
            .and_then(|r| render_item_local(shared, r, item.view, &mut stand_in));
        if !cut_off(shared, bytes.as_ref()) {
            finish_from(
                shared,
                ui_weak,
                item.entry_id,
                item.view,
                bytes,
                revision,
                Origin::Local,
            );
        }
    }
}

/// A build without the `gpu` feature has no stream: its batches run on the lanes
/// (`pipeline_for` never picks Stream there).
#[cfg(not(feature = "gpu"))]
pub(super) fn run_stream_lanes(
    shared: &LaneShared<'_>,
    _gpu: &LocalGpu,
    ui_weak: &Weak<MainWindow>,
    _producers: usize,
    _lost: &std::sync::atomic::AtomicU32,
) {
    run_local_lane(shared, ui_weak);
}
