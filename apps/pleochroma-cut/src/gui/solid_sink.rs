//! The real [`PreviewSink`] that hops a finished solid-preview frame back onto the
//! UI thread, plus the trace/solid plane-arrangement agreement check it feeds.

mod landing;
mod late_rows;
mod publish;

use crate::gui::messages::MessageKind;
#[cfg(test)]
use publish::{PLANE_REPUBLISH_EPSILON, frosting_survives, planes_equal_within};
use publish::{StonePublish, sync_planes_and_check_trace_match};
#[cfg(test)]
pub(in crate::gui) use publish::{admit_traced_frame, record_traced_frame};

use crate::{
    MainWindow, SolidPreviewModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::{self, SolvedPanel},
        show_toast,
        solid_preview::{
            cut_slider,
            diagram_wiring::{DiagramShown, ShownDiagram},
            facet_selection,
            preview_state::{
                FacetOwners, FiledPlan, FrameGeometry, LastSolved, LateFindings, PickBuffer,
                PictureFailure, PictureSubject, PreviewFrame, PreviewSink, SolidLastSolved,
                SolidPreviewState, Verdict,
            },
        },
        view_modes::EditViewMode,
    },
};
pub(in crate::gui) use landing::frame_files_masts;
use landing::{
    Landing, file, file_frame_masts, findings_are_stale, frame_is_superseded, frame_landing,
    land_failure, owners_to_keep, plan_is_filed, solved_watermark,
};
use late_rows::LateRows;
use pleochroma::geometry::meet_solver::SolvedTier;
use slint::{ComponentHandle, Weak};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

crate::gui::window_local::window_local! {
    /// Which committed frames have pushed their rows, and findings that arrived before their
    /// frame -- see [`LateRows`]. Only ever touched inside [`PreviewSink`]'s
    /// `upgrade_in_event_loop` closures, so it lives on the UI thread.
    static LATE_ROWS: LateRows, holds: |_| false;
}

/// The real [`PreviewSink`]. Hops a finished solid-preview frame to the UI thread, where it
/// is pushed into `SolidPreviewModel`.
///
/// `pick`, `last_solved`, the shown diagram and the hover tables are plain `Arc<Mutex<..>>`
/// state, not Slint properties, so the editor's and the Diagram's hover and click callbacks
/// and the next replan read them without a window handle. They are stored on the UI thread
/// inside [`PreviewSink::apply`]'s `upgrade_in_event_loop` closure, together with the image
/// swap: a click on the image still on screen must resolve against that image's own pick
/// buffer. See `preview_state`'s "Where `last_solved` lives" for why they are not on
/// `gui::editor::state::EditorState`.
#[derive(Clone)]
pub(super) struct SlintSolidSink {
    pub(super) ui: Weak<MainWindow>,
    pub(super) pick: Arc<Mutex<Option<PickBuffer>>>,
    pub(super) last_solved: SolidLastSolved,
    /// The diagram on screen (`PreviewFrame::diagram` with the frame's labels and owners):
    /// its facet, tooth and panel answers back the hover, the click and the double-click that
    /// enlarges a panel. It has its own pixel layout, so it stays apart from `pick`.
    pub(super) diagram: DiagramShown,
    /// The Solid view's facet id -> hover tooltip text, from every frame's
    /// [`PreviewFrame::hover_text`]. The solid picking callbacks read it through
    /// `SolidPickState`, so they need no `FacetMap` per mouse move.
    pub(super) hover_text: Arc<Mutex<Arc<Vec<String>>>>,
    /// The Solid view's own facet id -> owning flat and concave tier tables, from every
    /// frame's [`PreviewFrame::facet_owners`] -- see `hover_text`'s doc comment.
    pub(super) facet_owners: Arc<Mutex<Arc<FacetOwners>>>,
    /// The shared render context.
    ///
    /// A finished frame's [`PreviewFrame::planes`] are published into
    /// `RenderContext::active_planes` when they differ by more than
    /// `PLANE_REPUBLISH_EPSILON`, so a camera orbit after a live edit re-issues the
    /// edited geometry instead of the older one.
    ///
    /// Also holds, by `Arc` identity, the arrangements of the solid and the path-traced frame on
    /// screen, which decide `trace_matches_solid` (`RenderContext::traced_matches_solid`).
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    /// The loaded solid's bounding radius (`PreviewFrame::mesh_bounding_radius`). The orbit
    /// zoom clamp and the "Fit" pose read it through `render::camera_lighting`; only this
    /// sink writes it.
    pub(super) mesh_bounding_radius: Arc<Mutex<f64>>,
    /// The mesh geometry, camera pose and raster size of the frame on screen
    /// (`PreviewFrame::geometry`), stored inside the same UI-thread closure that
    /// swaps `pick` -- so the manipulation handles are always projected with the
    /// pose and size of the pick buffer a click resolves against. Shared with
    /// `SolidPickState::geometry`.
    pub(super) geometry: Arc<Mutex<Option<FrameGeometry>>>,
    /// The controller this sink belongs to, filled in right after the controller is built
    /// (it takes the sink in its constructor, so the sink cannot hold it any earlier).
    /// Read at landing to check the picture and when the Diagram needs a redraw.
    pub(super) preview_state: Arc<Mutex<std::sync::Weak<SolidPreviewState>>>,
}

