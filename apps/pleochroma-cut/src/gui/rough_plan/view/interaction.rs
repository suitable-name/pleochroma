//! The pointer and button handlers of the view: orbit, zoom, presets, hover and click.
//!
//! Picking works from what the render thread last drew: the block's edges and corners are
//! projected here, a facet or a stone is read from the pick buffer that came with the frame on
//! screen.
//!
//! A click that would add a cut waits for the double-click interval (see
//! [`ClickAdds`](pleochroma_editor::rough_planner::view::camera::ClickAdds)) before it adds
//! the cut, so the second click of a double-click does not land on a model the first had
//! already changed. The cut is added when a timer finds the click still alone, or at once
//! when the gesture is a double-click. A double-click on empty space resets the view instead.
//! The second click of a gesture whose first click a tool used (the brush, an axis pick, a
//! handle) is used up too, and so is its double-click.

use super::{
    RESIZE_QUIET, ViewState, WHEEL_QUIET,
    picking::{PICK_RADIUS_PX, pick_box},
    renderer::{Hover, camera_for, refit_distance, reset_pose},
    request_render,
    scene::{SCENE_RADIUS, SceneKind, StoneInfo},
    state::DOUBLE_CLICK_INTERVAL,
    tip::Tip,
};
use crate::{
    RoughPlanModel,
    gui::{
        render::camera_lighting::OrbitHold,
        rough_plan::{
            editing,
            format::to_i32,
            host::{Host, on_host},
            settle::settle_or_answer,
        },
        tutorial_events::raise_weak,
    },
};
use pleochroma_cut_core::rough_plan::RoughCut;
pub(super) use pleochroma_editor::rough_planner::view::camera::Picked;
pub(in crate::gui::rough_plan) use pleochroma_editor::rough_planner::view::pointer_look::ToolHover;
use pleochroma_editor::{
    guide::viewing_events::{ROUGH_CUT_FROM_VIEW, ROUGH_DESIGN_SELECTED, ROUGH_VIEW_MOVED},
    rough_planner::{
        cut_faces::{canonical_normal, default_face},
        view::camera::{
            ClickAction, ClickContext, ViewKey, ViewMode, aspect_of, click_action,
            double_click_resets, key_pose, preset_pose,
        },
    },
};
use pleochroma_solid::preview::{
    CameraPose,
    camera::{FreeBand, zoom_step},
};
use slint::{ComponentHandle, TimerMode};
use std::rc::Rc;

/// The hint over a facet while the face-from-view mode is armed.
const FACE_HINT: &str = "Click to cut this face flat";

/// The hint over the model while a plan runs and the model cannot be edited.
const LOCKED_HINT: &str = "Editing is locked while planning";

/// What the pointer's place looks like and says.
struct PointerLook {
    /// What the frame marks.
    mark: Hover,
    /// The line of the hint strip.
    hint: String,
    /// The tooltip beside the pointer, if any.
    tip: Option<Tip>,
}

impl PointerLook {
    /// Nothing marked, said or shown.
    const fn blank() -> Self {
        Self {
            mark: Hover::None,
            hint: String::new(),
            tip: None,
        }
    }
}

crate::gui::window_local::window_local! {
    /// The orbit drag of the planner's view, from the press to the release; the callbacks run
    /// on the UI thread.
    static ORBIT: OrbitHold, holds: |_| false;
}

/// The pose after an orbit step of `(dx, dy)` logical pixels from `pose`, in the drag the press
/// began.
fn orbit_step(pose: CameraPose, dx: f32, dy: f32) -> CameraPose {
    ORBIT.with(|hold| hold.step(pose, dx, dy))
}

/// Registers the view's callbacks on the planner window.
pub(super) fn register(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_view_resized(|width, height| on_host(|host| resized(host, width, height)));
    model.on_view_orbit(|dx, dy| on_host(|host| orbit(host, dx, dy)));
    model.on_view_zoom(|delta| on_host(|host| zoom(host, delta)));
    model.on_view_drag_begin(|x, y| on_host(|host| drag_begin(host, x, y)));
    model.on_view_key(|key| on_host(|host| key_pressed(host, key)));
    model.on_view_drag_end(|| on_host(drag_end));
    model.on_view_hover(|x, y| on_host(|host| hover(host, x, y)));
    model.on_view_click(|x, y| on_host(|host| click(host, x, y)));
    model.on_view_double_click(|x, y| on_host(|host| double_click(host, x, y)));
    model.on_view_preset(|kind| on_host(|host| preset(host, kind)));
    model.on_view_toggles_changed(|| {
        on_host(|host| {
            // Face from View changes what a click means, so the pointer's place is read again.
            rehover(host);
            request_render(host);
        });
    });
    model.on_cut_selected(|| on_host(super::cut_selected));
}

