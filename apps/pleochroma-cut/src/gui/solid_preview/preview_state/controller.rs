//! The editor-side controller struct [`SolidPreviewState`] and its UI-thread-facing entry points.
//!
//! The entry points are construction, the cheap camera-follow
//! reproject/facet-overlay submissions, the replan submission, and the tier-
//! cutoff cache. See the parent module's doc comment for the two-worker split
//! these methods feed into.

use super::{
    RedrawGate,
    draw_state::DrawState,
    health::PictureHealth,
    picture::{PictureSubject, PictureToken},
    plan_worker::{FindingsJob, build_planned_frame},
    request::{PlanJob, PlannedFrame, RedrawRequest, ReplanRequest, StampedPlan, StampedRequest},
    sink::{PreviewFrame, PreviewSink},
    types::{CameraPose, FacetOverlay, FrameGeometry},
};
use crate::gui::editor::SolvedPanel;
use glam::Vec3;
use pleochroma_cut_core::{Design, ManufacturabilityWarning};
use pleochroma_solid::{
    diagram2d::DiagramFrame,
    live_update::CutTiers,
    preview::{
        GearWheel, Outlines, PickBuffer, SharedOutlines, StoneGeometryBuf, ViewMode, ViewSerial,
        ViewSlot, panel_kind_from_index, provisional_generation, provisional_revision,
        publish_display_scale,
    },
};
use std::sync::{
    Arc, Mutex, PoisonError, Weak,
    atomic::{AtomicU32, AtomicU64, Ordering},
    mpsc::Sender,
};

/// A camera redraw of the named stone at the given pose and viewport size.
pub struct StoneRedraw {
    pub subject: PictureSubject,
    pub geometry: StoneGeometryBuf,
    /// The design generation. Other subjects carry zero.
    pub generation: u64,
    pub camera: CameraPose,
    /// The raster size in physical pixels: the viewport's logical size times the window's
    /// scale factor, letterboxed to the render size in a traced view
    /// (`contained_request_size`).
    pub size: (u32, u32),
    /// The code of `ViewMode` (0 to 5). An unknown code makes the request do nothing. The two
    /// combined views, 2 and 5, also get the edges layer.
    pub view_mode: u8,
    pub wheel: Option<GearWheel>,
    /// The view moved and the request echoes the stone published last.
    pub echo: bool,
}

type PlanFn = Arc<dyn Fn(PlanJob) -> PlannedFrame + Send + Sync>;
type DrawFn = Arc<dyn Fn(&mut DrawState, RedrawRequest) -> Option<PreviewFrame> + Send + Sync>;
/// The pass over a plan's findings; the second argument says when to give it up.
pub(super) type FindingsCheck = dyn Fn(&FindingsJob, &dyn Fn() -> bool) -> Option<Vec<ManufacturabilityWarning>>
    + Send
    + Sync;
type CheckFn = Arc<FindingsCheck>;

/// What the two workers run; a test puts a function of its own in.
#[derive(Clone)]
pub(super) struct PreviewWork {
    pub(super) plan: PlanFn,
    pub(super) draw: DrawFn,
    pub(super) check: CheckFn,
}

impl Default for PreviewWork {
    fn default() -> Self {
        Self {
            plan: Arc::new(build_planned_frame),
            draw: Arc::new(DrawState::draw),
            check: Arc::new(FindingsJob::run),
        }
    }
}