crate::gui::window_local::window_local! {
    /// How many frames in a row [`heal_missing_diagram`] has asked to have redrawn; reset by
    /// the first frame that shows the Diagram (or by leaving the Diagram view). UI-thread-only.
    static DIAGRAM_HEALS: u32, holds: |_| false;
}

/// How many redraws in a row [`heal_missing_diagram`] may ask for before it gives up and
/// leaves the picture as it is: the next ordinary redraw (a camera move, an edit, the next
/// view-mode click) draws the Diagram again, but a defect that made every redraw come back
/// without one must not turn into an endless redraw loop.
const MAX_DIAGRAM_HEALS: u32 = 3;

/// Asks the render worker for one more redraw at the current pose when a frame lands on the
/// Diagram view without a Diagram while its stone closed.
///
/// Such a frame was drawn at another view mode (a request made before the mode changed).
/// The Diagram view shows only its "Solve to preview" placeholder without a Diagram frame,
/// and nothing else asks again. A frame with a status banner is not this case: its missing
/// Diagram has a reason (`frame_closed` requires a solid and no status).
///
/// The redraw is a camera-follow `Reproject` at the window's view mode, which also restores
/// the worker's remembered mode to the Diagram. Bounded by [`MAX_DIAGRAM_HEALS`].
fn heal_missing_diagram(
    ui: &MainWindow,
    sink: &SlintSolidSink,
    frame_has_diagram: bool,
    frame_closed: bool,
) {
    let wants_diagram = EditViewMode::from_raw(ui.global::<SolidPreviewModel>().get_view_mode())
        == EditViewMode::Diagram;
    if !wants_diagram || frame_has_diagram {
        DIAGRAM_HEALS.set(0);
        return;
    }
    let heals = DIAGRAM_HEALS.with(|heals| *heals);
    if !frame_closed || heals >= MAX_DIAGRAM_HEALS {
        return;
    }
    let Some(preview_state) = sink
        .preview_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .upgrade()
    else {
        return;
    };
    DIAGRAM_HEALS.set(heals + 1);
    let ctx = RenderContext::lock(&sink.render_ctx);
    crate::gui::render::camera_lighting::resubmit_at_current_pose(ui, &ctx, &preview_state);
}

/// Records that the path-traced frame of scene `scene_generation` is on screen and updates
/// `SolidPreviewModel.trace_matches_solid`. The one presentation step of the local and the
/// remote path: what the frame was traced with is the arrangement of its own scene generation
/// from its submission ([`RenderContext::note_traced_scene`]), never the live `active_planes`
/// of the moment it is delivered, so an old frame is not labelled with newer geometry.
///
/// `false` when a newer frame is already on screen: the caller must then show nothing.
pub(in crate::gui) fn note_traced_frame(
    ui: &MainWindow,
    render_ctx: &Mutex<RenderContext>,
    scene_generation: u64,
) -> bool {
    let Some(matches) = publish::admit_traced_frame(render_ctx, scene_generation) else {
        return false;
    };
    ui.global::<SolidPreviewModel>()
        .set_trace_matches_solid(matches);
    true
}