/// Runs `change` on the view state.
fn edit_view(host: &Rc<Host>, change: impl FnOnce(&mut ViewState)) {
    change(&mut host.session.borrow_mut().view);
}

/// Asks for what is under the pointer to be looked up again once the next frame is on
/// screen (the picture under the pointer changed without the pointer moving).
fn request_rehover(host: &Rc<Host>) {
    edit_view(host, |view| view.rehover = true);
}

/// The image area was laid out or resized (logical pixels).
///
/// A size that keeps changing is drawn at half size until it has been still for
/// [`RESIZE_QUIET`], and the camera is pulled back or in so the scene still fits the new shape.
fn resized(host: &Rc<Host>, width: f32, height: f32) {
    if !(width > 0.0 && height > 0.0) {
        return;
    }
    edit_view(host, |view| {
        let old = view.view_size;
        view.view_size = (width, height);
        if old.0 <= 0.0 {
            view.pose = reset_pose(width / height);
        } else if old != (width, height) {
            view.pose.distance = refit_distance(view.pose.distance, aspect_of(old), width / height);
            view.motion.resizing = true;
            view.resize_timer
                .start(TimerMode::SingleShot, RESIZE_QUIET, || {
                    on_host(resize_settled);
                });
        }
    });
    request_render(host);
}

/// The image area has stopped changing: the full-size frame.
fn resize_settled(host: &Rc<Host>) {
    edit_view(host, |view| view.motion.resizing = false);
    request_rehover(host);
    request_render(host);
}

/// Reads the size of the image area off the window and adopts it.
///
/// The area's own change notifications miss the size it has when it is first laid out (and
/// its mount-time push comes before any callback is registered), so showing the window pulls it.
pub(super) fn sync_size(host: &Rc<Host>) {
    resized(
        host,
        host.window.get_view_area_width(),
        host.window.get_view_area_height(),
    );
}

/// The pointer moved with the button held: the camera follows.
fn orbit(host: &Rc<Host>, dx: f32, dy: f32) {
    // A drag that started on a zone handle moves the handle, not the camera.
    if super::zoning_view::drag_move(host, dx, dy) || super::axis_gizmo::drag_move(host, dx, dy) {
        return;
    }
    // The way up was read at the press ([`drag_begin`]), so a drag across the pole keeps
    // following the hand.
    edit_view(host, |view| {
        view.pose = orbit_step(view.pose, dx, dy);
    });
    request_render(host);
    // A tutorial step may wait for the view to be moved.
    raise_weak(&host.main, ROUGH_VIEW_MOVED);
}

/// A wheel tick: zoom, at half size until the wheel has been still for a moment.
fn zoom(host: &Rc<Host>, delta: f32) {
    if delta == 0.0 {
        return;
    }
    edit_view(host, |view| {
        view.pose.distance = zoom_step(view.pose.distance, delta, SCENE_RADIUS, FreeBand::FULL);
        view.motion.wheeling = true;
        view.wheel_timer
            .start(TimerMode::SingleShot, WHEEL_QUIET, || {
                on_host(wheel_settled);
            });
    });
    request_rehover(host);
    request_render(host);
    raise_weak(&host.main, ROUGH_VIEW_MOVED);
}

/// The wheel has been still: the full-size frame.
fn wheel_settled(host: &Rc<Host>) {
    edit_view(host, |view| view.motion.wheeling = false);
    request_rehover(host);
    request_render(host);
}

/// The pointer button went down on the image at `(x, y)`: no hover while the view is moved.
fn drag_begin(host: &Rc<Host>, x: f32, y: f32) {
    edit_view(host, |view| {
        view.pointer = Some((x, y));
        view.motion.dragging = true;
        ORBIT.with(|hold| hold.press(view.pose));
    });
    show_look(host, &PointerLook::blank(), (0.0, 0.0));
    // A drag that starts on a zone handle edits the zone.
    // A drag that starts on the crystal axis turns it, or turns the stone being turned by hand.
    let on_handle = press_owner(super::zoning_view::drag_begin(host, (x, y)), || {
        super::axis_gizmo::drag_begin(host, (x, y))
    });
    edit_view(host, |view| view.press_on_handle = on_handle);
}

