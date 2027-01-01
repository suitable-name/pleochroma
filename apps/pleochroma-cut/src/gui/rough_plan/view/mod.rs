//! The planner window's 3D view: the rough being modelled, or a selected result.
//!
//! The 3D view core — the scenes, picking, composition, the frame renderer, the camera and
//! click rules and the design meshes — is shared with the browser and lives in
//! `pleochroma_editor::rough_planner::view`; this module keeps the planner window's threads,
//! state and window glue.
//!
//! # Threads
//!
//! The UI thread keeps the camera, the drag and hover state and the current scene, and only
//! ever sends requests and applies answers:
//!
//! | Thread | Work | Answer taken |
//! |---|---|---|
//! | "rough-view" | draws frames | a frame newer than the one on screen |
//! | "rough-view-scene" | builds the scene of a layout and reads its designs | a scene of the wanted build newer than the one on screen |
//! | "rough-view-model" | builds the scene of the rough | the newest |
//! | "rough-view-scan" | builds the report of a scan that came with a saved plan | every one, kept for its scan |
//! | "rough-view-thumbnails" | draws the small pictures of the layouts | those of the newest batch |
//!
//! A frame brings its own pick buffer, so a click is looked up in the picture on screen.
//! The design meshes are read by the scene thread, the thumbnail thread and the hand-off to
//! the editor; the window never asks for a mesh.
//!
//! A picture is drawn again only when what it is drawn from changed (`pictures`); a lock or a
//! Reason draws nothing. While a stone is turned by hand, every scene newer than the one on
//! screen is shown, so the picture follows. A worker that panics on a request reports it, so
//! the UI stops waiting for the answer.
//!
//! # Drag rule
//!
//! While the pointer button is held, while wheel ticks keep coming and while the window is
//! being resized, frames are drawn at half size; the full size follows on release and after
//! 120 ms of wheel quiet (150 ms after the last resize).
//!
//! # State
//!
//! [`ViewState`] and the transitions that need no window (which result's scene is shown or
//! kept, which click is waiting out its double-click) live in `state`.

pub(super) use pleochroma_editor::rough_planner::view::{picking, renderer, scene};

mod axis_gizmo;
pub(super) mod axis_view;
mod design_info;
#[cfg(test)]
mod frame_tests;
mod frames;
mod interaction;
mod mesh_library;
mod pictures;
mod render;
mod scan;
mod scan_overlay;
mod state;
#[cfg(test)]
mod test_planner;
mod thumbnail_rows;
mod thumbnails;
mod tip;
mod workers;
mod zoning_view;
use crate::gui::messages::MessageKind;
use pleochroma_editor::rough_planner::view::camera::drag_scale;

#[cfg(feature = "ui-harness")]
pub(super) use self::frames::{frame_report, frame_unsettled};
#[cfg(feature = "ui-harness")]
pub(super) use self::{
    axis_gizmo::{handle_at, point_at},
    frames::camera,
};
use self::{
    axis_view::colour_job_for,
    frames::{frame_failed, frame_ready, request_render},
    mesh_library::MeshLibrary,
    pictures::Picture,
    state::{ModelStep, Runtime, SelectStep},
    thumbnail_rows::{start_thumbnails, thumbnail_ready, thumbnails_failed},
    thumbnails::ThumbnailWorker,
    workers::{BuildRequest, BuiltFit, ModelBuild},
};
#[cfg(test)]
pub(super) use self::design_info::DesignInfo;
pub(super) use self::{
    design_info::{DesignSource, design_source, release_meshes},
    scan::{scan_installed, scan_push, scan_read_started, scan_refused, unit_position},
    state::ViewState,
    zoning_view::{ColourJob, redraw},
};
use super::{
    axis,
    host::{Host, answer, on_host},
    session::Session,
    shape_worker,
};
use crate::{RoughPlanModel, gui::tutorial_events::raise_weak};
use pleochroma_cut_core::rough_plan::RoughModel;
use pleochroma_editor::{
    guide::viewing_events::{ROUGH_CUT_PLAN_OPENED, ROUGH_DESIGN_SELECTED, ROUGH_RESULT_SELECTED},
    rough_planner::{
        results::{design_click, local_design_ids, newly_selected_result, stone_draws},
        view::scene::{RoughMesh, Scene, SceneKind},
    },
};
use slint::{ComponentHandle, Image};
use std::{rc::Rc, sync::Arc, time::Duration};

