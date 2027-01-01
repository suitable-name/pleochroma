//! The browser's compare surfaces: the shared compare view on two designs. The compare
//! dialog opens view only from the Baseline table ("Compare Visually...") and from a Design
//! Paths card ("Compare..."); the Optimize tab's "Compare..." opens the Optimize comparison
//! inline in the main view area (`optimizer-inline-open`); the Retarget dialog embeds it
//! (`embedded-open`).
//!
//! One [`Session`] lives in a `thread_local!`. Opening a comparison replaces any open one:
//! the previous session's figures jobs are cancelled and its render lease is released.
//!
//! # Keep After and Discard
//!
//! A session that offers Keep (Optimize and Retarget) captures an [`origins::KeepGuard`]
//! when it opens. "Keep After" first checks with [`origins::guard_still_matches`] that the
//! originating feature's Apply would still commit exactly what was compared -- refusing a
//! stale candidate with the desktop sentence -- and then hands over to that feature's own
//! Apply: `editor::optimize::apply` or `editor::retarget::apply`. Nothing here applies an
//! edit. "Discard" closes and ends the preview: an Optimize Discard bumps
//! `optimize-preview-reset-serial`; the pending result or proposal itself stays.
//!
//! # Sides and solving
//!
//! A side whose design comes without solved masts is solved on the figures Worker
//! (`SolveRequest::Solve` under `JobKey::Compare(side)`). When both sides are settled
//! (solved, or failed with the solver's sentence) the shared
//! [`CompareSession`](pleochroma_editor::compare_view::session::CompareSession) is built
//! with `CompareSide::from_solved` or `CompareSide::unsolved`, the pose is fitted to the
//! larger stone, and the solid frames and the figures strip start.
//!
//! # Frames
//!
//! Solid frames are drawn on the page by [`frames`] with `pleochroma_solid::preview` at the
//! shared pose and the slot's physical pixel size. The Overlay layout's difference layer
//! comes from the two pick buffers (`compare_view::overlay::difference_overlay`). Traced
//! frames (Path-Traced and Ray-Traced) run on the render pool under the
//! `Borrower::CompareTrace` lease after the pose settles: one side at a time through
//! `render::live_ray::deliver_noting` and `start`, with the path tracer's denoised picture or
//! the ray tracer's sum. What Ray-Traced leaves out of a side stands in the status line.
//!
//! # Strip
//!
//! [`strip`] measures both sides on the figures Worker (`SolveRequest::MeasureTableUp`),
//! then the tilt average (`ScoreDesign { tilt: true }`) and the pattern rating
//! (`MeasurePattern` with maps), all under `JobKey::Compare(side)` one job per side at a
//! time. The strip's text is `SessionMetrics`'.

mod actions;
mod frames;
pub(super) mod origins;
pub(super) mod strip;

use origins::{KeepGuard, OpenRequest};

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use pleochroma::{
    color::metrics::AxisProfile, geometry::meet_solver::SolvedTier, optics::materials::GemMaterial,
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    compare_view::{
        origins::{CURRENT_DESIGN_LABEL, ReferenceOffer, baseline_label, reference_options},
        ray_notes::PairNotices,
        session::{
            self, CompareOrigin, CompareSession, CompareSide as SharedSide, FrameBook, Renderer,
            KEEP_WAITS, TRACED_SPP, TracedProgress, figures_note_text, reduced_spp_note,
            resolve_side_material, status_text,
        },
        sizes::pixel_size,
        strip::{RatedSide, SessionMetrics},
    },
    guide::solving_events::COMPARE_WINDOW_OPENED,
    metric_deltas::OpticalFigures,
    snapshot::NO_BASELINE,
};
use pleochroma_solid::preview::{CameraPose, DEFAULT_MESH_BOUNDING_RADIUS, PreviewPipeline};
use pleochroma_web_core::{interface_scale, jobs::JobKey, scene::glow_figures_note};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};

use crate::{
    AppWindow, CompareModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    render::lease,
};

/// The browser offers one Tilt Average Range: every tilt, 90 degrees each way.
pub(super) const TILT_WINDOW_DEG: u8 = 90;