/// Empties the tracer's stone for a refused frame, under the same arbitration as a publish (a
/// frame behind the live design, `generation` 0, or a Library or job owner changes nothing), so
/// the tracer never keeps tracing the previous stone as current; the next valid frame redraws.
pub(super) fn clear_refused_stone(render_ctx: &Mutex<RenderContext>, generation: u64) {
    let mut ctx = RenderContext::lock(render_ctx);
    if generation == 0
        || matches!(
            ctx.planes_owner,
            PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. }
        )
    {
        return;
    }
    let design_gear = ctx.design_gear;
    if ctx.claim_active_geometry(
        Arc::new(Vec::new()),
        Arc::new(Vec::new()),
        Vec::new(),
        0,
        design_gear,
        PlanesOwner::Editor { generation },
    ) {
        ctx.dirty = true;
    }
}

/// The status line of a frame whose planes the tracer refuses: it says so
/// instead of leaving the previous stone on screen without a word. Any other frame keeps its own
/// `status`.
pub(super) fn refused_planes_status(planes_refused: bool, status: String) -> String {
    if planes_refused {
        "This stone has a facet plane that cannot be traced.".to_string()
    } else {
        status
    }
}

/// Stores a landed frame's own label and owner tables (see `SlintSolidSink::hover_text`).
/// Returns the shared label table the optical overlay gets, made only for a `committed` frame,
/// so there is one clone per committed frame. Split out of [`SlintSolidSink::apply`] to keep
/// it short.
fn store_tables(
    sink: &SlintSolidSink,
    committed: bool,
    frame: (Arc<Vec<String>>, Arc<FacetOwners>),
) -> Option<Arc<Vec<String>>> {
    let optical_labels = committed.then(|| Arc::clone(&frame.0));
    store_value(&sink.hover_text, frame.0);
    store_value(&sink.facet_owners, frame.1);
    optical_labels
}

/// Files a frame's solved `masts`: into the shared `solid_last_solved` cache under
/// `generation` for a committed frame. A provisional frame of the Slice tool (`committed`
/// is `false`) only goes to the provisional tier's own session, which needs them for its
/// outline and handles; nothing else may see them.
///
/// The cache generation never moves backwards: a finish-only edit re-stamps the cache to the new
/// generation (`refresh_editor_panel_finish_only`), so a late frame of the generation before it
/// must not write its masts over the re-stamp ([`cache_accepts`]; the same rule as
/// `finished_stone::remember_masts`). `apply` already drops a planned frame behind the watermark
/// (`frame_is_superseded`); this guard keeps the write itself safe too.
fn store_solved(
    committed: bool,
    generation: u64,
    masts: Vec<SolvedTier>,
    last_solved: &SolidLastSolved,
) {
    if committed {
        let mut guard = last_solved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if cache_accepts(guard.as_ref().map(|held| held.generation), generation) {
            // The design these masts were solved for, when the editor still knows it: the
            // stash of this generation (`auto_solve::design_of_generation`), or what the cache
            // already held for the same generation.
            let design = editor::design_of_generation(generation).or_else(|| {
                guard
                    .as_ref()
                    .filter(|held| held.generation == generation)
                    .and_then(|held| held.design.clone())
            });
            *guard = Some(LastSolved {
                generation,
                masts,
                design,
                dirty_since: std::collections::BTreeSet::new(),
            });
        }
    } else {
        editor::note_provisional_frame_masts(generation, masts);
    }
}

/// Whether a frame of `generation` may overwrite a `solid_last_solved` cache stamped `stored`
/// (`None` for an empty cache): any cache that is not newer. An equal generation is the same
/// design's masts again, so it is replaced.
const fn cache_accepts(stored: Option<u64>, generation: u64) -> bool {
    match stored {
        None => true,
        Some(stored) => stored <= generation,
    }
}

/// Overwrites `state` with `value` (poison-tolerant). Used per per-frame table by
/// [`SlintSolidSink::apply`], to keep it under the function-length lint.
fn store_value<T>(state: &Mutex<T>, value: T) {
    *state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
}