/// How long the wheel must be still before the full-size frame is drawn.
const WHEEL_QUIET: Duration = Duration::from_millis(120);

/// How long the image area must keep its size before the full-size frame is drawn.
const RESIZE_QUIET: Duration = Duration::from_millis(150);

/// The longest edge of a frame in pixels, whatever the display scale.
const MAX_FRAME_EDGE: f32 = 1600.0;

/// The size in pixels of the next frame: the image area at the display scale, halved while the
/// view is being moved.
///
/// The longer side is at most [`MAX_FRAME_EDGE`]. `(0, 0)` until the area is laid out.
#[must_use]
fn frame_size(view_size: (f32, f32), scale_factor: f32, interactive: bool) -> (u32, u32) {
    let (width, height) = view_size;
    if !(width > 0.0 && height > 0.0) {
        return (0, 0);
    }
    let mut scale = scale_factor.max(0.5);
    let longest = width.max(height) * scale;
    if longest > MAX_FRAME_EDGE {
        scale *= MAX_FRAME_EDGE / longest;
    }
    scale *= drag_scale(interactive);
    (
        pleochroma::cast::f32_to_u32((width * scale).round().max(1.0)),
        pleochroma::cast::f32_to_u32((height * scale).round().max(1.0)),
    )
}

/// Registers the `view_*` and selection callbacks on the planner window and starts the
/// view's threads.
pub(super) fn setup_view_callbacks(host: &Rc<Host>) {
    let meshes = Arc::new(MeshLibrary::new(Arc::clone(&host.db)));
    // The hand-off of a stone to the editor reads the design meshes on its own thread
    // (`design_source`).
    design_info::register_meshes(&meshes);
    let window = host.window.as_weak();
    let runtime = Runtime {
        renderer: workers::spawn_render_worker(window.clone()),
        builder: workers::spawn_build_worker(window.clone(), Arc::clone(&meshes)),
        models: workers::spawn_model_worker(window.clone()),
        scans: workers::spawn_scan_worker(window.clone()),
        thumbnails: ThumbnailWorker::spawn(window, meshes),
    };
    host.session.borrow_mut().view.runtime = Some(runtime);
    interaction::register(host);
    let model = host.window.global::<RoughPlanModel>();
    // A tutorial step may wait for a result, a design row or a Cut Plan to be picked; only a
    // click reports it, not the results the planner selects for itself.
    model.on_select_result(|index| {
        on_host(|host| {
            if !super::settle::settle_or_answer(host) {
                return;
            }
            if select_result(host, index) {
                raise_weak(&host.main, ROUGH_RESULT_SELECTED);
            }
        });
    });
    model.on_select_group(|result, group| {
        on_host(|host| {
            if !super::settle::settle_or_answer(host) {
                return;
            }
            if select_group(host, result, group) {
                raise_weak(&host.main, ROUGH_DESIGN_SELECTED);
            }
        });
    });
    model.on_cut_plan_toggled(|index| {
        if index >= 0 {
            on_host(|host| raise_weak(&host.main, ROUGH_CUT_PLAN_OPENED));
        }
    });
}

/// Registers the scan card's callbacks (`finding_show`, `rescan_units`,
/// `dismiss_scan_refusal`). Called once, next to [`setup_view_callbacks`].
pub(super) fn wire_scan_and_view(host: &Rc<Host>) {
    scan::wire(host);
}

/// What a click on the view means changed (a pick or Face from View was switched, a plan
/// started): the place of the pointer is looked up again, so that no hint or mark of before stays.
pub(in crate::gui::rough_plan) fn click_meaning_changed(host: &Rc<Host>) {
    interaction::rehover(host);
}

/// Adopts the image area's current size (see [`interaction::sync_size`]): called when the
/// planner window is shown.
pub(super) fn sync_view_size(host: &Rc<Host>) {
    interaction::sync_size(host);
}