/// One side of a comparison to open: its label, its design and, when the caller already
/// holds them, its solved masts.
pub struct CompareSide {
    /// The header and caption label of the side.
    pub label: String,
    /// The design to show.
    pub design: Rc<Design>,
    /// Its solved masts; `None` solves the design on the figures Worker.
    pub solved: Option<Vec<SolvedTier>>,
}

/// One side's state inside an open session.
pub struct SideState {
    pub(super) label: String,
    pub(super) design: Rc<Design>,
    pub(super) solved: Option<Vec<SolvedTier>>,
    pub(super) solve_error: Option<String>,
    /// The side is solved or failed: it has something final to show or says why not.
    pub(super) settled: bool,
    pub figures: Option<OpticalFigures>,
    /// The table-up measurement job of this side answered (or was skipped for a failed
    /// solve).
    pub(super) table_done: bool,
    /// The figures job's own material refusal sentence, when it had one.
    pub(super) material_refusal: Option<String>,
    pub(super) profiles: Option<Vec<AxisProfile>>,
    pub(super) rated: Option<RatedSide>,
    pub(super) jobs: strip::SideJobs,
    /// The solid raster pipeline of this side.
    pub(super) pipeline: PreviewPipeline,
    /// Whether `pipeline` holds a planned stone (reproject can redraw it).
    pub(super) pipeline_planned: bool,
    /// The pick buffer of the last solid frame when it showed a real solid.
    pub(super) pick: Vec<u32>,
}

/// What the page tests read of a side.
#[cfg(all(feature = "ui-harness", not(target_arch = "wasm32")))]
impl SideState {
    /// The design the side shows.
    #[must_use]
    pub fn design(&self) -> &Design {
        &self.design
    }

    /// Whether the side holds solved masts.
    #[must_use]
    pub const fn has_masts(&self) -> bool {
        self.solved.is_some()
    }
}

/// The state of the open comparison dialog.
pub struct Session {
    pub(super) id: u64,
    pub(super) origin: CompareOrigin,
    /// What "Keep After" would commit, captured when the session opened.
    pub(super) guard: KeepGuard,
    /// The reference picker's shown index, to put it back when a change is refused.
    pub(super) reference_index: i32,
    pub sides: Box<[SideState]>,
    /// The materials this comparison resolves its designs with: the page's at the opening
    /// and what the sides bring. Made once; a frame shares it.
    pub(super) materials: Rc<[GemMaterial]>,
    /// The shared session, once both sides are settled.
    pub(super) compare: Option<CompareSession>,
    pub(super) metrics: Option<SessionMetrics>,
    /// The one camera pose both sides share.
    pub(super) pose: CameraPose,
    /// The larger bounding radius of the two solids.
    pub(super) radius: f64,
    pub(super) renderer: Renderer,
    pub(super) mode: i32,
    /// The image slot's physical pixel size.
    pub(super) size_px: (u32, u32),
    pub(super) frames: FrameBook,
    pub(super) drag_held: bool,
    pub(super) traced_progress: TracedProgress,
    pub(super) traced_spp: [u32; 2],
    /// A traced view's refusal sentence, shown after the status line.
    pub(super) trace_note: Option<String>,
    /// What the Ray-Traced view leaves out of each side of the traced pair.
    pub(super) ray_notices: PairNotices,
    /// The strip's table-up state was built and its runs started.
    pub(super) strip_started: bool,
}

impl Session {
    /// The shared side `index` (0 before, 1 after), once the session is built.
    pub(super) fn shared_side(&self, index: usize) -> Option<&SharedSide> {
        let compare = self.compare.as_ref()?;
        if index == 0 {
            compare.before.as_ref()
        } else {
            compare.after.as_ref()
        }
    }
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static NEXT_ID: Cell<u64> = const { Cell::new(0) };
}

/// Runs `f` on the open session; `None` when none is open or it is already borrowed.
pub fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    SESSION.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        slot.as_mut().map(f)
    })
}

/// What the figures-note line says about the effects the optical figures ignore, naming
/// only what either side has on.
fn figures_note_for(before: &SharedSide, after: &SharedSide) -> String {
    let [inclusions, surface, structure] =
        [0, 1, 2].map(|index| before.figures_ignored[index] || after.figures_ignored[index]);
    figures_note_text(inclusions, surface, structure).unwrap_or_default()
}

