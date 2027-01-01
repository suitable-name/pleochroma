//! The render worker's per-request draw, `render_request_shared`: a wrapper over
//! `pleochroma_solid::preview::render_request` that turns the output into Slint pixel buffers.
//!
//! Also the [`super::SolidPreviewState`] methods that spawn and feed this thread.

use super::{
    MeshCache, SolidRasterizer,
    controller::{PreviewWork, SharedPanels, SolidPreviewState},
    draw_state::{DrawState, SharedHandles},
    health::{self, Drawn, PICTURE_FAILED_TEXT, PictureFailure, PictureHealth},
    plan_worker::take_panel,
    picture::{PictureSubject, PictureToken, Verdict, verdict},
    request::{QueuedPlan, RedrawRequest, StampedRequest},
    sink::{FiledPlan, Freshness, PreviewFrame, PreviewSink},
    state::WorkerMemory,
    to_diagram_pixel_buffer, to_pixel_buffer,
    types::FacetOwners,
};
use crate::{
    bridge::render_thread::EnqueueError,
    gui::{
        background::guarded,
        thread_start::{refusal_sentence, start_view_worker},
    },
};
use pleochroma::geometry::plane::GpuFacetPlane;
use pleochroma_solid::preview::{FacetTables, ViewSlot};

mod resize;

use resize::{RasterEnvironment, ResizeBaseline};
use std::sync::{
    Arc, Mutex, PoisonError, Weak,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Sender},
};

/// Renders one request with the worker-owned `mesh_cache`, rasterizers and `memory`. See
/// `pleochroma_solid::preview::render_request`.
///
/// Only a planned frame carries masts: a `Reproject` (an orbit, a resize, a hover) reports
/// `solved` as `None`, and the sink keeps the masts it filed last (see `frame_files_masts`),
/// so a camera orbit never clears the masts the next edit re-solves from.
///
/// Copies the solid image (not in the Diagram, which draws no Solid raster; in the combined
/// views the edges layer too) and the diagram's colors into Slint pixel buffers. The diagram
/// frame itself travels whole, so its pick, tooth and panel answers need no copies; the sink
/// hands it back once it leaves the screen.
///
/// Returns `None` if an `UpdateFacetOverlay` arrives before the first real frame.
///
/// `planned` records whether the request was a `Planned` one; see `PreviewFrame::planned`.
#[cfg(test)]
pub fn render_request(
    mesh_cache: &mut MeshCache,
    rasterizer: &mut SolidRasterizer,
    edges_rasterizer: &mut SolidRasterizer,
    memory: &mut WorkerMemory,
    request: RedrawRequest,
) -> Option<PreviewFrame> {
    render_request_shared(
        mesh_cache,
        rasterizer,
        edges_rasterizer,
        memory,
        &mut SharedTables::default(),
        request,
    )
}

/// The label and owner tables of the stone the worker drew last, shared between its frames.
/// The pipeline hands every frame of one stone and numbering the same
/// `Arc<FacetTables>`; the desktop's views of it (label table, owner table) are built once per
/// `FacetTables` allocation and every later frame of it carries the same two `Arc`s, so an
/// orbit, a hover or a resize copies no table and the sink copies none either.
#[derive(Default)]
pub struct SharedTables {
    source: Option<Arc<FacetTables>>,
    hover: Arc<Vec<String>>,
    owners: Arc<FacetOwners>,
}

impl SharedTables {
    /// The shared `(labels, owners)` of `tables`.
    fn of(&mut self, tables: &Arc<FacetTables>) -> (Arc<Vec<String>>, Arc<FacetOwners>) {
        if !self
            .source
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, tables))
        {
            self.hover = Arc::new(tables.hover_text.clone());
            self.owners = Arc::new(FacetOwners {
                flat: tables.facet_tier.clone(),
                concave: tables.facet_concave_tier.clone(),
            });
            self.source = Some(Arc::clone(tables));
        }
        (Arc::clone(&self.hover), Arc::clone(&self.owners))
    }
}