/// Whether a handle took the press: the zone's first, and the axis is asked only when it did
/// not.
fn press_owner(zone: bool, axis: impl FnOnce() -> bool) -> bool {
    zone || axis()
}

/// Whether the click belongs to a press that landed on a handle.
const fn click_taken_by_press(view: &ViewState) -> bool {
    view.press_on_handle
}

/// The pointer button went up: the full-size frame, and the pointer looks at what is
/// under it again.
fn drag_end(host: &Rc<Host>) {
    edit_view(host, |view| view.motion.dragging = false);
    ORBIT.with(OrbitHold::release);
    super::zoning_view::drag_end(host);
    super::axis_gizmo::drag_end(host);
    request_rehover(host);
    request_render(host);
}

/// A double-click on empty space, or Reset: the standard view.
fn reset_view(host: &Rc<Host>) {
    edit_view(host, |view| {
        view.pose = reset_pose(aspect_of(view.view_size));
    });
    request_rehover(host);
    request_render(host);
    raise_weak(&host.main, ROUGH_VIEW_MOVED);
}

/// The view key the window numbers `key`, `None` for a number it has no key for.
const fn view_key_of(key: i32) -> Option<ViewKey> {
    match key {
        0 => Some(ViewKey::Left),
        1 => Some(ViewKey::Right),
        2 => Some(ViewKey::Up),
        3 => Some(ViewKey::Down),
        4 => Some(ViewKey::ZoomIn),
        5 => Some(ViewKey::ZoomOut),
        6 => Some(ViewKey::Home),
        _ => None,
    }
}

/// A view key was pressed: the camera moves by one step, whatever the mouse rests on.
fn key_pressed(host: &Rc<Host>, key: i32) {
    // While the button is held the mouse owns the camera.
    if host.session.borrow().view.motion.dragging {
        return;
    }
    let Some(key) = view_key_of(key) else {
        return;
    };
    edit_view(host, |view| {
        view.pose = key_pose(view.pose, key, aspect_of(view.view_size));
    });
    request_rehover(host);
    request_render(host);
    raise_weak(&host.main, ROUGH_VIEW_MOVED);
}

/// A view button: 0 front, 1 top, 2 side, 3 reset.
fn preset(host: &Rc<Host>, kind: i32) {
    if kind == 3 {
        reset_view(host);
        return;
    }
    edit_view(host, |view| {
        view.pose = preset_pose(kind, view.pose, aspect_of(view.view_size));
    });
    request_rehover(host);
    request_render(host);
    raise_weak(&host.main, ROUGH_VIEW_MOVED);
}

/// The facet under the point `cursor` (logical pixels) of the frame on screen.
///
/// Read from the pick buffer that came with the pixels on screen, and
/// only while the image area is still the one the frame was drawn for and the frame is of the
/// scene shown: a frame of another scene or shape has nothing under the pointer.
fn facet_under(view: &ViewState, serial: u64, cursor: (f32, f32)) -> Option<usize> {
    let shown = view.shown.as_ref()?;
    if shown.pick.serial != serial
        || shown.area != view.view_size
        || view.view_size.0 <= 0.0
        || view.view_size.1 <= 0.0
    {
        return None;
    }
    shown
        .pick
        .facet_at(cursor.0 / view.view_size.0, cursor.1 / view.view_size.1)
}

/// What is under `cursor` (logical pixels) in the shown scene.
///
/// The stones of a result are not offered while another result's scene is being built: the
/// scene on screen is the previous one.
pub(super) fn pick_at(view: &ViewState, cursor: (f32, f32), armed: bool) -> Picked {
    let Some(scene) = &view.scene else {
        return Picked::Nothing;
    };
    match &scene.kind {
        SceneKind::Model(_) if armed => {
            facet_under(view, scene.serial, cursor).map_or(Picked::Nothing, Picked::Facet)
        }
        SceneKind::Model(model) => {
            // The camera of the picture on screen, not the newest one: the pointer points at
            // what is shown.
            let Some(camera) = camera_for(view.display_pose()) else {
                return Picked::Nothing;
            };
            // The view size is a logical pixel count; the saturating cast maps NaN and
            // negatives to 0.
            let size = (
                pleochroma::cast::f32_to_u32(view.view_size.0.round()),
                pleochroma::cast::f32_to_u32(view.view_size.1.round()),
            );
            if model.block
                && let Some(target) = pick_box(
                    &camera,
                    size,
                    model.half_extents,
                    &model.cut_planes,
                    cursor,
                    PICK_RADIUS_PX,
                )
            {
                return Picked::Box(target);
            }
            facet_under(view, scene.serial, cursor).map_or(Picked::Nothing, |facet| {
                Picked::picked_facet(model.cut_of_facet(facet))
            })
        }
        SceneKind::Fit(_) if !view.fit_pickable() => Picked::Nothing,
        SceneKind::Fit(fit) => facet_under(view, scene.serial, cursor)
            .and_then(|facet| fit.stone_at_facet(facet))
            .map_or(Picked::Nothing, Picked::Stone),
    }
}