/// The editor-side controller described in the parent module's doc comment.
pub struct SolidPreviewState {
    pub(super) sink: Arc<dyn PreviewSink>,
    /// Consumed only by the RENDER worker (`super::render`'s `spawn_worker`) --
    /// the two-worker split, see the module doc comment.
    pub(super) gate: Arc<RedrawGate<StampedRequest>>,
    /// Wake channel for the RENDER worker, created lazily on the first
    /// `request_*`/finished-plan call. `None` until then, so a `SolidPreviewState`
    /// never asked to redraw never spawns a thread.
    pub(super) wake: Mutex<Option<Sender<()>>>,
    /// Consumed only by the PLAN worker (`super::plan_worker`'s `spawn_plan_worker`). A queue
    /// of its own, so a slow solve never blocks `Reproject` requests.
    pub(super) plan_gate: Arc<RedrawGate<StampedPlan>>,
    /// [`Self::wake`]'s counterpart for the PLAN worker, created on the first
    /// [`Self::request_replan`] call.
    pub(super) plan_wake: Mutex<Option<Sender<()>>>,
    /// A weak handle to this same value, set right after construction. The PLAN worker
    /// uses it to hand a finished frame to the RENDER worker through [`Self::submit`]. It is
    /// `Weak` so the worker never keeps the state alive.
    pub(super) self_weak: Mutex<Weak<Self>>,
    /// Which tiers the Cut slider's cut shows right now (`None`: the finished stone), set
    /// by [`Self::set_live_cut_tiers`]. Carried by this window's own state, so a click on a
    /// frame older than the slider is judged against this window's cut.
    live_cut_tiers: Mutex<Option<Arc<CutTiers>>>,
    /// Raised by [`Self::bump_generation_floor`] when the design is replaced wholesale. The
    /// PLAN worker drops any `PlanJob` whose `generation` is below it, since the plan gate
    /// only coalesces to the latest job, not to the latest job for the current design.
    pub(super) generation_floor: Arc<AtomicU64>,
    /// The document and picture the workers and the sink may draw for.
    pub(super) picture: Arc<Mutex<PictureToken>>,
    /// The Slice tool's provisional-tier outline and the drag-follower outline, shared
    /// with the RENDER worker. Written by [`Self::set_outlines`] and read when the worker
    /// draws, so no later request can drop or resurrect them.
    pub(super) outlines: SharedOutlines,
    /// When `Some`, replaces the planes of a design [`Self::request_redraw`].
    /// The Slice tool sets it to the provisional design's planes so a camera
    /// orbit, a view-mode switch or a background-solve redraw (all of which reproject
    /// the COMMITTED `RenderContext::active_planes`) keeps showing the provisional
    /// facet instead of snapping back to the committed stone.
    pub(super) planes_override: Mutex<Option<Vec<(Vec3, f32)>>>,
    /// The panels of the latest planned designs. The PLAN worker writes an entry before it
    /// hands its frame on, and the RENDER worker takes it onto the planned frame. The UI
    /// thread only assigns it: working it out builds the stone's solid.
    pub(super) panels: SharedPanels,
    /// The newest design generation a replan was requested for ([`Self::request_replan`],
    /// a provisional Slice plan excluded). A planned frame of an older generation is refused
    /// before it renders, so a slow plan that a newer edit (Undo, Load) has overtaken never
    /// leaves its stone in the worker's memory for a hover to draw.
    pub(super) newest_plan: Arc<AtomicU64>,