/// Makes `scene` the one shown and draws it; without a scene the image is emptied.
fn show_scene(host: &Rc<Host>, scene: Option<Arc<Scene>>) {
    let empty = scene.is_none();
    {
        let mut session = host.session.borrow_mut();
        let view = &mut session.view;
        view.put_on_screen(scene, None);
        if empty {
            view.generation += 1;
            view.applied = view.generation;
            view.shown = None;
        }
    }
    if empty {
        host.window
            .global::<RoughPlanModel>()
            .set_view_image(Image::default());
    } else {
        request_render(host);
    }
}

/// Mirrors whether a result scene is being built into the window (`view_busy`), which shows
/// it in the hint strip.
fn push_busy(host: &Rc<Host>) {
    let busy = host.session.borrow().view.busy();
    let model = host.window.global::<RoughPlanModel>();
    if model.get_view_busy() != busy {
        model.set_view_busy(busy);
    }
}

/// A finished fit scene of the list `epoch` arrives from the scene thread: shown when the view
/// still wants it ([`ViewState::finish_build`]). Where its designs sit is taken in either way.
fn scene_ready(host: &Rc<Host>, ticket: u64, epoch: u64, built: BuiltFit) {
    let (rows_changed, current) = {
        let mut session = host.session.borrow_mut();
        let rows_changed = session.view.take_placements(epoch, built.placements);
        let current = session
            .view
            .finish_build(ticket, built.scene, built.axes);
        (rows_changed, current)
    };
    if current {
        push_busy(host);
        // The result view starts with its scene, not while the model is still on screen.
        host.window.global::<RoughPlanModel>().set_view_mode(1);
        request_render(host);
    }
    if rows_changed {
        axis::push_stone_rows(host);
    }
}

/// The build of layout `result` failed: its designs that are not known yet count as unreadable.
/// Whether a row changed by it.
fn give_up_rows(session: &mut Session, result: Option<usize>) -> bool {
    let Some(layout) = result.and_then(|index| session.run.shown.layouts.get(index)) else {
        return false;
    };
    session.view.give_up_placements(layout)
}

/// A picture of the view that could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Undrawn {
    /// The scene of a layout could not be built.
    LayoutScene,
    /// The scene of the rough could not be built.
    RoughScene,
    /// A frame of a layout could not be drawn.
    LayoutFrame,
    /// A frame of the rough could not be drawn.
    RoughFrame,
}

impl Undrawn {
    /// What the planner says about it, with what the cutter can do.
    const fn sentence(self) -> &'static str {
        match self {
            Self::LayoutScene => "Could not draw this layout. Select it again to try again.",
            Self::RoughScene => "Could not draw the rough. Change one of its values to try again.",
            Self::LayoutFrame => "Could not draw this layout. Turn the view to try again.",
            Self::RoughFrame => "Could not draw the rough. Turn the view to try again.",
        }
    }

    /// What a frame of `scene` that could not be drawn was a picture of.
    pub(super) fn frame_of(scene: Option<&Scene>) -> Self {
        match scene.map(|scene| &scene.kind) {
            Some(SceneKind::Fit(_)) => Self::LayoutFrame,
            _ => Self::RoughFrame,
        }
    }
}

/// Says in the planner that a picture could not be made.
pub(super) fn tell_undrawn(host: &Host, what: Undrawn) {
    answer(host, what.sentence(), MessageKind::Error);
}

/// The drawing or the building of a result failed (a worker is gone).
///
/// The view stops waiting for it, forgets which result it was for, and says so. Selecting the
/// result again tries again.
fn draw_failed(host: &Rc<Host>) {
    let rows_changed = {
        let mut session = host.session.borrow_mut();
        let failed = session.view.fit_result;
        session.view.fail_build();
        give_up_rows(&mut session, failed)
    };
    push_busy(host);
    tell_undrawn(host, Undrawn::LayoutScene);
    if rows_changed {
        axis::push_stone_rows(host);
    }
}

/// The scene thread panicked on build `ticket`: fails the wait only when that build is still the
/// newest one; an older build's panic must not fail a newer build.
fn scene_failed(host: &Rc<Host>, ticket: u64) {
    let rows_changed = {
        let mut session = host.session.borrow_mut();
        // The failure clears the result it was for.
        let failed = session.view.fit_result;
        if !session.view.fail_build_of(ticket) {
            return;
        }
        give_up_rows(&mut session, failed)
    };
    push_busy(host);
    tell_undrawn(host, Undrawn::LayoutScene);
    if rows_changed {
        axis::push_stone_rows(host);
    }
}