/// How the frame marks `picked` and what the hint strip says about it.
fn describe(view: &ViewState, picked: Picked) -> (Hover, String) {
    match picked {
        Picked::Nothing | Picked::Surface => (Hover::None, String::new()),
        Picked::Box(target) => (Hover::Box(target), target.hint()),
        Picked::Facet(facet) => (Hover::Facet(facet), FACE_HINT.to_string()),
        Picked::Cut(cut) => (Hover::None, format!("Click to select cut {}", cut + 1)),
        Picked::Stone(stone) => {
            let hint = match view.scene.as_deref().map(|scene| &scene.kind) {
                Some(SceneKind::Fit(fit)) => fit.info.get(stone).map(StoneInfo::hint),
                _ => None,
            };
            (Hover::None, hint.unwrap_or_default())
        }
    }
}

/// Whether the shown scene is the rough being modelled.
fn model_shown(view: &ViewState) -> bool {
    matches!(
        view.scene.as_deref().map(|scene| &scene.kind),
        Some(SceneKind::Model(_))
    )
}

/// What is under `(x, y)` when no tool of the view claims the pointer.
fn pointer_look(host: &Rc<Host>, x: f32, y: f32) -> PointerLook {
    let model = host.window.global::<RoughPlanModel>();
    let armed = model.get_face_from_view_armed();
    let editable = !model.get_running();
    let inside = x >= 0.0 && y >= 0.0;
    let session = host.session.borrow();
    let view = &session.view;
    if !inside || view.motion.dragging {
        return PointerLook::blank();
    }
    if model_shown(view) && !editable {
        return PointerLook {
            hint: LOCKED_HINT.to_string(),
            ..PointerLook::blank()
        };
    }
    let picked = pick_at(view, (x, y), armed);
    let (mark, hint) = describe(view, picked);
    let tip = super::tip::tip_for(view, &session.run.shown.layouts, picked, &hint);
    PointerLook { mark, hint, tip }
}

/// The look a tool's answer asks for; `below` is asked only when the pointer is over nothing of
/// a tool. `None`: leave everything as it is.
fn look_of(tool: &ToolHover, below: impl FnOnce() -> PointerLook) -> Option<PointerLook> {
    let only_hint = |hint: &'static str| PointerLook {
        hint: hint.to_string(),
        ..PointerLook::blank()
    };
    pleochroma_editor::rough_planner::view::pointer_look::look_of(tool, only_hint, below)
}

/// Writes `look` into the window: the tooltip beside `at`, the hint strip and the mark of the
/// frame.
fn show_look(host: &Rc<Host>, look: &PointerLook, at: (f32, f32)) {
    let model = host.window.global::<RoughPlanModel>();
    super::tip::show_tip(host, look.tip.as_ref(), at);
    if model.get_view_hint().as_str() != look.hint {
        model.set_view_hint(look.hint.as_str().into());
    }
    let changed = {
        let mut session = host.session.borrow_mut();
        let changed = session.view.hover != look.mark;
        session.view.hover = look.mark;
        changed
    };
    if changed {
        request_render(host);
    }
}

/// The pointer moved over the image without a button (or left it, at a negative point).
fn hover(host: &Rc<Host>, x: f32, y: f32) {
    // Where the pointer is stays current even when this returns early: the next lookup without a
    // move starts there.
    edit_view(host, |view| {
        view.pointer = (x >= 0.0 && y >= 0.0).then_some((x, y));
    });
    let zone = super::zoning_view::hover(host, x, y);
    let tool = if zone == ToolHover::Free {
        super::axis_gizmo::hover(host, x, y)
    } else {
        // The axis handle must not stay lit while a zone handle has the pointer.
        let _ = super::axis_gizmo::hover(host, -1.0, -1.0);
        zone
    };
    if let Some(look) = look_of(&tool, || pointer_look(host, x, y)) {
        show_look(host, &look, (x, y));
    }
}