/// `render_request` with the worker's [`SharedTables`].
pub fn render_request_shared(
    mesh_cache: &mut MeshCache,
    rasterizer: &mut SolidRasterizer,
    edges_rasterizer: &mut SolidRasterizer,
    memory: &mut WorkerMemory,
    shares: &mut SharedTables,
    request: RedrawRequest,
) -> Option<PreviewFrame> {
    let planned = matches!(request, RedrawRequest::Planned(_));
    #[cfg(feature = "ui-harness")]
    let raster_request = {
        use crate::harness_support::SolidRasterRequest;
        match &request {
            RedrawRequest::Planned(plan) => SolidRasterRequest::Planned(plan.view_serial),
            RedrawRequest::Reproject { view_serial, echo, .. } => {
                SolidRasterRequest::Reproject { view: *view_serial, echo: *echo }
            }
            RedrawRequest::UpdateFacetOverlay(_) => SolidRasterRequest::FacetOverlay,
        }
    };
    let frame = pleochroma_solid::preview::render_request(
        mesh_cache,
        rasterizer,
        edges_rasterizer,
        memory,
        request,
    )?;
    let image = (!memory.view_mode().is_diagram()).then(|| to_pixel_buffer(rasterizer));
    let edges_image = frame.has_edges.then(|| to_pixel_buffer(edges_rasterizer));
    // Only the colors are copied; the facet, tooth and panel answers stay in the frame.
    let diagram_image = frame.diagram.as_ref().map(to_diagram_pixel_buffer);
    let (hover_text, facet_owners) = shares.of(&frame.tables);
    let planes = frame.stone.halfspaces();
    Some(PreviewFrame {
        image,
        has_solid: frame.has_solid,
        freshness: Freshness {
            outdated: false,
            held_over: frame.held_over,
        },
        status: frame.status,
        solved: frame.solved,
        pick: frame.pick,
        edges_image,
        diagram_image,
        diagram: frame.diagram,
        tracer_planes: tracer_planes(&planes).map(Arc::new),
        planes,
        tools: frame.stone.tools.clone(),
        placements: frame.stone.placements.clone(),
        preform_planes: frame.stone.preform_plane_count,
        // The tables of the mesh drawn, valid in every view mode.
        hover_text,
        facet_owners,
        numbering: frame.numbering,
        generation: frame.generation,
        planned,
        #[cfg(feature = "ui-harness")]
        raster_request,
        mesh_bounding_radius: frame.mesh_bounding_radius,
        geometry: frame.geometry,
        panel: None,
        // The worker loop fills in the token of the request this frame answers.
        token: PictureToken { document: 0, picture: 0, subject: PictureSubject::Placeholder },
        presentation: None,
    })
}

/// Whether a planned frame of `generation` must not be rendered at all: it is older than the
/// design replaced wholesale (`floor`, New/Load/Open) or than the newest plan asked for
/// (`newest`). Rendering it would leave its stone in the worker's memory, where the next hover
/// or camera redraw would show it until the newer plan lands. A provisional Slice plan
/// (a provisional tag) is above both.
///
/// The view is not judged here: [`newest_view_over`] draws a late plan at the camera, size
/// and view mode of the newest request.
pub(super) const fn plan_is_refused(generation: u64, floor: u64, newest: u64) -> bool {
    generation < floor || generation < newest
}


/// The view a plan made at `planned` must be drawn at instead, when `newest` (the view of the
/// highest serial asked for, with or without planes) is newer than it; `None` keeps the plan's.
pub(super) fn newest_view_over(planned: ViewSlot, newest: Option<ViewSlot>) -> Option<ViewSlot> {
    newest.filter(|newest| newest.serial > planned.serial)
}

/// Whether a redraw carries a real generation behind the replacement floor.
pub(super) const fn stone_frame_is_stale(generation: u64, floor: u64) -> bool {
    generation != 0 && generation < floor
}

/// Orders frames by generation. Document and picture ownership come from the token.
pub(super) const fn frame_is_behind_floor(planned: bool, generation: u64, floor: u64) -> bool {
    if planned {
        generation < floor
    } else {
        stone_frame_is_stale(generation, floor)
    }
}

/// Converts all half-spaces to tracer planes, or returns `None` if any plane is refused.
pub(in crate::gui) fn tracer_planes(planes: &[(glam::Vec3, f32)]) -> Option<Vec<GpuFacetPlane>> {
    planes
        .iter()
        .map(|&(normal, offset)| GpuFacetPlane::try_new(normal, -offset).ok())
        .collect()
}