    /// The revision of the provisional Slice design the last provisional replan was requested
    /// for (the tag [`Self::request_replan`] saw). A provisional `Reproject` is stamped with it,
    /// so a camera frame never claims to show a newer provisional design than the plan did.
    shown_provisional_revision: AtomicU32,
    /// The view (camera, size, view mode) of the highest [`ViewSerial`] any request or plan
    /// asked for, planes held or not. The RENDER worker draws a plan that was made at an
    /// older view at this one, so a mode switched while the first plan is still solving
    /// shows in the first frame.
    pub(super) newest_view: Arc<Mutex<Option<ViewSlot>>>,
    /// Advances for each render submission, including highlights that carry no new view.
    pub(super) render_sequence: AtomicU64,
    /// The raster pixels the viewport's own controls (the Cut To slider) cover at the bottom
    /// edge, shared with the RENDER worker, which stamps it onto every frame's style so the
    /// CROWN/PAVILION caption stays clear of them. Written by [`Self::set_caption_inset`];
    /// `0` means no override.
    pub(super) caption_inset: Arc<AtomicU32>,
    /// The window's display scale factor (the bits of an `f32`), shared with the RENDER worker,
    /// which stamps it onto every frame's style so the labels, numbers and captions of the
    /// Solid and Diagram pictures are drawn at the size of the display. Written by
    /// [`Self::set_display_scale`].
    pub(super) display_scale: Arc<AtomicU32>,
    /// The frame on screen's geometry, raster size included: the sink's own frame state
    /// (`SolidPickState::geometry`), attached once by [`Self::attach_frame_geometry`]. What a
    /// pointer position is mapped onto is its size, never the viewport's.
    pub(super) frame_geometry: Mutex<Option<SharedFrameGeometry>>,
    /// The diagram frame the sink took off screen, waiting for the RENDER worker: it draws
    /// its next diagram into this frame's buffers. Written by [`Self::hand_back_diagram`].
    pub(super) diagram_spare: Arc<Mutex<Option<DiagramFrame>>>,
    /// The Solid view's pick buffer the sink took off screen, waiting for the RENDER worker: its
    /// next Solid frame clears and fills this allocation. Written by [`Self::hand_back_pick`].
    pub(super) pick_spare: Arc<Mutex<Option<PickBuffer>>>,
    /// The failed picture that stands, if any; written by both workers.
    pub(super) health: Arc<Mutex<PictureHealth>>,
    /// What the two workers run.
    pub(super) work: PreviewWork,
}

/// The shown frame's [`FrameGeometry`], written by the sink as each frame lands.
pub type SharedFrameGeometry = Arc<Mutex<Option<FrameGeometry>>>;
/// One planned design's panel, matched by the `Arc` of the plan job (the planned frame
/// carries the same allocation), not by generation.
pub(super) struct PlanPanel {
    /// The design the panel was built for. Holding it keeps the allocation from being
    /// reused while the entry can still be looked up.
    pub(super) design: Arc<Design>,
    pub(super) panel: Box<SolvedPanel>,
}

/// The few most recent [`PlanPanel`]s, newest last -- see [`SolidPreviewState::panels`].
pub(super) type SharedPanels = Arc<Mutex<Vec<PlanPanel>>>;