/// Looks up what is under the pointer again, where it last was (the picture under it, or what a
/// click means, changed while it stood still). A pointer that is outside gives the empty look.
pub(super) fn rehover(host: &Rc<Host>) {
    let pointer = host.session.borrow().view.pointer;
    let (x, y) = pointer.unwrap_or((-1.0, -1.0));
    hover(host, x, y);
}

/// A click that asks for a cut: an earlier click that this one does not belong to is
/// added now, and this one waits out the double-click interval.
fn queue_add(host: &Rc<Host>, picked: Picked, at: (f32, f32)) {
    let earlier = {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let now = session.view.now_ms();
        session.view.adds.settle(at, now, session.history.revision)
    };
    if let Some(earlier) = earlier {
        perform_add(host, earlier);
    }
    // The earlier cut may have moved the revision on; this click saw the model as it is now.
    let mut guard = host.session.borrow_mut();
    let session = &mut *guard;
    let now = session.view.now_ms();
    session
        .view
        .adds
        .click(picked, at, now, session.history.revision);
    session
        .view
        .add_timer
        .start(TimerMode::SingleShot, DOUBLE_CLICK_INTERVAL, || {
            on_host(add_due);
        });
}

/// The double-click interval after a click ran out: the click is added if nothing
/// replaced or cancelled it, the model is the one it saw, and it can still be edited.
fn add_due(host: &Rc<Host>) {
    let running = host.window.global::<RoughPlanModel>().get_running();
    let due = {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let may_edit = !running && model_shown(&session.view) && !session.view.building;
        session.view.adds.due(session.history.revision, may_edit)
    };
    if let Some(picked) = due {
        perform_add(host, picked);
    }
}

/// Adds the cut a click on `picked` asked for to the model as a committed edit, clears
/// the hover mark and hint, and looks under the pointer again.
fn perform_add(host: &Rc<Host>, picked: Picked) {
    let model = host.window.global::<RoughPlanModel>();
    if model.get_running() {
        return;
    }
    // A text typed but not applied yet is part of the rough being cut.
    if !settle_or_answer(host) {
        return;
    }
    let cut = match picked {
        Picked::Box(target) => {
            let extents = host
                .session
                .borrow()
                .history
                .model
                .base
                .bounding_box_extents();
            Some(target.default_cut(extents))
        }
        Picked::Facet(facet) => cut_from_facet(host, facet),
        _ => None,
    };
    let Some(cut) = cut else {
        return;
    };
    edit_view(host, |view| view.hover = Hover::None);
    model.set_view_hint("".into());
    let added = editing::add_committed_cut(host, cut);
    request_rehover(host);
    if !added {
        return;
    }
    if matches!(picked, Picked::Facet(_)) {
        model.set_face_from_view_armed(false);
    }
    // A tutorial step may wait for a cut made by clicking the picture.
    raise_weak(&host.main, ROUGH_CUT_FROM_VIEW);
}

/// Whether the double-click at `at`, `now_ms` must do nothing: a tool used its clicks, or
/// another layout is being built, so nothing on screen can be picked.
fn double_click_is_spent(view: &ViewState, at: (f32, f32), now_ms: f64) -> bool {
    view.building || view.tool_click.is_continued_by(at, now_ms)
}

/// A double-click on the image at `(x, y)`.
///
/// A click waiting to add a cut is added now rather than after the interval, and the camera
/// stays where it is. Without a waiting click, a double-click on empty space resets the view;
/// one on a face, a cut face or a stone does nothing beyond what its two clicks did. A
/// spent double-click ([`double_click_is_spent`]) does nothing at all.
fn double_click(host: &Rc<Host>, x: f32, y: f32) {
    let spent = {
        let session = host.session.borrow();
        double_click_is_spent(&session.view, (x, y), session.view.now_ms())
    };
    if spent {
        return;
    }
    let model = host.window.global::<RoughPlanModel>();
    let running = model.get_running();
    let armed = model.get_face_from_view_armed();
    let pending = {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        session.view.add_timer.stop();
        let may_edit = !running && model_shown(&session.view) && !session.view.building;
        session.view.adds.due(session.history.revision, may_edit)
    };
    if let Some(picked) = pending {
        perform_add(host, picked);
        return;
    }
    let picked = pick_at(&host.session.borrow().view, (x, y), armed);
    if double_click_resets(picked) {
        reset_view(host);
    }
}