/// Makes `diagram` the one on screen (`None`: a frame without a diagram) and hands the frame
/// it replaces back to the RENDER worker (`SolidPreviewState::hand_back_diagram`), so the next
/// diagram is drawn into its buffers.
pub(super) fn show_diagram(sink: &SlintSolidSink, diagram: Option<ShownDiagram>) {
    let replaced = std::mem::replace(
        &mut *sink
            .diagram
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        diagram,
    );
    let preview_state = sink
        .preview_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .upgrade();
    if let (Some(replaced), Some(preview_state)) = (replaced, preview_state) {
        preview_state.hand_back_diagram(replaced.frame);
    }
}

/// Hands the pick buffer a new frame replaced on screen back to the RENDER worker
/// (`SolidPreviewState::hand_back_pick`), so the next Solid frame fills its allocation.
fn hand_back_pick(sink: &SlintSolidSink, replaced: Option<PickBuffer>) {
    let preview_state = sink
        .preview_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .upgrade();
    if let (Some(replaced), Some(preview_state)) = (replaced, preview_state) {
        preview_state.hand_back_pick(replaced);
    }
}

/// Shows the panel a committed frame brought, made from its own `masts`.
///
/// The panel of a design with concave tools comes without findings: the check builds a solid
/// (check 6), and the frame does not wait for it. Its rows get the findings once [`LateRows`]
/// says they are due. Split out of [`SlintSolidSink::apply`] to keep it under the
/// function-length lint.
///
/// [`LateRows`] hears about the frame only if it pushed rows (see
/// [`late_rows::land_committed_frame`]).
fn push_committed_rows(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    generation: u64,
    masts: &[SolvedTier],
    panel: Option<Box<SolvedPanel>>,
) {
    let carried = panel.as_ref().is_some_and(|panel| panel.findings.is_some());
    let due = late_rows::land_committed_frame(&LATE_ROWS, generation, carried, || {
        let panel = panel.map(|panel| *panel);
        editor::apply_matching_preview_frame(ui, render_ctx, generation, masts, panel)
    });
    push_due_findings(ui, render_ctx, due, FINDINGS_RETRIES);
}

/// Records which flat tiers the committed frame just stored contains (the Cut slider's cut),
/// for the facet maps the tier-selection outlines are built from. A provisional frame
/// describes a design the editor does not have, so it records no cut.
///
/// The facet `numbering` of the frame is recorded for every frame on screen, a provisional
/// one too: the ids the highlights are read from are the ids of the stone drawn, and each
/// overlay carries this stamp.
fn note_drawn_cut(
    committed: bool,
    geometry: Option<&FrameGeometry>,
    numbering: u64,
    held_over: bool,
) {
    facet_selection::note_drawn_numbering(numbering);
    // A held-over frame is not a stone the design has: read from the frame on screen. The
    // raster size picking maps a pointer onto is the stored geometry's own
    // (`SolidPreviewState::drawn_frame_size`).
    facet_selection::note_drawn_held_over(held_over);
    if committed {
        facet_selection::note_drawn_tiers(geometry.and_then(|shown| shown.visible_tiers.clone()));
    }
}

/// Files what the frame just stored says about the stone on screen: its cut and facet
/// numbering ([`note_drawn_cut`]), its mesh geometry (see `SlintSolidSink::geometry`) and its
/// bounding radius.
fn store_drawn_frame(
    sink: &SlintSolidSink,
    committed: bool,
    numbering: u64,
    (geometry, bounding_radius): (Option<FrameGeometry>, f64),
    held_over: bool,
) {
    note_drawn_cut(committed, geometry.as_ref(), numbering, held_over);
    store_value(&sink.geometry, geometry);
    store_value(&sink.mesh_bounding_radius, bounding_radius);
}


/// How long findings that met a held editor state wait before the next try.
const FINDINGS_RETRY_INTERVAL: Duration = Duration::from_millis(100);

/// How many times findings that met a held editor state are tried again: three seconds in
/// all. A state that is still held after that belongs to a writer that keeps the event loop
/// busy for longer; the rows then get the findings with the next frame of their generation
/// ([`late_rows::land_committed_frame`] hands the kept copy out again).
const FINDINGS_RETRIES: u8 = 30;

