//! The one owner of what a preview puts on the stone.
//!
//! A preview is a candidate design drawn in place of the open one. [`show`] solves it on a
//! worker of its own, [`draw`] plans it like a design, so the Diagram carries the candidate's
//! own labels, wheel and hover texts, and the picture keeps it through camera moves, clicks and
//! the Cut slider. It ends on [`end`], on an edit of the design, on another preview, a slice,
//! a library row or job view and on a failed solve. Every change is told to the panels
//! ([`announce`]), which ask [`status_of`] or [`current`] and keep no mark of their own.
//!
//! The traced views show the open design: there is no preview to draw in them, and the preview
//! is back with the Solid view or the Diagram. The state lives on the window thread. No borrow
//! of it is held across a replan, a toast or a Slint setter.

mod draw;

use crate::{
    MainWindow, SolidPreviewModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::{
            manipulate,
            solve_service::{
                SolveHandle, SolveKind, SolveOutcome, SolveRequest, SolveResult, SolveService,
            },
            state::EditorState,
            view::{self, SolidLastSolved, planned_frame_size},
        },
        messages::MessageKind,
        render::{camera_lighting::view_mode_index, pose_camera::solid_camera},
        show_toast,
        solid_preview::{
            cut_slider,
            preview_state::{PictureSubject, SolidPreviewState, StoneRedraw},
        },
        view_modes::EditViewMode,
    },
};
use draw::{PlanInputs, PlannedLook, Planner};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    DesignWatch, HistoryDesignId,
    edit_intent::DRAIN_INTERVAL,
    stone_preview::{PreviewOwner, PreviewSlot, PreviewStage},
    trials::EDITOR_BUSY_TEXT,
};
use pleochroma_solid::preview::{GearWheel, StoneGeometryBuf};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// The candidate a caller wants on the stone.
pub(in crate::gui::editor) struct PreviewRequest {
    /// Who asked; a preview of one owner is ended only by that owner or by the picture.
    pub(in crate::gui::editor) owner: PreviewOwner,
    /// The candidate design.
    pub(in crate::gui::editor) design: Design,
    /// Whether the cutter pressed for it: then a traced view switches to the Solid view.
    pub(in crate::gui::editor) reveal: bool,
}

/// What an owner's preview shows now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewStatus {
    /// The owner has no preview.
    Off,
    /// The candidate is being solved.
    Solving,
    /// The candidate is on the stone.
    Shown,
    /// The candidate is ready, but the view is traced and shows the open design.
    OtherView,
}

/// The handles of the window the service works for.
#[derive(Clone)]
struct Handles {
    ui: slint::Weak<MainWindow>,
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
    watch: DesignWatch,
}

/// A solved candidate.
struct PreviewStone {
    design: Arc<Design>,
    masts: Vec<SolvedTier>,
    /// The geometry at the Cut slider's position it was built for, built once per position.
    cut: RefCell<(Option<usize>, Arc<StoneGeometryBuf>)>,
}

/// The window's preview. Dropping it cancels the running solve.
#[derive(Default)]
struct Service {
    handles: Option<Handles>,
    solver: Option<SolveService>,
    running: Option<SolveHandle>,
    planner: Option<Planner>,
    slot: PreviewSlot<PreviewStone>,
    /// The candidate of the ticket still being solved.
    solving: Option<(u64, Arc<Design>)>,
    /// The look the last plan was asked for.
    planned: Option<PlannedLook>,
}

impl Service {
    const fn is_wired(&self) -> bool {
        self.handles.is_some()
    }

    /// Stops the solve of a preview that has ended.
    fn cancel(&mut self) {
        if let Some(handle) = self.running.take() {
            handle.cancel();
        }
        self.solving = None;
    }

    /// Ends whatever preview holds the slot.
    fn drop_preview(&mut self) -> bool {
        let ended = self.slot.end_any().is_some();
        if ended {
            self.cancel();
        }
        ended
    }
}

crate::gui::window_local::window_local! {
    static SERVICE: Service, holds: Service::is_wired;
}