/// The result index `index` names when it is one of `count` results.
#[must_use]
fn result_index(index: i32, count: usize) -> Option<usize> {
    usize::try_from(index).ok().filter(|&i| i < count)
}

/// The design group selected after result `result` is picked while `previous_result` was
/// selected: the group stays only within the same result.
#[must_use]
const fn group_after_select(previous_result: i32, result: i32, group: i32) -> i32 {
    if previous_result == result { group } else { -1 }
}

/// Whether the model differs from the one the results were planned for.
///
/// The Crystal Axis is not part of the shape: setting it leaves the results on screen (a
/// warning says the stones were planned with the axis they had). The inclusions of a block,
/// cylinder or pebble are part of the shape: adding or removing one leaves the results.
#[must_use]
fn edited_since_plan(planned: Option<&RoughModel>, model: &RoughModel) -> bool {
    planned.is_some_and(|planned| {
        planned.base != model.base
            || planned.cuts != model.cuts
            || planned.inclusions != model.inclusions
    })
}

/// Shows the model scene. A fit scene still being built is no longer wanted: its ticket is
/// retired so that it is dropped when it arrives.
fn show_model(host: &Rc<Host>) {
    let scene = host.session.borrow_mut().view.show_model();
    host.window.global::<RoughPlanModel>().set_view_mode(0);
    push_busy(host);
    show_scene(host, scene);
}

/// Starts building the fit scene of result `index`; the model view (and its mode) stays
/// until the scene is ready. A worker that is gone counts as a failed draw.
fn show_fit(host: &Rc<Host>, index: usize) {
    show_fit_with(host, index, true);
}

/// The stone of result `index` drawn exactly as its layout holds it: the one being turned by
/// hand when the scene is built for that turn (`posed` false); `usize::MAX` (no stone) when
/// none is, and `None` for a normal draw.
fn turning_stone(
    axis: &crate::gui::rough_plan::axis::AxisState,
    index: usize,
    posed: bool,
) -> Option<usize> {
    if posed {
        return None;
    }
    Some(
        axis.free
            .as_ref()
            .filter(|free| free.key.result as usize == index)
            .map_or(usize::MAX, |free| free.key.stone as usize),
    )
}

/// [`show_fit`], with the cutter's box poses applied to the stones or not (a stone being turned
/// by hand is drawn exactly as the layout holds it, the others as they are cut).
fn show_fit_with(host: &Rc<Host>, index: usize, posed: bool) {
    let submitted = {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let (Some(picture), Some(layout), Some(rough)) = (
            Picture::drawn(session, index, turning_stone(&session.axis, index, posed)),
            session.run.shown.layouts.get(index),
            session.view.rough_mesh.clone(),
        ) else {
            return;
        };
        let drawn = picture.layout().clone();
        // A stone turned by hand asks once for every move, and those builds do not retire each
        // other.
        let ticket = if posed {
            session.view.begin_build(index, picture)
        } else {
            session.view.begin_turn_build(index, picture)
        };
        let request = BuildRequest {
            ticket,
            plan: session.view.plan,
            layout: drawn,
            rough,
            titles: session.run.shown.titles.clone(),
            mesh_ids: stone_draws(layout, &session.run.shown.statuses),
            colour: colour_job_for(&session.run.shown),
        };
        session
            .view
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.builder.submit(request).is_ok())
    };
    push_busy(host);
    if !submitted {
        draw_failed(host);
    }
}

/// A result is selected in the window: its scene is shown (built, or kept from before).
///
/// Its highlight is cleared unless it was the selected one already. A negative index is the
/// "Rough" side of the view switch: no result is selected and the model is shown. Returns
/// whether a result was newly selected.
fn select_result(host: &Rc<Host>, index: i32) -> bool {
    if index < 0 {
        deselect_result(host);
        return false;
    }
    let count = host.session.borrow().run.shown.layouts.len();
    let Some(result) = result_index(index, count) else {
        return false;
    };
    let model = host.window.global::<RoughPlanModel>();
    let newly = newly_selected_result(count, model.get_selected_result(), index);
    model.set_selected_group(group_after_select(
        model.get_selected_result(),
        index,
        model.get_selected_group(),
    ));
    model.set_selected_result(index);
    if let Some(step) = select_step(host, result) {
        take_step(host, result, step);
    }
    axis::sync(host);
    newly
}