fn file_displaced(
    sink: &dyn PreviewSink,
    panels: &SharedPanels,
    plan: QueuedPlan,
    now: PictureToken,
    floor: u64,
    newest: u64,
) {
    if plan.token.subject != PictureSubject::Design
        || verdict(plan.token, now) == Verdict::Drop
        || plan_is_refused(plan.frame.generation, floor, newest)
    {
        return;
    }
    let panel = take_panel(panels, &plan.frame.design);
    let mut filed = FiledPlan::from_planned(*plan.frame, plan.token);
    filed.panel = panel;
    sink.file_plan(filed);
}

/// Delivers displaced plans and admits only the current picture to the render memory.
fn request_to_draw(
    stamped: StampedRequest,
    sink: &dyn PreviewSink,
    panels: &SharedPanels,
    now: PictureToken,
    floor: u64,
    newest: u64,
) -> Option<(PictureToken, RedrawRequest)> {
    let StampedRequest { token, request, filed, .. } = stamped;
    if let Some(plan) = filed {
        file_displaced(sink, panels, plan, now, floor, newest);
    }
    match verdict(token, now) {
        Verdict::Drop => return None,
        Verdict::FileOnly => {
            if let RedrawRequest::Planned(frame) = request {
                file_displaced(sink, panels, QueuedPlan { token, frame }, now, floor, newest);
            }
            return None;
        }
        Verdict::Show => {}
    }
    match &request {
        RedrawRequest::Planned(planned)
            if !matches!(token.subject, PictureSubject::Preview { .. })
                && plan_is_refused(planned.generation, floor, newest) => None,
        RedrawRequest::Reproject { stone_generation, .. }
            if stone_frame_is_stale(*stone_generation, floor) => None,
        _ => Some((token, request)),
    }
}

/// Reuses the buffers the UI has finished reading.
fn recycle_replaced_buffers(
    memory: &mut WorkerMemory,
    diagram: &std::sync::Mutex<Option<pleochroma_solid::diagram2d::DiagramFrame>>,
    pick: &std::sync::Mutex<Option<pleochroma_solid::preview::PickBuffer>>,
) {
    let spare_diagram = diagram.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(spare) = spare_diagram {
        memory.recycle_diagram(spare);
    }
    let spare_pick = pick.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(spare) = spare_pick {
        memory.recycle_pick(spare);
    }
}

/// What the drawing of `request` shows.
const fn drawn_by(request: &RedrawRequest) -> Drawn {
    match request {
        RedrawRequest::Planned(planned) => Drawn::Plan(planned.generation),
        RedrawRequest::Reproject {
            stone_generation, ..
        } => Drawn::Stone(*stone_generation),
        RedrawRequest::UpdateFacetOverlay(_) => Drawn::Highlight,
    }
}

/// What the RENDER worker shares with the controller.
struct RenderLinks {
    sink: Arc<dyn PreviewSink>,
    panels: SharedPanels,
    generation_floor: Arc<AtomicU64>,
    picture: Arc<Mutex<PictureToken>>,
    newest_plan: Arc<AtomicU64>,
    newest_view: Arc<Mutex<Option<ViewSlot>>>,
    controller: Weak<SolidPreviewState>,
    diagram_spare: Arc<Mutex<Option<pleochroma_solid::diagram2d::DiagramFrame>>>,
    pick_spare: Arc<Mutex<Option<pleochroma_solid::preview::PickBuffer>>>,
    health: Arc<Mutex<PictureHealth>>,
    work: PreviewWork,
    shared: SharedHandles,
}

impl RenderLinks {
    fn of(state: &SolidPreviewState) -> Self {
        Self {
            sink: Arc::clone(&state.sink),
            panels: Arc::clone(&state.panels),
            generation_floor: Arc::clone(&state.generation_floor),
            picture: Arc::clone(&state.picture),
            newest_plan: Arc::clone(&state.newest_plan),
            newest_view: Arc::clone(&state.newest_view),
            controller: state.self_weak.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            diagram_spare: Arc::clone(&state.diagram_spare),
            pick_spare: Arc::clone(&state.pick_spare),
            health: Arc::clone(&state.health),
            work: state.work.clone(),
            shared: SharedHandles {
                outlines: Arc::clone(&state.outlines),
                caption_inset: Arc::clone(&state.caption_inset),
                display_scale: Arc::clone(&state.display_scale),
            },
        }
    }
}