fn handles() -> Option<Handles> {
    SERVICE.peek(|service| service.handles.clone())
}

fn view_mode_of(ui: &MainWindow) -> u8 {
    view_mode_index(ui.global::<SolidPreviewModel>().get_view_mode())
}

/// Whether the view of `view_mode` is drawn from planes, and so can show a preview.
const fn draws_previews(view_mode: u8) -> bool {
    !EditViewMode::from_raw(view_mode as i32).is_traced()
}

/// What the holder of the slot means for the owner `asked` in the view `view_mode`.
fn status(
    holder: Option<(&PreviewOwner, PreviewStage)>,
    asked: &PreviewOwner,
    view_mode: u8,
) -> PreviewStatus {
    match holder {
        Some((owner, stage)) if owner == asked => match stage {
            PreviewStage::Solving => PreviewStatus::Solving,
            PreviewStage::Ready if draws_previews(view_mode) => PreviewStatus::Shown,
            PreviewStage::Ready => PreviewStatus::OtherView,
        },
        _ => PreviewStatus::Off,
    }
}

/// Whether a request switches the view to the Solid view.
const fn switches_to_solid(reveal: bool, view_mode: u8) -> bool {
    reveal && !draws_previews(view_mode)
}

/// Whether a preview first has to give the picture back to the open design.
pub(in crate::gui::editor) const fn gives_the_picture_back(owner: PlanesOwner) -> bool {
    matches!(
        owner,
        PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. }
    )
}

/// Whether the stone on the picture stays the preview's when the design is drawn again.
const fn stone_is_kept(has_stone: bool, view_mode: u8) -> bool {
    has_stone && draws_previews(view_mode)
}

/// Gives the service the handles of the window. Called once per window, before the panels.
pub(in crate::gui::editor) fn setup_stone_preview(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let handles = Handles {
        ui: ui.as_weak(),
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
        watch: state.borrow().design_watch(),
    };
    SERVICE.set(Service {
        handles: Some(handles),
        ..Service::default()
    });
}

/// Puts `request` on the stone. `false` when nothing was started; the reason was then told.
pub(in crate::gui::editor) fn show(ui: &MainWindow, request: PreviewRequest) -> bool {
    let Some(handles) = handles() else {
        return false;
    };
    let owner_of_planes = RenderContext::lock(&handles.render_ctx).planes_owner;
    if gives_the_picture_back(owner_of_planes) {
        let Ok(state) = handles.state.try_borrow() else {
            show_toast(ui, EDITOR_BUSY_TEXT, MessageKind::Info);
            return false;
        };
        view::reclaim_viewport_for_editor(ui, &handles.render_ctx, &state);
    }
    // The slice would stay drawn under the preview.
    manipulate::drop_provisional_for_preview(ui);
    let PreviewRequest {
        owner,
        design,
        reveal,
    } = request;
    let base = handles.watch.now();
    if let Err(error) = SERVICE.with_mut(|service| begin(ui, service, owner, base, design)) {
        restore_design(cut_slider::REPLAN_RETRIES);
        announce(ui);
        let what = "The preview of the candidate could not be drawn";
        let sentence = crate::gui::thread_start::refusal_sentence(what, &error);
        show_toast(ui, &sentence, MessageKind::Error);
        return false;
    }
    if switches_to_solid(reveal, view_mode_of(ui)) {
        crate::gui::commands::set_solid_view_mode(ui, EditViewMode::Solid.raw());
    }
    announce(ui);
    true
}

/// Takes the slot for `owner` and queues the solve of `design`. A refused worker leaves no
/// preview.
fn begin(
    ui: &MainWindow,
    service: &mut Service,
    owner: PreviewOwner,
    base: HistoryDesignId,
    design: Design,
) -> std::io::Result<()> {
    service.cancel();
    let ticket = service.slot.begin(owner, base);
    let design = Arc::new(design);
    let solver = service
        .solver
        .get_or_insert_with(|| SolveService::new(ui.as_weak(), |_ui, _progress| {}, apply_answer));
    let submitted = solver.submit(SolveRequest {
        design: Arc::clone(&design),
        generation: ticket,
        kind: SolveKind::GhostPreview,
    });
    match submitted {
        Ok(handle) => {
            service.running = Some(handle);
            service.solving = Some((ticket, design));
            Ok(())
        }
        Err(error) => {
            service.drop_preview();
            Err(error)
        }
    }
}