/// What the selection of layout `result`, as it is drawn now, asks of the view; `None` when
/// there is no such layout.
fn select_step(host: &Rc<Host>, result: usize) -> Option<SelectStep> {
    let mut guard = host.session.borrow_mut();
    let session = &mut *guard;
    let picture = Picture::of(session, result)?;
    Some(session.view.select(result, &picture))
}

/// Does what [`select_step`] asked for.
fn take_step(host: &Rc<Host>, result: usize, step: SelectStep) {
    match step {
        SelectStep::Idle => {}
        SelectStep::Redraw | SelectStep::ShowKept => {
            push_busy(host);
            host.window.global::<RoughPlanModel>().set_view_mode(1);
            request_render(host);
        }
        SelectStep::Build => show_fit(host, result),
    }
}

/// Draws the selected layout and the thumbnails again where what they are drawn from changed.
pub(in crate::gui::rough_plan) fn redraw_changed(host: &Rc<Host>) {
    let count = host.session.borrow().run.shown.layouts.len();
    let selected = result_index(
        host.window.global::<RoughPlanModel>().get_selected_result(),
        count,
    );
    if let Some(index) = selected
        && let Some(step) = select_step(host, index)
        && step != SelectStep::Redraw
    {
        take_step(host, index, step);
    }
    start_thumbnails(host);
}

/// No result is selected any more: the model is shown.
fn deselect_result(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.set_selected_result(-1);
    model.set_selected_group(-1);
    show_model(host);
    axis::sync(host);
}

/// Whether the view shows result `result` already: it is the `selected` one and the scene the
/// view holds is its own. After a drawing that failed it holds none.
fn shows_result(host: &Rc<Host>, selected: i32, result: i32) -> bool {
    selected == result
        && usize::try_from(result)
            .is_ok_and(|result| host.session.borrow().view.fit_result == Some(result))
}

/// A design row of a result is clicked: its stones are outlined, and a second click on the
/// same row clears the outline. A row the shown results do not have changes nothing. Returns
/// whether a design row was newly selected.
fn select_group(host: &Rc<Host>, result: i32, group: i32) -> bool {
    let model = host.window.global::<RoughPlanModel>();
    let selected = (model.get_selected_result(), model.get_selected_group());
    let next = design_click(&host.session.borrow().run.shown.layouts, selected, result, group);
    let Some(next) = next else {
        return false;
    };
    if !shows_result(host, selected.0, result) {
        select_result(host, result);
    }
    model.set_selected_group(next);
    if !host.session.borrow().view.building {
        request_render(host);
    }
    axis::sync(host);
    next >= 0
}

/// Leaves the result view for the model view when the model was edited away from the one
/// the shown results were planned for.
fn leave_result_if_edited(host: &Rc<Host>) {
    let edited = {
        let session = host.session.borrow();
        edited_since_plan(session.run.shown.plan_model.as_ref(), &session.history.model)
    };
    if edited {
        let model = host.window.global::<RoughPlanModel>();
        if model.get_selected_result() >= 0 {
            model.set_selected_result(-1);
            model.set_selected_group(-1);
        }
    }
}

/// Whether a result of the plan is selected.
fn showing_result(host: &Rc<Host>) -> bool {
    let count = host.session.borrow().run.shown.layouts.len();
    result_index(
        host.window.global::<RoughPlanModel>().get_selected_result(),
        count,
    )
    .is_some()
}