/// The Face cut of model facet `facet`: the facet's plane pushed in by the default depth.
fn cut_from_facet(host: &Rc<Host>, facet: usize) -> Option<RoughCut> {
    let session = host.session.borrow();
    let scene = session.view.scene.as_deref()?;
    let SceneKind::Model(model) = &scene.kind else {
        return None;
    };
    let normal = model.facet_normal(facet)?;
    Some(default_face(
        &session.history.model.base,
        canonical_normal([normal.x, normal.y, normal.z]),
    ))
}

/// Notes that a tool used the click at `at`, `now_ms`.
fn note_tool_click(host: &Rc<Host>, at: (f32, f32), now_ms: f64) {
    edit_view(host, |view| view.tool_click.note(at, now_ms));
}

/// A click on the image.
///
/// In the model view it asks for the cut under the pointer, which is added after the
/// double-click interval; in a result it selects the design of the stone under the pointer.
/// A click a tool used, and the second click of its gesture, do none of this.
fn click(host: &Rc<Host>, x: f32, y: f32) {
    let now_ms = host.session.borrow().view.now_ms();
    if click_taken_by_press(&host.session.borrow().view) {
        note_tool_click(host, (x, y), now_ms);
        return;
    }
    // While the wizard paints polished windows a click on the mesh paints.
    if super::zoning_view::paint_click(host, x, y) || super::axis_gizmo::click(host, x, y) {
        note_tool_click(host, (x, y), now_ms);
        return;
    }
    let second_of_a_tool = host
        .session
        .borrow()
        .view
        .tool_click
        .is_continued_by((x, y), now_ms);
    if second_of_a_tool {
        note_tool_click(host, (x, y), now_ms);
        return;
    }
    let model = host.window.global::<RoughPlanModel>();
    let armed = model.get_face_from_view_armed();
    let (picked, building) = {
        let session = host.session.borrow();
        (pick_at(&session.view, (x, y), armed), session.view.building)
    };
    let context = ClickContext {
        picked,
        editable: !model.get_running(),
        building,
        mode: if model.get_view_mode() == 1 {
            ViewMode::Result
        } else {
            ViewMode::Model
        },
        group_selected: model.get_selected_group() >= 0,
    };
    match click_action(&context) {
        ClickAction::AddBoxCut(_) | ClickAction::AddFaceCut(_) => queue_add(host, picked, (x, y)),
        ClickAction::SelectCut(cut) => {
            model.set_selected_cut(to_i32(cut));
            super::cut_selected(host);
        }
        ClickAction::SelectStone(stone) => select_stone(host, stone),
        ClickAction::ClearGroup => clear_group(host),
        ClickAction::Nothing => {}
    }
    request_rehover(host);
}

/// What a click on stone `stone` of the shown scene selects: its design row, and whether that
/// row differs from the `selected` one, which is what an open lesson is told.
///
/// `None` without such a stone, and while another result is being built: the scene on screen
/// is not that result's.
fn stone_selection(view: &ViewState, selected: i32, stone: usize) -> Option<(i32, bool)> {
    if !view.fit_pickable() {
        return None;
    }
    let SceneKind::Fit(fit) = &view.scene.as_deref()?.kind else {
        return None;
    };
    let group = to_i32(*fit.stone_group.get(stone)?);
    Some((group, selected != group))
}

/// Clears the outline of a design: a click beside the stones.
fn clear_group(host: &Rc<Host>) {
    if !settle_or_answer(host) {
        return;
    }
    host.window
        .global::<RoughPlanModel>()
        .set_selected_group(-1);
    request_render(host);
    super::axis::sync(host);
}

/// Selects the design group of stone `stone` of the shown result ([`stone_selection`]).
fn select_stone(host: &Rc<Host>, stone: usize) {
    if !settle_or_answer(host) {
        return;
    }
    let model = host.window.global::<RoughPlanModel>();
    let selection = stone_selection(
        &host.session.borrow().view,
        model.get_selected_group(),
        stone,
    );
    if let Some((group, newly)) = selection {
        model.set_selected_group(group);
        request_render(host);
        // The rule editor and the rows follow the group the click selected.
        super::axis::sync(host);
        // A click on a stone selects its design as a click on the design row does.
        if newly {
            raise_weak(&host.main, ROUGH_DESIGN_SELECTED);
        }
    }
}

#[cfg(test)]
mod tests;