/// The solve worker's answer, on the window thread.
fn apply_answer(ui: &MainWindow, result: SolveResult) {
    let ticket = result.generation;
    match result.outcome {
        SolveOutcome::Solved(Ok(masts)) => land(ui, ticket, masts),
        SolveOutcome::Solved(Err(error)) => failed(ui, ticket, &error.to_string()),
        SolveOutcome::Panicked(text) => failed(ui, ticket, &text),
        SolveOutcome::Verified(_) | SolveOutcome::Displaced => {}
    }
}

/// The Cut slider's position the picture shows `design` at. The Diagram always shows the
/// finished stone.
fn shown_steps(ui: &MainWindow, design: &Design, view_mode: u8) -> Option<usize> {
    if EditViewMode::from_raw(i32::from(view_mode)) == EditViewMode::Diagram {
        None
    } else {
        cut_slider::current_steps(ui, design)
    }
}

/// The candidate of `ticket` is solved: it takes the stone.
fn land(ui: &MainWindow, ticket: u64, masts: Vec<SolvedTier>) {
    let design = SERVICE.peek(|service| {
        service
            .solving
            .as_ref()
            .filter(|(solving, _)| *solving == ticket)
            .map(|(_, design)| Arc::clone(design))
    });
    let Some(design) = design else {
        return;
    };
    let steps = shown_steps(ui, &design, view_mode_of(ui));
    let geometry = Arc::new(cut_slider::cut_geometry(&design, Some(&masts), steps));
    let stone = PreviewStone {
        design,
        masts,
        cut: RefCell::new((steps, geometry)),
    };
    let landed = SERVICE.with_mut(|service| {
        let landed = service.slot.land(ticket, stone);
        if landed {
            service.solving = None;
        }
        landed
    });
    if landed {
        redraw(ui);
        announce(ui);
    }
}

/// The candidate of `ticket` cannot be shown: the design comes back and the reason is told.
fn failed(ui: &MainWindow, ticket: u64, reason: &str) {
    let failure = SERVICE.with_mut(|service| {
        let failure = service.slot.fail(ticket, reason);
        if failure.is_some() {
            service.cancel();
        }
        failure
    });
    let Some((_, text)) = failure else {
        return;
    };
    restore_design(cut_slider::REPLAN_RETRIES);
    announce(ui);
    if let Some(text) = text {
        show_toast(ui, &text, MessageKind::Error);
    }
}

/// Draws the open design again; a held editor state is tried again a few ticks later.
fn restore_design(retries_left: u8) {
    let Some(handles) = handles() else {
        return;
    };
    let Some(ui) = handles.ui.upgrade() else {
        return;
    };
    let Ok(state) = handles.state.try_borrow() else {
        if let Some(next) = cut_slider::retries_after_busy(retries_left) {
            slint::Timer::single_shot(DRAIN_INTERVAL, move || restore_design(next));
        }
        return;
    };
    view::submit_preview_replan(
        &ui,
        &handles.render_ctx,
        &handles.preview_state,
        &handles.solid_last_solved,
        &state,
        BTreeSet::new(),
        false,
    );
}

/// Ends `owner`'s preview and draws the design again. Another owner's preview stays.
pub(in crate::gui::editor) fn end(ui: &MainWindow, owner: &PreviewOwner) {
    let ended = SERVICE.with_mut(|service| {
        let ended = service.slot.end(owner);
        if ended {
            service.cancel();
        }
        ended
    });
    if ended {
        restore_design(cut_slider::REPLAN_RETRIES);
        announce(ui);
    }
}