/// What the RENDER worker thread holds from one request to the next.
struct RenderWorker {
    links: RenderLinks,
    state: DrawState,
    last_picture: Option<PictureToken>,
    resize_baseline: Option<ResizeBaseline>,
}

impl RenderWorker {
    fn new(links: RenderLinks) -> Self {
        let state = DrawState::new(&links.shared);
        Self {
            links,
            state,
            last_picture: None,
            resize_baseline: None,
        }
    }

    fn now(&self) -> PictureToken {
        *self
            .links
            .picture
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Draws one request and hands the frame to the sink.
    fn handle(&mut self, stamped: StampedRequest) {
        let now = self.now();
        let resize_only = stamped.resize_only;
        let sequence = stamped.sequence;
        let links = &self.links;
        let floor = links.generation_floor.load(Ordering::Relaxed);
        let newest = links.newest_plan.load(Ordering::Relaxed);
        let Some((token, mut request)) =
            request_to_draw(stamped, &*links.sink, &links.panels, now, floor, newest)
        else {
            return;
        };
        if let RedrawRequest::Planned(planned) = &mut request {
            let view = *links
                .newest_view
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(view) = newest_view_over(planned.view(), view) {
                planned.set_view(view);
            }
        }
        if self.last_picture != Some(token) {
            self.state.forget_document();
            self.last_picture = Some(token);
            self.resize_baseline = None;
        }
        if resize_only {
            let Some(pending) = self.reuse_resize(token, request, sequence) else {
                return;
            };
            request = pending;
        }
        self.draw(token, request);
    }

    fn draw(&mut self, token: PictureToken, request: RedrawRequest) {
        let links = &self.links;
        let environment = links.sink.confirms_presentation().then(|| RasterEnvironment::read(&links.shared));
        self.resize_baseline = None;
        // A planned frame brings the panel the plan worker has built for its design, when it
        // built one.
        let panel = match &request {
            RedrawRequest::Planned(planned) => take_panel(&links.panels, &planned.design),
            _ => None,
        };
        recycle_replaced_buffers(
            &mut self.state.memory,
            &links.diagram_spare,
            &links.pick_spare,
        );
        let drawn = drawn_by(&request);
        let draw = &links.work.draw;
        let state = &mut self.state;
        // A panic costs this one frame, not the thread. `None` means a highlight arrived
        // before the first real frame; nothing is pushed to the sink.
        match guarded("The preview's drawing", || draw(state, request)) {
            Ok(Some(mut frame)) => {
                let stands = links
                    .health
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .note_drawn(token.picture, drawn);
                if stands {
                    frame.freshness = Freshness {
                        outdated: true,
                        held_over: true,
                    };
                    frame.status = PICTURE_FAILED_TEXT.into();
                }
                frame.panel = panel;
                frame.token = token;
                if let Some(environment) = environment.filter(|environment| {
                    *environment == RasterEnvironment::read(&links.shared)
                }) {
                    self.resize_baseline = ResizeBaseline::from_frame(
                        &mut frame, state.memory.view_mode(), environment,
                    );
                }
                links.sink.apply(frame);
            }
            Ok(None) => {}
            Err(_) => {
                // The buffers and the memory may be half changed.
                self.state = DrawState::new(&self.links.shared);
                self.tell_failure(token, drawn);
            }
        }
    }

    fn reuse_resize(
        &mut self,
        token: PictureToken,
        request: RedrawRequest,
        sequence: u64,
    ) -> Option<RedrawRequest> {
        let Some(baseline) = &self.resize_baseline else {
            return Some(request);
        };
        let environment = RasterEnvironment::read(&self.links.shared);
        let Some(view) = baseline.identical_view(token, &request, environment) else {
            return Some(request);
        };
        let controller = self.links.controller.clone();
        let pending = baseline.receipt.reuse_or_retry(request, move |request| {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            if controller.render_sequence.load(Ordering::Relaxed) == sequence
                && controller.token() == token
                && controller.latest_view() == Some(view)
            {
                controller.submit(request, token);
            }
        });
        if pending.is_none() {
            self.state.memory.adopt_view_slot(view);
        }
        pending
    }

    /// Says that the drawing of the request of `token` panicked, unless a newer request is on
    /// its way. Only a failed plan is remembered: the next good frame replaces a failed camera
    /// or highlight frame.
    fn tell_failure(&self, token: PictureToken, drawn: Drawn) {
        if verdict(token, self.now()) != Verdict::Show {
            return;
        }
        let links = &self.links;
        match drawn {
            Drawn::Plan(generation) => {
                let preview = matches!(token.subject, PictureSubject::Preview { .. });
                if preview
                    || !plan_is_refused(
                        generation,
                        links.generation_floor.load(Ordering::Relaxed),
                        links.newest_plan.load(Ordering::Relaxed),
                    )
                {
                    let failure = PictureFailure { token, generation };
                    health::report(&links.health, &*links.sink, failure);
                }
            }
            Drawn::Stone(generation) => links.sink.failed(PictureFailure { token, generation }),
            Drawn::Highlight => links.sink.failed(PictureFailure {
                token,
                generation: 0,
            }),
        }
    }
}

impl SolidPreviewState {
    /// Common submit path for the RENDER worker: lazily spawns it, then pushes
    /// `request` through its `RedrawGate` and wakes it if this call won the
    /// race. Also how `super::plan_worker`'s spawned worker hands off a finished
    /// `super::request::PlannedFrame` -- see that method's own doc comment.
    pub(super) fn submit(&self, request: RedrawRequest, token: PictureToken) {
        self.submit_draw(request, token, false);
    }