impl SolidPreviewState {
    /// Names the first Solid preview worker with a request still queued.
    #[cfg(feature = "ui-harness")]
    #[must_use]
    pub fn harness_waiting(&self) -> Option<&'static str> {
        if self.plan_gate.is_pending() {
            Some("plan")
        } else {
            self.gate.is_pending().then_some("render")
        }
    }

    /// Builds a controller that hands every finished frame to `sink`. No thread is
    /// spawned yet -- see [`Self::request_redraw`].
    #[must_use]
    pub fn new(sink: Arc<dyn PreviewSink>) -> Arc<Self> {
        Self::with_work(sink, PreviewWork::default())
    }

    /// [`Self::new`] with workers that run `work`.
    #[must_use]
    pub(super) fn with_work(sink: Arc<dyn PreviewSink>, work: PreviewWork) -> Arc<Self> {
        let state = Arc::new(Self {
            sink,
            health: Arc::default(),
            work,
            gate: Arc::new(RedrawGate::new()),
            wake: Mutex::new(None),
            plan_gate: Arc::new(RedrawGate::new()),
            plan_wake: Mutex::new(None),
            self_weak: Mutex::new(Weak::new()),
            live_cut_tiers: Mutex::new(None),
            generation_floor: Arc::new(AtomicU64::new(0)),
            picture: Arc::new(Mutex::new(PictureToken {
                document: 0,
                picture: 1,
                subject: PictureSubject::Placeholder,
            })),
            outlines: Arc::new(Mutex::new(Outlines::default())),
            planes_override: Mutex::new(None),
            panels: Arc::new(Mutex::new(Vec::new())),
            newest_plan: Arc::new(AtomicU64::new(0)),
            shown_provisional_revision: AtomicU32::new(0),
            newest_view: Arc::new(Mutex::new(None)),
            render_sequence: AtomicU64::new(0),
            caption_inset: Arc::new(AtomicU32::new(0)),
            display_scale: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            frame_geometry: Mutex::new(None),
            diagram_spare: Arc::new(Mutex::new(None)),
            pick_spare: Arc::new(Mutex::new(None)),
        });
        *state
            .self_weak
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Arc::downgrade(&state);
        state
    }

    /// The caption inset last published.
    #[cfg(test)]
    pub fn caption_inset(&self) -> u32 {
        self.caption_inset.load(Ordering::Relaxed)
    }

    /// Hands a diagram frame that left the screen back to the RENDER worker, which draws its
    /// next diagram into its buffers instead of allocating new ones. Only the newest spare is
    /// kept.
    pub fn hand_back_diagram(&self, frame: DiagramFrame) {
        *self
            .diagram_spare
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(frame);
    }

    /// Width and height of the diagram frame waiting for the RENDER worker.
    #[cfg(test)]
    pub(in crate::gui) fn spare_diagram_size(&self) -> Option<(u32, u32)> {
        self.diagram_spare
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|frame| (frame.width(), frame.height()))
    }

    /// Hands the pick buffer of a Solid frame that left the screen back to the RENDER worker,
    /// which clears and fills it for its next Solid frame instead of allocating four bytes per
    /// pixel again. Only the newest spare is kept.
    pub fn hand_back_pick(&self, pick: PickBuffer) {
        *self
            .pick_spare
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(pick);
    }

    /// Attaches the sink's frame state, so [`Self::drawn_frame_size`] reads the frame the sink
    /// last stored. Called once, when the window is built.
    pub fn attach_frame_geometry(&self, geometry: SharedFrameGeometry) {
        *self
            .frame_geometry
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(geometry);
    }

    /// The raster size of the frame on screen: what a pointer position is mapped onto (the
    /// frame was drawn at the viewport's size of its request, which after a resize is not the
    /// viewport's size now). `None` before a frame with geometry landed.
    #[must_use]
    pub fn drawn_frame_size(&self) -> Option<(u32, u32)> {
        let shared = self
            .frame_geometry
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        let shown = shared.lock().unwrap_or_else(PoisonError::into_inner);
        shown.as_ref().map(|geometry| geometry.size)
    }

    /// Records how many raster pixels, counted from the bottom edge, the viewport's own
    /// controls cover (the Cut To slider, its margin and a gap, times the window's scale
    /// factor). Every frame drawn after this keeps the CROWN/PAVILION caption above them.
    /// Does NOT redraw: the next request picks it up.
    pub fn set_caption_inset(&self, raster_px: u32) {
        self.caption_inset.store(raster_px, Ordering::Relaxed);
    }

    /// Records the window's display scale factor. Every frame drawn after this sizes its text
    /// for it (a value that is not a positive number is ignored). Does NOT redraw: the next
    /// request picks it up.
    pub fn set_display_scale(&self, scale: f32) {
        publish_display_scale(&self.display_scale, scale);
    }

    /// The pipeline's [`ViewMode`] of the UI code `view_mode`. An unknown code makes the
    /// request a no-op: it never becomes another view.
    fn pipeline_view_mode(view_mode: u8) -> Option<ViewMode> {
        let mode = ViewMode::from_index(view_mode);
        if mode.is_none() {
            tracing::warn!("Preview: ignoring a redraw for the unknown view mode {view_mode}");
        }
        mode
    }

    /// Queues a redraw of the named stone. A Slice override applies only to the design.
    pub fn request_redraw(&self, redraw: StoneRedraw) {
        self.redraw_with_origin(redraw, false);
    }

    /// The viewport's size and cover pulse can repeat a view that is already being shown.
    pub(in crate::gui) fn request_viewport_resize(&self, redraw: StoneRedraw) {
        self.redraw_with_origin(redraw, true);
    }

    fn redraw_with_origin(&self, redraw: StoneRedraw, resize_only: bool) {
        let StoneRedraw {
            subject,
            mut geometry,
            generation,
            camera,
            size,
            view_mode,
            wheel,
            echo,
        } = redraw;
        let Some(view_mode) = Self::pipeline_view_mode(view_mode) else {
            return;
        };
        let override_planes = if subject == PictureSubject::Design {
            self.planes_override
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        } else {
            None
        };
        let stone_generation = if let Some(planes) = override_planes {
            geometry.planes = StoneGeometryBuf::from_halfspaces(&planes).planes;
            provisional_generation(self.shown_provisional_revision.load(Ordering::Relaxed))
        } else {
            generation
        };
        let view_serial = ViewSerial::next();
        self.keep_newest_view(ViewSlot {
            camera,
            size,
            view_mode,
            serial: view_serial,
        });
        self.submit_draw(
            RedrawRequest::Reproject {
                geometry: Arc::new(geometry),
                stone_generation,
                camera,
                size,
                view_mode,
                gear: wheel,
                view_serial,
                overlay: None,
                echo,
            },
            self.take_picture(subject),
            resize_only,
        );
    }

    /// Records the view the UI shows now when there is no stone to redraw yet (the first
    /// plan is still solving): a plan landing later is drawn at it. `view_mode` is the UI
    /// code; an unknown one is ignored.
    pub fn note_view(&self, camera: CameraPose, size: (u32, u32), view_mode: u8) {
        if let Some(view_mode) = Self::pipeline_view_mode(view_mode) {
            self.keep_newest_view(ViewSlot {
                camera,
                size,
                view_mode,
                serial: ViewSerial::next(),
            });
        }
    }

    /// The view of the most recently scheduled request.
    #[must_use]
    pub(in crate::gui) fn latest_view(&self) -> Option<ViewSlot> {
        *self.newest_view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `view` as [`Self::newest_view`] unless a higher serial is held.
    fn keep_newest_view(&self, view: ViewSlot) {
        let mut held = self
            .newest_view
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if held.is_none_or(|held| view.serial >= held.serial) {
            *held = Some(view);
        }
    }

    /// Submits a facet highlight update (hover, click, multi-select; see [`FacetOverlay`]).
    /// It re-renders with the camera, planes, size and view mode the worker last used, so the
    /// caller needs to resend none of them. A no-op before the worker has rendered anything.
    pub fn request_facet_overlay(&self, overlay: FacetOverlay) {
        self.submit(RedrawRequest::UpdateFacetOverlay(overlay), self.token());
    }

    /// Stores the provisional-tier and drag-follower outlines for the RENDER worker (see
    /// [`Self::outlines`]). Does NOT redraw: follow with [`Self::request_facet_overlay`].
    /// Only the 3D overlay path calls this; the Diagram view's overlays never clear outlines.
    ///
    /// `numbering` is the facet numbering the ids were read from (`None`: unstamped, always
    /// drawn); the worker draws a stamped set only on a stone numbered the same way.
    pub fn set_outlines(&self, provisional: &[u32], moved: &[u32], numbering: Option<u64>) {
        let mut outlines = self.outlines.lock().unwrap_or_else(PoisonError::into_inner);
        outlines.numbering = numbering;
        outlines.provisional.clear();
        outlines.provisional.extend_from_slice(provisional);
        outlines.moved.clear();
        outlines.moved.extend_from_slice(moved);
    }

    /// Makes each design [`Self::request_redraw`] draw `planes` instead of
    /// the planes its caller passes (`None` restores the caller's). Used by the Slice
    /// tool while a provisional facet is on screen -- see [`Self::planes_override`].
    pub fn set_planes_override(&self, planes: Option<Vec<(Vec3, f32)>>) {
        *self
            .planes_override
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = planes;
    }

    /// The newest design generation a replan was asked for, 0 for none.
    #[cfg(test)]
    #[must_use]
    pub fn newest_plan_generation(&self) -> u64 {
        self.newest_plan.load(Ordering::Relaxed)
    }

    /// Submits a replan-on-edit request to the PLAN worker.
    /// `live_update::plan_preview_limited` never runs on the UI thread.
    pub fn request_replan(&self, request: ReplanRequest) {
        let Some(view_mode) = Self::pipeline_view_mode(request.view_mode) else {
            return;
        };
        if let Some(revision) = provisional_revision(request.generation) {
            self.shown_provisional_revision
                .store(revision, Ordering::Relaxed);
        } else {
            self.newest_plan
                .fetch_max(request.generation, Ordering::Relaxed);
            #[cfg(feature = "ui-harness")]
            crate::harness_support::note_replan_requested(request.generation);
        }
        let token = if request.takes_picture {
            self.take_picture(PictureSubject::Design)
        } else {
            PictureToken {
                picture: 0,
                subject: PictureSubject::Design,
                ..self.token()
            }
        };
        let look = request.look.clone();
        let job = self.plan_job(request, view_mode);
        self.submit_plan(StampedPlan { token, job, look });
    }

    /// The job `request` asks for, whose view is now the newest one asked for.
    fn plan_job(&self, request: ReplanRequest, view_mode: ViewMode) -> PlanJob {
        let view_serial = ViewSerial::next();
        self.keep_newest_view(ViewSlot {
            camera: request.camera,
            size: request.size,
            view_mode,
            serial: view_serial,
        });
        PlanJob {
            design: request.design,
            basis: request.basis,
            camera: request.camera,
            size: request.size,
            selected_tier: request.selected_tier,
            n_d: request.n_d,
            view_mode,
            view_serial,
            generation: request.generation,
            tint_preform: request.tint_preform,
            enlarged_panel: panel_kind_from_index(request.enlarged_panel),
            cut_steps: request.cut_steps,
        }
    }

    /// The plan of the preview `ticket`, and the picture taken for it (UI thread). The plan is
    /// drawn by [`Self::draw_plan`] on a worker of the caller: it takes no part in the plan
    /// gate and does not count as the newest plan of the design. `None` for an unknown view
    /// mode, which takes no picture.
    #[must_use]
    pub fn preview_plan(&self, ticket: u64, request: ReplanRequest) -> Option<StampedPlan> {
        let view_mode = Self::pipeline_view_mode(request.view_mode)?;
        let token = self.take_picture(PictureSubject::Preview { ticket });
        let job = self.plan_job(request, view_mode);
        Some(StampedPlan {
            token,
            job,
            look: None,
        })
    }

    /// Plans on the caller's worker and submits only while its turn still owns the request.
    pub fn draw_plan(&self, plan: StampedPlan, superseded: impl Fn() -> bool) {
        if superseded() {
            return;
        }
        let frame = (self.work.plan)(plan.job);
        if !superseded() {
            self.submit(RedrawRequest::Planned(Box::new(frame)), plan.token);
        }
    }

    /// Records the tiers the Cut slider's cut shows now (`None`: the finished stone). The
    /// editor calls it on every committed replan, before the frame of that cut lands.
    pub fn set_live_cut_tiers(&self, tiers: Option<CutTiers>) {
        *self
            .live_cut_tiers
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = tiers.map(Arc::new);
    }

    /// The tiers the Cut slider's cut shows now, as last set by [`Self::set_live_cut_tiers`].
    #[must_use]
    pub fn live_cut_tiers(&self) -> Option<Arc<CutTiers>> {
        self.live_cut_tiers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Raises [`Self::generation_floor`] to at least `floor`, called on each wholesale design
    /// replacement. It never moves backwards.
    pub fn bump_generation_floor(&self, floor: u64) {
        let mut token = self.picture.lock().unwrap_or_else(PoisonError::into_inner);
        self.generation_floor.fetch_max(floor, Ordering::Relaxed);
        token.document = token.document.max(floor);
        token.picture += 1;
    }

    /// Whether this frame's generation is older than the current document's floor.
    #[must_use]
    pub fn frame_is_behind_floor(&self, planned: bool, generation: u64) -> bool {
        super::render::frame_is_behind_floor(
            planned,
            generation,
            self.generation_floor.load(Ordering::Relaxed),
        )
    }
}