/// Ends any preview without drawing: the caller draws its own picture next.
fn drop_without_redraw(ui: &MainWindow) {
    if !SERVICE.peek(Service::is_wired) {
        return;
    }
    if SERVICE.with_mut(Service::drop_preview) {
        announce(ui);
    }
}

/// A slice is starting; its replan follows.
pub(in crate::gui::editor) fn end_for_slice(ui: &MainWindow) {
    drop_without_redraw(ui);
}

/// A library row or a job view has taken the picture.
pub(in crate::gui::editor) fn viewport_taken(ui: &MainWindow) {
    drop_without_redraw(ui);
}

/// The design is `design` now: a preview of another one ends.
pub(in crate::gui::editor) fn design_moved(ui: &MainWindow, design: &HistoryDesignId) {
    if !SERVICE.peek(Service::is_wired) {
        return;
    }
    let ended = SERVICE.with_mut(|service| {
        // The design may have moved on again since `design` was announced, and a preview may
        // have been asked for over the newer one.
        let now = service
            .handles
            .as_ref()
            .map_or_else(|| design.clone(), |handles| handles.watch.now());
        let ended = service.slot.end_if_moved(&now).is_some();
        if ended {
            service.cancel();
        }
        ended
    });
    if ended {
        restore_design(cut_slider::REPLAN_RETRIES);
        announce(ui);
    }
}

/// Whether the stone on the picture is a preview's, which a redraw of the design must leave
/// there. A preview of a design that has moved on ends here.
pub(in crate::gui::editor) fn keeps_the_stone(ui: &MainWindow) -> bool {
    if !SERVICE.peek(Service::is_wired) {
        return false;
    }
    let view_mode = view_mode_of(ui);
    let (moved, kept) = SERVICE.with_mut(|service| {
        let Some(now) = service.handles.as_ref().map(|handles| handles.watch.now()) else {
            return (false, false);
        };
        let moved = service.slot.end_if_moved(&now).is_some();
        if moved {
            service.cancel();
        }
        (
            moved,
            stone_is_kept(service.slot.stone().is_some(), view_mode),
        )
    });
    if moved {
        announce(ui);
    }
    kept
}

/// The preview `owner`'s status.
#[must_use]
pub(in crate::gui::editor) fn status_of(ui: &MainWindow, owner: &PreviewOwner) -> PreviewStatus {
    let view_mode = view_mode_of(ui);
    SERVICE.peek(|service| status(service.slot.holder(), owner, view_mode))
}

/// Who holds the stone, and how far its preview is.
#[must_use]
pub(in crate::gui::editor) fn current(ui: &MainWindow) -> Option<(PreviewOwner, PreviewStatus)> {
    let view_mode = view_mode_of(ui);
    SERVICE.peek(|service| {
        service.slot.holder().map(|(owner, stage)| {
            (
                owner.clone(),
                status(Some((owner, stage)), owner, view_mode),
            )
        })
    })
}

/// Draws the preview again at the window's view, locking the render context once.
pub(in crate::gui::editor) fn redraw(ui: &MainWindow) {
    let Some(handles) = handles() else {
        return;
    };
    let view_mode = view_mode_of(ui);
    let ctx = RenderContext::lock(&handles.render_ctx);
    let size = planned_frame_size(ui, view_mode, (ctx.width, ctx.height));
    let _ = preview_redraw(ui, &ctx, size, view_mode);
    drop(ctx);
}