    pub(super) fn submit_draw(&self, request: RedrawRequest, token: PictureToken, resize_only: bool) {
        let sequence = self.render_sequence.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let request = StampedRequest { token, request, filed: None, resize_only, sequence };
        // Harness-only: counts a `Planned` request still queued when a `Reproject`/overlay
        // request arrives. The gate merges the newer request into it, so it still renders.
        #[cfg(feature = "ui-harness")]
        {
            use crate::harness_support::{FrameEvent, record_frame_event};
            if matches!(request.request, RedrawRequest::Planned(_)) {
                record_frame_event(FrameEvent::PlannedSubmitted);
            } else if self
                .gate
                .peek(|queued| matches!(queued.request, RedrawRequest::Planned(_)))
                == Some(true)
            {
                record_frame_event(FrameEvent::PlannedOverwritten);
            }
        }
        let tx = {
            let mut guard = self.wake.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(tx) = guard.as_ref() {
                tx.clone()
            } else {
                match self.spawn_worker() {
                    Ok(tx) => {
                        *guard = Some(tx.clone());
                        tx
                    }
                    // Nothing is kept, so the next request starts the worker again.
                    Err(error) => {
                        drop(guard);
                        let what = "The picture could not be drawn";
                        self.sink.refused(refusal_sentence(what, &error));
                        return;
                    }
                }
            }
        };
        // A queued `Planned` request (the only one carrying a `Design`) must survive a later
        // camera or overlay request, so the gate merges the newer one into it.
        // A `send` failing here would mean the worker thread panicked. Not fatal: nothing
        // can be drawn any more, so the gate retires what waits, rather than the UI thread
        // panicking too.
        self.gate
            .post_merging(request, StampedRequest::coalesce, || {
                tx.send(()).map_err(|_| EnqueueError::Closed)
            });
    }

    /// Spawns the RENDER worker thread. Called at most once, guarded by `wake`.
    /// Never calls `live_update::plan_preview_limited` itself; every request it handles
    /// is cheap relative to a real solve.
    fn spawn_worker(&self) -> std::io::Result<Sender<()>> {
        let (tx, rx) = mpsc::channel::<()>();
        let gate = Arc::clone(&self.gate);
        let links = RenderLinks::of(self);
        start_view_worker("solid-render", move || {
            let mut worker = RenderWorker::new(links);
            for () in rx {
                #[cfg(feature = "ui-harness")]
                let _work = crate::harness_support::view_work::ViewWork::drawing();
                // May be newer than the request that caused this wake-up, if more
                // `submit` calls arrived while this thread was rendering the
                // previous one -- the coalescing this module exists for.
                if let Some(stamped) = gate.take() {
                    worker.handle(stamped);
                }
            }
        })?;
        Ok(tx)
    }
}