/// Pushes the rows the findings of a late-arriving plan belong to, when they are due (see
/// [`LateRows`]). `due` is what the state machine returned for the frame or the findings
/// just handled. Split out of [`PreviewSink::apply`] and [`PreviewSink::apply_findings`] to
/// keep them short.
///
/// A push that finds the editor state held by a callback (one that pumps the event loop) did
/// not show anything: the findings go back to [`LateRows`] as still owed, and are tried again
/// on a timer, `retries_left` more times. They are never marked as shown on a refusal.
fn push_due_findings(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    due: Option<Arc<LateFindings>>,
    retries_left: u8,
) {
    let Some(late) = due else {
        return;
    };
    let outcome = editor::apply_late_findings(
        ui,
        render_ctx,
        late.generation,
        &late.design,
        &late.masts,
        &late.warnings,
    );
    if outcome != editor::LatePush::Held {
        return;
    }
    LATE_ROWS.with_mut(|rows| rows.put_back(&late));
    let Some(next) = cut_slider::retries_after_busy(retries_left) else {
        return;
    };
    let ui_weak = ui.as_weak();
    let render_ctx = Arc::clone(render_ctx);
    slint::Timer::single_shot(FINDINGS_RETRY_INTERVAL, move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let due = LATE_ROWS.with_mut(LateRows::owed);
        push_due_findings(&ui, &render_ctx, due, next);
    });
}

/// Hands the optical overlay the facet names of a committed frame, if it made any.
fn publish_optical_labels(
    render_ctx: &Arc<Mutex<RenderContext>>,
    generation: u64,
    labels: Option<Arc<Vec<String>>>,
) {
    if let Some(labels) = labels {
        crate::bridge::optical_overlay::facet_labels(
            &mut RenderContext::lock(render_ctx),
            generation,
            labels,
        );
    }
}

/// Shows the Solid raster of a frame. A frame without one (the Diagram view) keeps the stored
/// image and says that it is not current.
pub(super) fn show_solid_image(
    model: &SolidPreviewModel<'_>,
    image: Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
) {
    if let Some(image) = image {
        model.set_image(crate::bridge::pixel_buffer::rgba_image(image));
        model.set_image_current(true);
    } else {
        model.set_image_current(false);
    }
}

/// Shows the frame's optional edges image and Diagram-mode image. A frame without edges
/// hides the edges layer; a frame without a Diagram image keeps the previous one (its
/// `has_diagram` flag says whether it is shown).
fn show_edges_and_diagram(
    ui: &MainWindow,
    edges_image: Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
    diagram_image: Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
    has_diagram: bool,
) {
    let model = ui.global::<SolidPreviewModel>();
    if let Some(edges_image) = edges_image {
        model.set_edges_image(crate::bridge::pixel_buffer::rgba_image(edges_image));
        model.set_has_solid_edges(true);
    } else {
        model.set_has_solid_edges(false);
    }
    if let Some(diagram_image) = diagram_image {
        model.set_diagram_image(crate::bridge::pixel_buffer::rgba_image(diagram_image));
    }
    model.set_has_diagram(has_diagram);
}

/// Swaps the frame's pick buffer onto the screen and hands the one it replaced back to the
/// RENDER worker. Split out of [`SlintSolidSink::apply`] to keep it short.
fn swap_pick(sink: &SlintSolidSink, pick: PickBuffer) {
    let replaced_pick = sink
        .pick
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(pick);
    hand_back_pick(sink, replaced_pick);
}