/// The shared side of one settled side: solved with its stone, or unsolved with its
/// sentence and no stone.
fn shared_side_of(
    design: &Design,
    label: String,
    solved: Option<&[SolvedTier]>,
    error: Option<String>,
    custom: &[GemMaterial],
) -> SharedSide {
    match solved {
        Some(masts) => SharedSide::from_solved(
            design,
            masts,
            label.clone(),
            resolve_side_material(design, custom),
        )
        .unwrap_or_else(|| {
            SharedSide::unsolved(
                design,
                label,
                "The solved depths do not fit the design.".to_owned(),
                resolve_side_material(design, custom),
            )
        }),
        None => SharedSide::unsolved(
            design,
            label,
            error.unwrap_or_else(|| "The design does not solve.".to_owned()),
            resolve_side_material(design, custom),
        ),
    }
}

/// Marks `index` settled with `solved` or the solve `error`.
pub(super) fn settle_side(
    session: &mut Session,
    index: usize,
    solved: Option<Vec<SolvedTier>>,
    error: Option<String>,
) {
    let side = &mut session.sides[index];
    side.solved = solved;
    side.solve_error = error;
    side.settled = true;
}

/// Builds the shared session once both sides are settled, then starts the figures
/// measurements; does nothing while a side is still solving or after it is built.
pub(super) fn maybe_ready(ctx: &Ctx) {
    let library = ctx.state.borrow().custom_records.clone();
    let built = with_session(|s| {
        if s.compare.is_some() || !(s.sides[0].settled && s.sides[1].settled) {
            return None;
        }
        let custom = Rc::clone(&s.materials);
        let before_side = &s.sides[0];
        let after_side = &s.sides[1];
        let before = shared_side_of(
            &before_side.design,
            before_side.label.clone(),
            before_side.solved.as_deref(),
            before_side.solve_error.clone(),
            &custom,
        );
        let after = shared_side_of(
            &after_side.design,
            after_side.label.clone(),
            after_side.solved.as_deref(),
            after_side.solve_error.clone(),
            &custom,
        );
        let glow = glow_figures_note(
            &library,
            [&before, &after]
                .into_iter()
                .filter_map(|side| side.material.as_ref().ok())
                .map(|material| material.name.as_str()),
        );
        let mut note = figures_note_for(&before, &after);
        if let Some(glow) = glow {
            format!("{note} {glow}").trim_start().clone_into(&mut note);
        }
        let compare = CompareSession::assemble(Some(before), Some(after), s.origin, s.pose);
        s.pose = compare.pose;
        s.radius = compare.radius;
        let keep_problem = compare.keep_problem();
        s.compare = Some(compare);
        Some((note, keep_problem))
    });
    let Some((note, keep_problem)) = built.flatten() else {
        return;
    };
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<CompareModel>();
        model.set_figures_note(note.into());
        push_keep_problem(&model, keep_problem);
    }
    frames::request_frames(ctx, Duration::from_millis(session::TRACED_SETTLE_MS));
    strip::begin_measurements(ctx);
}

/// Pushes the dimmed status line of the open session, including the reduced-samples note
/// and a traced refusal.
pub(super) fn push_status(ctx: &Ctx) {
    let status = with_session(|s| {
        let mut text = status_text(
            s.compare.as_ref(),
            s.renderer,
            s.traced_progress,
            TRACED_SPP,
        );
        s.ray_notices.append_to(&mut text, s.renderer);
        if s.renderer == Renderer::Traced
            && s.traced_progress == TracedProgress::Done
            && let Some(note) = reduced_spp_note(s.traced_spp, TRACED_SPP)
        {
            text.push_str("  \u{b7}  ");
            text.push_str(&note);
        }
        if let Some(reason) = &s.trace_note {
            text.push_str("  \u{b7}  ");
            text.push_str(reason);
        }
        text
    });
    if let (Some(status), Some(ui)) = (status, ctx.ui.upgrade()) {
        ui.global::<CompareModel>().set_status(status.into());
    }
}