/// The shape worker stored a new model mesh in the session: the model view redraws it.
///
/// An edit away from the planned model also leaves the selected result. A refresh of the same
/// model (the selected cut, the material) does not, and keeps the scene it has: the outline
/// of the selected cut is a render option, not part of the scene.
pub(super) fn model_changed(host: &Rc<Host>) {
    scan::sync(host);
    let edited = {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let edited = session.view.last_model.as_ref() != Some(&session.history.model);
        if edited {
            session.view.last_model = Some(session.history.model.clone());
        }
        edited
    };
    if edited {
        leave_result_if_edited(host);
    }
    let layout_selected = showing_result(host);
    let step = {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let step = session.view.model_step(
            &session.history.model,
            session.model_mesh.is_some(),
            layout_selected,
        );
        if step != ModelStep::Build {
            session
                .view
                .retire_other_model_build(&session.history.model);
        }
        step
    };
    match step {
        ModelStep::ShowKept => show_model(host),
        ModelStep::Stay => {}
        // The scene is built on the thread "rough-view-model"; until it arrives the previous
        // one stays on screen, and `model_scene_ready` shows the new one.
        ModelStep::Build => {
            if !start_model_build(host) && !showing_result(host) {
                show_model(host);
            }
        }
    }
}

/// Asks the thread "rough-view-model" for the model scene of the session's model. Returns whether a build is
/// under way; without a mesh the model scene is dropped, and a thread that cannot take the
/// request counts as a failed build.
fn start_model_build(host: &Rc<Host>) -> bool {
    let submitted = {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let Some(mesh) = session.model_mesh.clone() else {
            session.view.drop_model_scene();
            return false;
        };
        let Some(ticket) = session.view.begin_model_build(&session.history.model) else {
            return true;
        };
        let request = ModelBuild {
            ticket,
            mesh,
            inclusions: Arc::clone(&session.model_inclusions),
            model: session.history.model.clone(),
        };
        let submitted = session
            .view
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.models.submit(request).is_ok());
        if !submitted {
            session.view.fail_model_build(ticket);
        }
        submitted
    };
    if !submitted {
        tell_undrawn(host, Undrawn::RoughScene);
    }
    submitted
}

/// A finished model scene arrives from the thread "rough-view-model": kept, and shown unless a result is.
fn model_scene_ready(host: &Rc<Host>, ticket: u64, scene: Arc<Scene>) {
    let current = host
        .session
        .borrow_mut()
        .view
        .finish_model_build(ticket, scene);
    if current && !showing_result(host) {
        show_model(host);
    }
}

/// The thread "rough-view-model" panicked on model build `ticket`: there is no picture of this rough, so
/// none is shown unless a layout is selected.
fn model_scene_failed(host: &Rc<Host>, ticket: u64) {
    if host.session.borrow_mut().view.fail_model_build(ticket) {
        tell_undrawn(host, Undrawn::RoughScene);
        if !showing_result(host) {
            show_model(host);
        }
    }
}

/// The results changed: a plan finished, a saved plan was loaded, or the list was cleared.
///
/// The scenes built for the old list are forgotten, and the new plan's rough gets a world mesh
/// that all its scenes and thumbnails share (built by the first worker that needs it). The
/// selection is checked, the view shows it, and the thumbnails restart. The design meshes are
/// kept: a worker checks them against the library once for the new plan and drops those whose
/// design was edited. `group` is the design row that ends up selected: -1 for a new list.
pub(super) fn results_changed(host: &Rc<Host>, group: i32) {
    // Asks for the rough color of the plan the new results belong to; the scenes and
    // thumbnails are drawn with what the list holds until the answer is in.
    super::zoning_hooks::refresh(host);
    {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let designs =
            local_design_ids(&session.run.shown.layouts, &session.run.shown.statuses).len();
        session.view.results_replaced(designs);
        session.view.rough_mesh = session
            .run
            .shown
            .plan_model
            .clone()
            .map(|model| Arc::new(RoughMesh::new(model)));
    }
    let count = host.session.borrow().run.shown.layouts.len();
    let model = host.window.global::<RoughPlanModel>();
    let selected = result_index(model.get_selected_result(), count);
    if selected.is_none() {
        model.set_selected_result(-1);
    }
    model.set_selected_group(if selected.is_some() { group } else { -1 });
    match selected {
        Some(index) => show_fit(host, index),
        None => show_model(host),
    }
    start_thumbnails(host);
    axis::sync(host);
}

/// The list is the same and its picture may have changed: what differs is drawn again, the
/// selection stays.
pub(super) fn redraw_results(host: &Rc<Host>) {
    redraw_changed(host);
    axis::sync(host);
}

/// The selected cut changed: its figures are asked for again and its face is outlined.
fn cut_selected(host: &Rc<Host>) {
    shape_worker::selected_cut_changed(host);
    request_render(host);
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_frames;