/// Delivers what remains current at the moment the frame reaches the window.
fn land_preview_frame(ui: &MainWindow, sink: &SlintSolidSink, frame: PreviewFrame) -> bool {
    let generation = frame.generation;
    let live = editor::generation_now(generation);
    let cached_generation = solved_watermark(sink);
    let arrival = frame_landing(
        &sink.preview_state,
        cached_generation,
        (frame.planned, generation, frame.token),
    );
    #[cfg(feature = "ui-harness")]
    crate::harness_support::record_frame(
        crate::harness_support::FrameFacts {
            generation,
            // A preview's plan carries no generation of the design, so it must not be waited
            // for as one.
            planned: frame.planned && !matches!(frame.token.subject, PictureSubject::Preview { .. }),
            has_masts: frame.solved.is_some(),
            hover_len: frame.hover_text.len(),
            plane_count: frame.planes.len(),
            has_diagram: frame.diagram.is_some(),
        },
        arrival != Landing::Show,
    );
    if arrival == Landing::Drop {
        return false;
    }
    let design = frame.token.subject == PictureSubject::Design;
    let committed = design && editor::frame_updates_mast_cache(generation);
    let superseded = frame_is_superseded(frame.planned, live, cached_generation);
    if arrival == Landing::File {
        if plan_is_filed(false, superseded, committed) {
            let stone = StonePublish::new(
                &frame.planes, frame.tracer_planes.as_ref(), &frame.tools, &frame.placements,
                frame.preform_planes,
            );
            file(
                ui, sink, generation, (frame.solved, frame.panel, &frame.planes), &stone,
            );
        }
        return false;
    }
    show_preview_frame(ui, sink, frame, (design, committed, superseded, live));
    true
}

/// Keeps the image, its pick data, and its displayed facet tables in the same window update.
fn show_preview_frame(
    ui: &MainWindow,
    sink: &SlintSolidSink,
    frame: PreviewFrame,
    (design, committed, superseded, live): (bool, bool, bool, u64),
) {
    let has_diagram = frame.diagram.is_some();
    let subject = frame.token.subject;
    let stone = StonePublish::new(
        &frame.planes,
        frame.tracer_planes.as_ref(),
        &frame.tools,
        &frame.placements,
        frame.preform_planes,
    );
    #[cfg(feature = "ui-harness")]
    let picture = frame
        .geometry
        .as_ref()
        .map(|geometry| (geometry.camera, geometry.size));
    swap_pick(sink, frame.pick);
    facet_selection::note_drawn_preview(matches!(subject, PictureSubject::Preview { .. }));
    store_drawn_frame(
        sink,
        committed,
        frame.numbering,
        (frame.geometry, frame.mesh_bounding_radius),
        frame.freshness.held_over,
    );
    if design {
        file_frame_masts(
            ui,
            sink,
            (committed, frame_files_masts(frame.planned, superseded), frame.generation),
            (frame.solved, frame.panel, &frame.planes),
        );
    }
    // The owners of a preview are empty: no click selects a tier on it.
    let owners = owners_to_keep(subject, frame.facet_owners);
    let hover_text = frame.hover_text;
    let diagram = frame.diagram.map(|diagram| ShownDiagram {
        frame: diagram,
        hover_text: Arc::clone(&hover_text),
        owners: Arc::clone(&owners),
    });
    show_diagram(sink, diagram);
    let optical_labels = store_tables(sink, committed, (hover_text, owners));
    let trace_matches = sync_planes_and_check_trace_match(
        &stone,
        &sink.render_ctx,
        if committed { live } else { 0 },
    );
    publish_optical_labels(&sink.render_ctx, live, optical_labels);
    let model = ui.global::<SolidPreviewModel>();
    model.set_trace_matches_solid(trace_matches);
    model.set_shows_provisional(shows_provisional(
        editor::frame_updates_mast_cache(frame.generation),
        matches!(subject, PictureSubject::Preview { .. }),
    ));
    #[cfg(feature = "ui-harness")]
    let image_delivered = frame.has_solid && frame.image.is_some();
    show_solid_image(&model, frame.image);
    #[cfg(feature = "ui-harness")]
    if image_delivered {
        crate::harness_support::note_solid_image(frame.generation, frame.raster_request, picture);
    }
    model.set_has_solid(frame.has_solid);
    model.set_picture_outdated(frame.freshness.outdated);
    let status = refused_planes_status(frame.tracer_planes.is_none(), frame.status);
    let frame_closed = frame.has_solid && status.is_empty();
    model.set_status(status.into());
    show_edges_and_diagram(ui, frame.edges_image, frame.diagram_image, has_diagram);
    // Every landing counts, with or without a new picture: the readout under a resting
    // pointer is asked again.
    model.set_frame_serial(model.get_frame_serial().wrapping_add(1));
    editor::on_solid_frame_landed(ui, frame.generation, frame.planned);
    heal_missing_diagram(ui, sink, has_diagram, frame_closed);
}