/// Pushes the session's refusal, using an empty string when the change is available.
fn push_keep_problem(model: &CompareModel<'_>, problem: Option<&str>) {
    model.set_keep_problem(problem.unwrap_or_default().into());
}

/// Pushes the empty compare model of a closed dialog.
fn reset_model(ui: &AppWindow) {
    let model = ui.global::<CompareModel>();
    model.set_is_open(false);
    model.set_before_label("".into());
    model.set_after_label("".into());
    model.set_before_image(Image::default());
    model.set_after_image(Image::default());
    model.set_overlay_image(Image::default());
    model.set_status("".into());
    model.set_figures_note("".into());
    push_keep_problem(&model, Some(KEEP_WAITS));
    model.set_show_keep_discard(false);
    model.set_reference_available(false);
    model.set_reference_index(0);
    model.set_after_waiting(false);
    model.set_before_unavailable(false);
    model.set_embedded_open(false);
    model.set_optimizer_inline_open(false);
    strip::clear_model(&model);
}

/// Closes the open session: stops its traces, releases the render lease and cancels its
/// figures jobs. Returns the pose it was at, for opening another comparison at the same
/// view.
pub(super) fn teardown(ctx: &Ctx) -> Option<CameraPose> {
    let session = SESSION.with(|cell| cell.borrow_mut().take());
    frames::reset();
    let session = session?;
    crate::figures::cancel(JobKey::Compare(0));
    crate::figures::cancel(JobKey::Compare(1));
    lease::release(
        ctx,
        pleochroma_web_core::render_lease::Borrower::CompareTrace,
    );
    Some(session.pose)
}

/// Closes the comparison surface -- the compare dialog, the inline Optimize pane or the
/// embedded Retarget pane: stops its traces, releases the render lease, cancels its figures
/// jobs and empties the model. A pending Optimize result or Retarget proposal stays.
pub fn close(ctx: &Ctx) {
    let _ = teardown(ctx);
    if let Some(ui) = ctx.ui.upgrade() {
        reset_model(&ui);
    }
}

pub use actions::{close_embedded, invalidate_inline, open_retarget_embedded};
pub use strip::palette_changed;

/// The scale factor of the compare slot: the browser's device ratio of the interface
/// scale.
fn slot_scale(ctx: &Ctx, ui: &AppWindow) -> f32 {
    let percent = ctx.state.borrow().preferences.ui_scale_percent;
    let ui_ratio = if percent == 0 {
        1.0
    } else {
        f32::from(percent) / 100.0
    };
    interface_scale::raster_ratio(ui.window().scale_factor(), ui_ratio)
}

/// Opens a view-only comparison: `before` on the left, `after` on the right, at `origin`.
/// Opening another comparison replaces the open one. `materials` are what the sides bring
/// and the page's catalog does not hold.
pub fn open_view_only(
    ctx: &Ctx,
    before: CompareSide,
    after: CompareSide,
    origin: CompareOrigin,
    materials: Vec<GemMaterial>,
) {
    open_request(
        ctx,
        OpenRequest {
            origin,
            guard: KeepGuard::ViewOnly,
            before,
            after,
            reference: ReferenceOffer::default(),
            materials,
        },
    );
}

/// A fresh side of a request being opened: solved already, or to be solved on the figures
/// Worker.
fn make_side(input: CompareSide) -> SideState {
    let settled = input.solved.is_some();
    SideState {
        label: input.label,
        design: input.design,
        solved: input.solved,
        solve_error: None,
        settled,
        figures: None,
        table_done: false,
        material_refusal: None,
        profiles: None,
        rated: None,
        jobs: strip::SideJobs::default(),
        pipeline: PreviewPipeline::new(),
        pipeline_planned: false,
        pick: Vec::new(),
    }
}