/// Draws the preview's stone with the camera of `ctx`, planning it first when the picture has
/// no tables for this look. `false` (nothing done) in a traced view and without a stone.
/// The caller holds the context lock, which must not be taken again here.
pub(in crate::gui) fn preview_redraw(
    ui: &MainWindow,
    ctx: &RenderContext,
    size: (u32, u32),
    view_mode: u8,
) -> bool {
    if !draws_previews(view_mode) {
        return false;
    }
    // The ticket is the one the stone landed under, not the newest.
    let held = SERVICE.peek(|service| {
        let handles = service.handles.clone()?;
        let (ticket, stone) = service.slot.stone()?;
        Some((handles, ticket, Arc::clone(&stone.design)))
    });
    let Some((handles, ticket, design)) = held else {
        return false;
    };
    let model = ui.global::<SolidPreviewModel>();
    let look = PlannedLook {
        ticket,
        steps: shown_steps(ui, &design, view_mode),
        enlarged_panel: model.get_diagram_enlarged_panel(),
        tint_preform: model.get_tint_preform_planes(),
    };
    let on_picture = handles.preview_state.token().subject;
    let plan = SERVICE.with_mut(|service| {
        let plan = draw::needs_a_plan(service.planned, on_picture, look);
        if plan {
            service.planned = Some(look);
        }
        plan
    });
    if plan {
        let masts = SERVICE.peek(|service| {
            service
                .slot
                .stone()
                .map(|(_, stone)| stone.masts.clone())
        });
        if let Some(masts) = masts {
            draw::plan(
                ui,
                &handles.preview_state,
                ctx,
                PlanInputs {
                    design,
                    masts,
                    look,
                    size,
                    view_mode,
                },
            );
        }
    } else {
        redraw_stone(&handles.preview_state, ctx, (ticket, look.steps), size, view_mode);
    }
    true
}

/// The camera redraw of the stone the plan drew: the worker keeps the plan's tables.
fn redraw_stone(
    preview_state: &SolidPreviewState,
    ctx: &RenderContext,
    (ticket, steps): (u64, Option<usize>),
    size: (u32, u32),
    view_mode: u8,
) {
    let stone = SERVICE.peek(|service| {
        let (_, stone) = service.slot.stone()?;
        let mut cut = stone.cut.borrow_mut();
        if cut.0 != steps {
            let geometry = cut_slider::cut_geometry(&stone.design, Some(&stone.masts), steps);
            *cut = (steps, Arc::new(geometry));
        }
        let meta = &stone.design.meta;
        let wheel = GearWheel::whole(
            meta.gear_teeth_abs(),
            meta.gear_index_offset,
            meta.symmetry_order,
            meta.mirror,
        );
        Some((Arc::clone(&cut.1), wheel))
    });
    let Some((geometry, wheel)) = stone else {
        return;
    };
    preview_state.request_redraw(StoneRedraw {
        subject: PictureSubject::Preview { ticket },
        geometry: (*geometry).clone(),
        generation: 0,
        camera: solid_camera(ctx),
        size,
        view_mode,
        wheel: Some(wheel),
        echo: true,
    });
}

/// Tells the panels, in the next event-loop turn, that the preview changed.
pub(in crate::gui) fn announce(ui: &MainWindow) {
    // Refused only when the event loop has ended: nobody is left to tell.
    let _ = ui.as_weak().upgrade_in_event_loop(|ui| {
        crate::gui::editor::trials::preview_changed(&ui);
        crate::gui::editor::explore::preview_changed(&ui);
        crate::gui::editor::optimize_panel::preview_changed(&ui);
        crate::gui::editor::callbacks::tier_builder_preview_changed(&ui);
    });
}

/// Who holds the stone, in words, and the preview's status; for the UI harness.
#[cfg(feature = "ui-harness")]
pub(in crate::gui) fn harness_stone_status(ui: &MainWindow) -> Option<(String, PreviewStatus)> {
    current(ui).map(|(owner, status)| {
        let name = match owner {
            PreviewOwner::Trial { number } => format!("Trial {number}"),
            PreviewOwner::Path { run, path } => format!("Path {run}-{}", path.0),
            PreviewOwner::OptimizeCandidate => "Optimize candidate".to_owned(),
            PreviewOwner::TierCommand => "Tier command".to_owned(),
        };
        (name, status)
    })
}

/// The plane counts of the solid frame on screen and of the stone the tracer draws; for the
/// UI harness.
#[cfg(feature = "ui-harness")]
pub(in crate::gui) fn harness_plane_counts() -> Option<(usize, usize)> {
    let handles = handles()?;
    let ctx = RenderContext::lock(&handles.render_ctx);
    Some((ctx.solid_plane_count()?, ctx.active_planes.len()))
}

#[cfg(test)]
mod tests;