/// Whether the solid picture holds a facet that is not kept yet: a frame of the Slice tool
/// (not `committed`). A preview is no Slice.
const fn shows_provisional(committed: bool, preview: bool) -> bool {
    !committed && !preview
}

impl PreviewSink for SlintSolidSink {
    fn refused(&self, sentence: String) {
        let _ = self
            .ui
            .upgrade_in_event_loop(move |ui| show_toast(&ui, &sentence, MessageKind::Error));
    }

    fn failed(&self, failure: PictureFailure) {
        let preview_state = Arc::clone(&self.preview_state);
        #[cfg(feature = "ui-harness")]
        let landing = crate::harness_support::view_work::ViewWork::landing();
        let _ = self.ui.upgrade_in_event_loop(move |ui| {
            #[cfg(feature = "ui-harness")]
            let _landing = landing;
            let state = preview_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .upgrade();
            if let Some(state) = state {
                land_failure(&ui, &state, failure);
            }
        });
    }

    fn file_plan(&self, plan: FiledPlan) {
        let sink = self.clone();
        #[cfg(feature = "ui-harness")]
        let landing = crate::harness_support::view_work::ViewWork::landing();
        let _ = self.ui.upgrade_in_event_loop(move |ui| {
            #[cfg(feature = "ui-harness")]
            let _landing = landing;
            let FiledPlan { generation, token, stone, solved, panel, tracer_planes } = plan;
            let superseded = frame_is_superseded(
                true,
                editor::generation_now(generation),
                solved_watermark(&sink),
            );
            let replaced = sink.preview_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .upgrade()
                .is_none_or(|state| {
                    state.verdict_of(token) == Verdict::Drop
                        || state.frame_is_behind_floor(true, generation)
                });
            let committed = token.subject == PictureSubject::Design
                && editor::frame_updates_mast_cache(generation);
            if plan_is_filed(replaced, superseded, committed) {
                let planes = stone.halfspaces();
                let publish = StonePublish::new(
                    &planes,
                    tracer_planes.as_ref(),
                    &stone.tools,
                    &stone.placements,
                    stone.preform_plane_count,
                );
                file(&ui, &sink, generation, (solved, panel, &planes), &publish);
            }
        });
    }

    /// # Atomicity guarantee
    ///
    /// The frame's pick, solved and Diagram tables and its displayed image are swapped
    /// together, in one `upgrade_in_event_loop` closure on the UI thread. A click on the
    /// image still on screen must resolve against that image's own pick buffer, never a
    /// newer one stored early on the worker thread.
    fn apply(&self, frame: PreviewFrame) {
        let sink = self.clone();
        #[cfg(feature = "ui-harness")]
        let landing = crate::harness_support::view_work::ViewWork::landing();
        let _ = self.ui.upgrade_in_event_loop(move |ui| {
            #[cfg(feature = "ui-harness")]
            let _landing = landing;
            let presentation = frame.presentation.clone();
            let shown = land_preview_frame(&ui, &sink, frame);
            if let Some(presentation) = presentation {
                presentation.finish(shown);
            }
        });
    }

    fn confirms_presentation(&self) -> bool {
        true
    }

    /// Hands late manufacturability findings to [`LateRows`] on the window thread.
    /// The findings are kept for further frames of the same generation.
    fn apply_findings(&self, findings: LateFindings) {
        let render_ctx = Arc::clone(&self.render_ctx);
        let preview_state = Arc::clone(&self.preview_state);
        #[cfg(feature = "ui-harness")]
        let landing = crate::harness_support::view_work::ViewWork::landing();
        let _ = self.ui.upgrade_in_event_loop(move |ui| {
            #[cfg(feature = "ui-harness")]
            let _landing = landing;
            // Findings of a plan of a design replaced since describe a stone that is
            // gone: they must neither be kept for its generation nor reach the rows.
            if findings_are_stale(&preview_state, findings.generation) {
                return;
            }
            let due = LATE_ROWS.with_mut(|rows| rows.findings_arrived(findings));
            push_due_findings(&ui, &render_ctx, due, FINDINGS_RETRIES);
        });
    }
}

#[cfg(test)]
mod tests;
