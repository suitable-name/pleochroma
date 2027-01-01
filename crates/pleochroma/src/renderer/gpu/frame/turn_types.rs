//! The request-level types of the frame renderer's accumulate entry points: the outcome of a
//! whole frame, the resumable cursor and per-turn outcome of a turn-taking request, and the
//! per-request inputs a turn needs.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::AtomicBool;

use super::GpuFrameScene;
use crate::geometry::tool::ToolPrimitive;

/// Outcome of [`super::GpuFrameRenderer::accumulate_cancellable`].
///
/// Lets a caller tell "every requested sample landed in `accum`" apart from "cancelled
/// before the frame was finished" -- which a plain `bool` cannot, since
/// [`super::GpuFrameRenderer::accumulate`]'s `Ok(())`/`Err(GpuFrameError)` shape already means
/// something else (decline reasons).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccumulateOutcome {
    /// Every requested sample was traced and summed into `accum`.
    Done,
    /// `cancel` was observed set before every chunk finished.
    ///
    /// `accum` holds the sums of the chunks that were already drained before the
    /// cancellation was observed, and nothing from the chunk that was in flight then:
    /// that chunk is still waited on and read off the GPU -- so double-buffered
    /// chunk-output state stays consistent for the next call -- but its samples are not
    /// summed. Pixels are covered by chunks
    /// in order, so the affected pixels are exactly those of the undrained chunks; a
    /// caller that needs the buffer left wholly untouched (as
    /// `renderer::gpu_backend::GpuBackend` promises its own callers) must accumulate into
    /// a scratch buffer and add it only on [`Self::Done`].
    Cancelled,
}

/// Resumable progress through one [`super::GpuFrameRenderer::accumulate_turn`] request, owned
/// by the CALLER (`renderer::gpu_backend::GpuBackend`), never by
/// [`super::GpuFrameRenderer`] itself -- so several concurrent requests sharing one renderer
/// each keep their OWN cursor across turns, letting them interleave chunk-batch by
/// chunk-batch. See `gpu_backend`'s module doc comment for the fairness model this exists for.
///
/// `Default` is the start-of-request state: nothing dispatched yet.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Default, Clone, Copy)]
pub struct ChunkCursor {
    pub(crate) first_pixel: usize,
    pub(crate) chunk_index: usize,
}

/// Outcome of one [`super::GpuFrameRenderer::accumulate_turn`] call.
///
/// Like [`AccumulateOutcome`], but with a third possibility: a turn's chunk budget
/// (`max_chunks`) can run out with pixels of the SAME request still left to render,
/// which "done vs. cancelled" cannot express.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkTurnOutcome {
    /// Every requested sample was traced and summed into `accum` -- the whole request
    /// is finished. Matches [`AccumulateOutcome::Done`].
    Done,
    /// `cancel` fired during this turn. Matches [`AccumulateOutcome::Cancelled`]: chunks
    /// drained earlier stay summed in `accum`, the chunk in flight is not summed.
    Cancelled,
    /// This turn's `max_chunks` budget was spent, but pixels remain. Every chunk
    /// dispatched THIS turn is already summed into `accum` (nothing here is discarded,
    /// unlike `Cancelled`), and the renderer's one-deep double-buffered pipeline is
    /// fully drained -- nothing is left in flight, so it is safe for a completely
    /// different request to take the next turn on this same renderer before this
    /// request's `cursor` is passed to another [`super::GpuFrameRenderer::accumulate_turn`]
    /// call to resume it.
    MoreWork,
}

/// Bundles [`super::GpuFrameRenderer::accumulate_turn`]'s per-REQUEST inputs -- the values that
/// stay fixed across however many turns it takes to resume one request, as opposed to
/// `accum`/`cursor`, which a caller mutates turn by turn. Exists purely to bring
/// `accumulate_turn`'s argument count within clippy's `too_many_arguments` limit, the
/// same reason [`super::ChunkFrameState`]/`bind_groups::TransportDispatchArgs` exist.
///
/// `renderer::gpu_backend::GpuBackend::try_accumulate_cancellable` builds one of these
/// once per request (outside its turn-taking loop) and reuses it, unchanged, for every
/// turn; [`super::GpuFrameRenderer::accumulate_via_pipeline`] does the same with a fixed
/// `max_chunks: usize::MAX`.
#[derive(Clone)]
pub struct TurnRequest<'a> {
    pub(crate) scene: &'a GpuFrameScene<'a>,
    /// The stone's concave tools (`&[]` for a convex stone): packed after the planes in the
    /// `planes` binding by `GpuFrameRenderer::prepare_turn` (see
    /// `geometry::tool::pack_planes_and_tools` for the layout). Tool `k` has facet id
    /// `scene.planes.len() + k`.
    pub(crate) tools: &'a [ToolPrimitive],
    /// One of [`super::material_class`]'s values -- see `scene.material` and
    /// [`super::classify_material`].
    /// Native only: the web build reads the class from its own call chain.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) pipeline_class: u32,
    /// Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) sample_offset: u32,
    pub(crate) spp: u32,
    /// `None` means "never cancel" (every self-test, [`super::GpuFrameRenderer::accumulate`]).
    /// Native only: the web build has no cancel flag.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) cancel: Option<&'a AtomicBool>,
    /// How many chunks ONE call to [`super::GpuFrameRenderer::accumulate_turn`] may dispatch
    /// before returning control to the caller, regardless of how many pixels remain --
    /// see `ChunkTurnOutcome::MoreWork`. `usize::MAX` (every self-test,
    /// [`super::GpuFrameRenderer::accumulate_via_pipeline`]) means "run the whole request in one
    /// turn"; `renderer::gpu_backend`'s fairness-driven caller uses a small fixed bound
    /// (`CHUNKS_PER_TURN`) instead. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) max_chunks: usize,
    /// The request's own surface finish; `None` uses the renderer's
    /// ([`super::GpuFrameRenderer::set_surface_scene`], ideal by default). Carried per request so
    /// callers that share one renderer never trace each other's surfaces. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) surface: Option<&'a crate::renderer::buffers::GpuSurfaceScene>,
    /// The estimator this request asks for; `None` follows the renderer's own choice, else the
    /// process default (see `GpuFrameRenderer::frame_estimator_for`). A legacy-wavefront renderer
    /// whose frame would collect (by any of the three) where collection applies declines with
    /// [`super::GpuFrameError::LegacyWavefrontCollect`]. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) estimator: Option<crate::optics::raytracer::Estimator>,
    /// The extent of `scene.planes` its owner measured (`GpuSceneRef::interior_extent`); `None`
    /// lets the dispatch check measure.
    pub(crate) interior_extent: Option<crate::renderer::gpu_backend::InteriorExtent>,
}