/// Fills the model for a newly opened request: labels, empty images, the reference picker
/// and the surface flags of `origin`.
fn prepare_model(
    model: &CompareModel<'_>,
    origin: CompareOrigin,
    reference: &ReferenceOffer,
    before: &CompareSide,
    after: &CompareSide,
    renderer: Renderer,
    split_fraction: f32,
) {
    model.set_before_label(before.label.as_str().into());
    model.set_after_label(after.label.as_str().into());
    model.set_before_image(Image::default());
    model.set_after_image(Image::default());
    model.set_overlay_image(Image::default());
    model.set_after_waiting(false);
    model.set_before_unavailable(false);
    model.set_reference_available(reference.original_label.is_some());
    model.set_reference_options(ModelRc::new(VecModel::from(
        reference_options(reference)
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    model.set_reference_index(reference.selected.index());
    push_keep_problem(model, Some(KEEP_WAITS));
    model.set_show_keep_discard(origin.offers_keep());
    model.set_figures_note("".into());
    model.set_split_fraction(split_fraction);
    strip::clear_model(model);
    let solving = status_text::<SharedSide>(None, renderer, TracedProgress::Done, TRACED_SPP);
    model.set_status(solving.into());
    model.set_is_open(true);
    model.set_optimizer_inline_open(origin == CompareOrigin::Optimize);
    model.set_embedded_open(origin == CompareOrigin::Retarget);
}

/// Opens (or replaces) the comparison on `request`: sets the model up for the request's
/// origin -- the dialog for a view-only comparison, the inline main-view-area pane for
/// Optimize, the embedded Retarget dialog pane for Retarget -- starts the solve of any side
/// without masts and builds the session once both sides are settled.
pub(super) fn open_request(ctx: &Ctx, request: OpenRequest) {
    let OpenRequest {
        origin,
        guard,
        before,
        after,
        reference,
        materials: brought,
    } = request;
    let previous_pose = teardown(ctx);
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let scale = slot_scale(ctx, &ui);
    let model = ui.global::<CompareModel>();
    let size_px = pixel_size(model.get_image_width(), model.get_image_height(), scale);
    let renderer = Renderer::from_index(model.get_renderer_index());
    let mode = model.get_mode_index();
    let split_fraction = session::clamp_split_fraction(model.get_split_fraction());
    let pose = previous_pose.unwrap_or_else(|| {
        let app = ctx.state.borrow();
        CameraPose {
            roll: 0.0,
            yaw: app.view.yaw,
            pitch: app.view.pitch,
            distance: app.view.distance,
            pan: [0.0, 0.0],
        }
    });
    prepare_model(
        &model,
        origin,
        &reference,
        &before,
        &after,
        renderer,
        split_fraction,
    );
    let id = NEXT_ID.with(|next| {
        let id = next.get().wrapping_add(1);
        next.set(id);
        id
    });
    let materials: Rc<[GemMaterial]> = {
        let app = ctx.state.borrow();
        app.custom_materials.iter().cloned().chain(brought).collect()
    };
    let session = Session {
        materials,
        id,
        origin,
        guard,
        reference_index: reference.selected.index(),
        sides: vec![make_side(before), make_side(after)].into_boxed_slice(),
        compare: None,
        metrics: None,
        pose,
        radius: DEFAULT_MESH_BOUNDING_RADIUS,
        renderer,
        mode,
        size_px,
        frames: FrameBook::default(),
        drag_held: false,
        traced_progress: TracedProgress::Done,
        traced_spp: [TRACED_SPP; 2],
        trace_note: None,
        ray_notices: PairNotices::default(),
        strip_started: false,
    };
    SESSION.with(|cell| *cell.borrow_mut() = Some(session));
    if origin == CompareOrigin::Snapshot {
        crate::editor::guide::raise(ctx, COMPARE_WINDOW_OPENED);
    }
    let need_solve =
        with_session(|s| [!s.sides[0].settled, !s.sides[1].settled]).unwrap_or([false; 2]);
    for (side, needed) in need_solve.into_iter().enumerate() {
        if needed {
            strip::push_job(side, strip::JobKind::Solve);
            strip::pump(ctx, side);
        }
    }
    maybe_ready(ctx);
}

/// "Compare Visually..." on the Compare to Baseline panel: the held Baseline against the
/// open design, view only.
pub fn open_snapshot_compare(ctx: &Ctx) {
    if !crate::editor::baseline::marker().1 {
        show_message(ctx, MessageKind::Info, NO_BASELINE);
        return;
    }
    let Some((_, snapshot)) = crate::editor::baseline::current() else {
        return;
    };
    let Some((design, solved)) = ({
        let app = ctx.state.borrow();
        app.design.as_ref().map(|state| {
            (
                Rc::new(state.session.design.clone()),
                app.current_solved().map(<[SolvedTier]>::to_vec),
            )
        })
    }) else {
        return;
    };
    let before = CompareSide {
        label: baseline_label(&snapshot.label),
        design: Rc::new(snapshot.design),
        solved: snapshot.solved,
    };
    let after = CompareSide {
        label: CURRENT_DESIGN_LABEL.to_owned(),
        design,
        solved,
    };
    open_view_only(ctx, before, after, CompareOrigin::Snapshot, Vec::new());
}

/// A pose drag in logical pixels orbits the shared camera and redraws the solid pair at
/// once; a traced pair waits for the drag's end.
fn on_orbit(ctx: &Ctx, dx: f32, dy: f32) {
    with_session(|s| {
        s.pose = session::orbit(s.pose, dx, dy);
    });
    frames::request_frames(ctx, Duration::from_millis(session::TRACED_SETTLE_MS));
}

fn on_zoom(ctx: &Ctx, delta: f32) {
    with_session(|s| {
        let radius = s.radius;
        s.pose = session::zoom(s.pose, delta, radius);
    });
    frames::request_frames(ctx, Duration::from_millis(session::TRACED_SETTLE_MS));
}

fn on_reset_pose(ctx: &Ctx) {
    with_session(|s| {
        s.pose = session::default_pose(s.radius);
    });
    frames::request_frames(ctx, Duration::from_millis(session::TRACED_SETTLE_MS));
}

fn on_renderer_changed(ctx: &Ctx, index: i32) {
    let traced = Renderer::from_index(index).is_traced();
    let live = with_session(|s| {
        s.renderer = Renderer::from_index(index);
        if !traced {
            s.trace_note = None;
        }
        s.id
    });
    if live.is_none() {
        return;
    }
    if !traced {
        frames::release_lease(ctx);
    }
    frames::request_frames(ctx, Duration::ZERO);
}

fn on_size_changed(ctx: &Ctx, width: f32, height: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let size = pixel_size(width, height, slot_scale(ctx, &ui));
    let changed = with_session(|s| {
        if s.size_px == size {
            return false;
        }
        s.size_px = size;
        true
    });
    if changed == Some(true) {
        frames::request_frames(ctx, Duration::from_millis(session::TRACED_SETTLE_MS));
    }
}

/// Wires the compare surfaces' callbacks. Call once from `editor::wire`.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    actions::wire(ui, ctx);
    let model = ui.global::<CompareModel>();
    let c = ctx.clone();
    model.on_open_snapshot(move || {
        if crate::editor::settle_typed(&c) {
            open_snapshot_compare(&c);
        }
    });
    // The browser's views refresh from their own poll; nothing to recompute here.
    model.on_inline_visibility_changed(move || {});
    let c = ctx.clone();
    model.on_orbit(move |dx, dy| on_orbit(&c, dx, dy));
    let c = ctx.clone();
    model.on_zoom(move |delta| on_zoom(&c, delta));
    let c = ctx.clone();
    model.on_reset_pose(move || on_reset_pose(&c));
    let c = ctx.clone();
    model.on_drag_begin(move || frames::drag_begin(&c));
    let c = ctx.clone();
    model.on_drag_end(move || frames::drag_end(&c));
    let c = ctx.clone();
    model.on_close(move || close(&c));
    let c = ctx.clone();
    model.on_mode_changed(move |index| {
        with_session(|s| s.mode = index);
        frames::request_frames(&c, Duration::from_millis(session::TRACED_SETTLE_MS));
    });
    let c = ctx.clone();
    model.on_renderer_changed(move |index| on_renderer_changed(&c, index));
    let c = ctx.clone();
    model.on_size_changed(move |width, height| on_size_changed(&c, width, height));
    let c = ctx.clone();
    model.on_tilt_requested(move || strip::start_tilt(&c));
    let c = ctx.clone();
    model.on_tilt_cancelled(move || strip::cancel_tilt(&c));
    let c = ctx.clone();
    model.on_pattern_requested(move || strip::start_pattern(&c));
}
