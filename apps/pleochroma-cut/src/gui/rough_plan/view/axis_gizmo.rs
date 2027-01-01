//! The Crystal Axis in the planner's 3D view: drawing it, picking it on the rough and turning it.
//!
//! - **Drawing.** With the model shown, the axis is a line through the rough with a handle at its
//!   tip, drawn on the window thread into every frame of the rough ([`draw_overlay`]), because it
//!   lights under the pointer. A result's scene brings a short line through every stone, the axis
//!   the stones were planned with ([`stone_axes`]); the render thread draws them into its frames
//!   ([`draw_stone_axes`]).
//! - **Picking.** While Align to Face or Align to Edge waits for a click ([`PickMode`]), a click
//!   on the rough finds the face or the point under it (a ray against the rough's planes) and sets
//!   the axis ([`click`]). The click is used up: it does not add a cut.
//! - **Turning.** A drag that starts on the tip turns the axis, live, and counts as one undo step
//!   when the button goes up ([`drag_begin`], [`drag_move`], [`drag_end`]). A stone turned by hand
//!   (Free Orientation) is turned by every drag in the layout view until Done Turning; each drag
//!   is one undo step.
//!
//! The orientation logic is in `gui::rough_plan::axis` and the core; this file holds the view's
//! geometry (rays and planes, the screen position of the tip) and its tests.

use super::{axis_view, interaction::ToolHover, render::Pixels, request_render};
use crate::{
    RoughPlanModel,
    gui::{
        rough_colour::handles::{
            HIT_RADIUS_PX, Marker, Overlay, Segment, ViewMap, draw_overlay as draw_handles,
        },
        rough_plan::{
            axis::{self, PickMode},
            host::Host,
        },
    },
};
use glam::DVec3;
use pleochroma_cut_core::{
    crystal_axis::CrystalOrientation,
    rough_plan::{
        RoughBase, RoughLayout,
        orientation::{align_to_edge, align_to_face},
    },
};
use pleochroma_editor::rough_planner::view::{
    axis_gizmo::{axis_ends, first_hit},
    renderer::camera_for,
    scene::{SceneKind, WorldFrame},
};
use pleochroma_solid::preview::CameraPose;
use slint::ComponentHandle;
use std::rc::Rc;

/// The color of the rough's axis: the accent cyan.
const AXIS_COLOUR: [u8; 3] = [56, 189, 248];

/// The color of the axis through the stones of a result: amber.
const STONE_AXIS_COLOUR: [u8; 3] = [245, 158, 11];

/// How long the line through a stone is, as a multiple of the stone's longest side (half on each
/// side of its centre).
const STONE_LINE: f64 = 1.4;

/// The crystal axis through every stone of a layout, in the frame of the rough it was planned in.
#[derive(Debug)]
pub(super) struct StoneAxes {
    /// The ends of one line for each stone.
    pub(super) lines: Vec<[DVec3; 2]>,
    /// The rough the layout was planned in.
    pub(super) base: RoughBase,
}

/// One line for each stone of `layout`, along the axis `orientation` of the rough `base`.
#[must_use]
pub(super) fn stone_axes(
    layout: &RoughLayout,
    orientation: &CrystalOrientation,
    base: RoughBase,
) -> StoneAxes {
    let direction = orientation.axis.direction();
    let lines = layout
        .stones
        .iter()
        .map(|stone| {
            let half = stone.stone_size_mm.into_iter().fold(0.0_f64, f64::max) * STONE_LINE * 0.5;
            let centre = DVec3::from_array(stone.pose.center_mm);
            [centre - direction * half, centre + direction * half]
        })
        .collect();
    StoneAxes { lines, base }
}

/// Draws the lines through the stones into a frame drawn with the camera `pose` for the image
/// area `area` (logical pixels).
pub(super) fn draw_stone_axes(
    axes: &StoneAxes,
    pose: CameraPose,
    area: (f32, f32),
    pixels: &mut Pixels,
) {
    if !(area.0 > 0.0 && area.1 > 0.0) {
        return;
    }
    let Some(camera) = camera_for(pose) else {
        return;
    };
    let frame = WorldFrame::for_base(&axes.base);
    let map = ViewMap {
        camera: &camera,
        size: (
            pleochroma::cast::f32_to_u32(area.0.round()),
            pleochroma::cast::f32_to_u32(area.1.round()),
        ),
        centre: frame.centre,
        scale: frame.scale,
    };
    let mut overlay = Overlay::default();
    for &[from, to] in &axes.lines {
        overlay
            .segments
            .extend(line_overlay(&map, from, to, None).segments);
    }
    let (width, height) = (pixels.width(), pixels.height());
    let scale = width as f32 / area.0;
    draw_handles(
        pixels.make_mut_bytes(),
        width,
        height,
        &overlay,
        STONE_AXIS_COLOUR,
        scale,
    );
}

/// The hint over the axis handle.
const HANDLE_HINT: &str = "Drag to turn the crystal axis";

/// What a drag started on.
#[derive(Debug, Clone, Copy)]
enum Drag {
    /// The tip of the rough's axis: where it was when the pointer went down, and how far the
    /// pointer has travelled since (logical pixels).
    Axis { tip: DVec3, travel: (f32, f32) },
    /// A stone being turned by hand.
    Stone,
}

/// Whether the pointer is over the handle, and the drag under way.
#[derive(Default)]
struct Link {
    hot: bool,
    drag: Option<Drag>,
}

crate::gui::window_local::window_local! {
    static LINK: Link, holds: |_| false;
}

/// What the camera, the frame and the size of the view are, and which scene is shown.
#[derive(Clone, Copy)]
struct View {
    pose: CameraPose,
    size: (f32, f32),
    frame: WorldFrame,
    /// The rough is shown (not a result).
    model_shown: bool,
}

impl View {
    /// The view size in whole pixels (`view_data` rejects sizes <= 0; the cast saturates).
    fn pixels(&self) -> (u32, u32) {
        (
            pleochroma::cast::f32_to_u32(self.size.0.round()),
            pleochroma::cast::f32_to_u32(self.size.1.round()),
        )
    }
}

/// The base and orientation of the rough the shown scene is for: the model's own while the model
/// is shown, the plan's while a result is.
fn shown_rough(host: &Host, model_shown: bool) -> Option<(RoughBase, Option<CrystalOrientation>)> {
    let session = host.session.borrow();
    if model_shown {
        Some((
            session.history.model.base,
            session.history.model.orientation,
        ))
    } else {
        let planned = session.run.shown.plan_model.as_ref()?;
        Some((planned.base, planned.orientation))
    }
}

/// The view of the scene on screen, `None` while nothing is shown or the view has no size yet.
fn view_data(host: &Host) -> Option<(View, RoughBase, Option<CrystalOrientation>)> {
    let (pose, size, model_shown) = {
        let session = host.session.borrow();
        let view = &session.view;
        if view.view_size.0 <= 0.0 || view.view_size.1 <= 0.0 {
            return None;
        }
        let model_shown = match view.scene.as_deref().map(|scene| &scene.kind)? {
            SceneKind::Model(_) => true,
            SceneKind::Fit(_) => false,
        };
        (view.display_pose(), view.view_size, model_shown)
    };
    let (base, orientation) = shown_rough(host, model_shown)?;
    Some((
        View {
            pose,
            size,
            frame: WorldFrame::for_base(&base),
            model_shown,
        },
        base,
        orientation,
    ))
}

/// The axis direction from the centre `centre` to the tip's new place, after the tip at `tip`
/// was dragged. `None` when the map is degenerate or the tip lands on the centre.
#[must_use]
fn dragged_direction(
    map: &ViewMap<'_>,
    centre: DVec3,
    tip: DVec3,
    travel: (f32, f32),
) -> Option<DVec3> {
    let right = map.camera.right.as_dvec3();
    let up = map.camera.up.as_dvec3();
    let probe = (tip - centre).length().max(1e-3) * 0.1;
    let here = map.screen(tip)?;
    let along = map.screen(tip + right * probe)?;
    let pixels_per_mm = f64::from((along.0 - here.0).hypot(along.1 - here.1)) / probe;
    if pixels_per_mm < 1e-9 {
        return None;
    }
    // Screen y grows downwards, the camera's up vector upwards.
    let moved =
        right * (f64::from(travel.0) / pixels_per_mm) - up * (f64::from(travel.1) / pixels_per_mm);
    let direction = tip + moved - centre;
    (direction.length() > 1e-9).then_some(direction)
}

/// The point of the rough under `(x, y)` (logical pixels) and the normal of the face there, in the
/// rough frame. Only the model view picks. A mesh rough (a concave scan, a rough with
/// inclusions) is picked through its mesh, so a ray through a notch lands on the notch's wall.
fn pick_point(host: &Host, x: f32, y: f32) -> Option<(DVec3, DVec3)> {
    let ray = super::zoning_view::mesh_ray(host, x, y)?;
    let (planes, mesh) = {
        let session = host.session.borrow();
        (
            session.history.model.halfspaces().ok()?,
            session.history.model.mesh(),
        )
    };
    let convex = first_hit(&planes, ray.origin, ray.dir);
    // A concave rough is picked on its own surface: the convex solid would fill a notch.
    let (t, normal) = match mesh {
        Some(mesh) => mesh.first_entry_within(&planes, ray.origin, ray.dir, convex)?,
        None => convex?,
    };
    Some((ray.origin + ray.dir * t, normal))
}

/// The tip of the rough's axis under the point `cursor`, with the data it was found with: the
/// model is shown, the axis is set, the pointer is over the tip and no pick waits for a click.
fn tip_under(host: &Host, cursor: (f32, f32)) -> Option<(View, DVec3, DVec3)> {
    let (view, tip, centre, at) = tip_on_screen(host)?;
    let near = (at.0 - cursor.0).hypot(at.1 - cursor.1) <= HIT_RADIUS_PX;
    near.then_some((view, tip, centre))
}

/// The place of the handle in the view area, in logical pixels, while there is one to grab.
#[cfg(any(test, feature = "ui-harness"))]
pub(in crate::gui::rough_plan) fn handle_at(host: &Rc<Host>) -> Option<(f32, f32)> {
    tip_on_screen(host).map(|(_, _, _, at)| at)
}

/// Where the point `mm` of the rough frame is drawn in the view area, in logical pixels.
#[cfg(feature = "ui-harness")]
pub(in crate::gui::rough_plan) fn point_at(host: &Rc<Host>, mm: [f64; 3]) -> Option<(f32, f32)> {
    let (view, _, _) = view_data(host)?;
    let camera = camera_for(view.pose)?;
    let map = ViewMap {
        camera: &camera,
        size: view.pixels(),
        centre: view.frame.centre,
        scale: view.frame.scale,
    };
    map.screen(DVec3::from_array(mm))
}

/// The tip of the rough's axis where it is drawn: the view, the tip, the centre of the rough and
/// the tip's place in the picture. `None` while a pick waits, while a layout is shown, without
/// an axis, and before the view has a size.
fn tip_on_screen(host: &Host) -> Option<(View, DVec3, DVec3, (f32, f32))> {
    if !matches!(axis::pick_mode(host), PickMode::Off) {
        return None;
    }
    let (view, base, orientation) = view_data(host)?;
    if !view.model_shown {
        return None;
    }
    let (tip, _) = axis_ends(&base, &orientation?);
    let camera = camera_for(view.pose)?;
    let map = ViewMap {
        camera: &camera,
        size: view.pixels(),
        centre: view.frame.centre,
        scale: view.frame.scale,
    };
    let at = map.screen(tip)?;
    Some((view, tip, base.bounding_box_centre(), at))
}

/// The pointer moved over the image. Lights the handle under it and says what the view is to
/// show: the words of a pick that waits for a click, of the handle, or nothing of its own.
pub(in crate::gui::rough_plan) fn hover(host: &Rc<Host>, x: f32, y: f32) -> ToolHover {
    if LINK.with(|link| link.drag.is_some()) {
        return ToolHover::Dragging;
    }
    // No tip is under the pointer while a pick waits, so a lit handle goes dark.
    let over = (x >= 0.0 && y >= 0.0) && tip_under(host, (x, y)).is_some();
    let changed = LINK.with_mut(|link| {
        let changed = link.hot != over;
        link.hot = over;
        changed
    });
    if changed {
        request_render(host);
    }
    let pick = axis::pick_mode(host);
    if pick.is_on() && view_data(host).is_some_and(|(view, _, _)| view.model_shown) {
        return ToolHover::Hint(match pick {
            PickMode::Face => "Click a face of the rough to set the crystal axis along it",
            PickMode::EdgeFirst => "Click the first end of the edge",
            _ => "Click the second end of the edge",
        });
    }
    if over {
        ToolHover::Hint(HANDLE_HINT)
    } else {
        ToolHover::Free
    }
}

/// Whether the handle of the axis is drawn lit because the pointer is over it.
#[cfg(test)]
pub(super) fn handle_is_lit() -> bool {
    LINK.with(|link| link.hot)
}

/// What a click of a pick does: the axis it sets, or the pick that goes on. Both with the note
/// (and, for a pick that goes on, its level).
#[derive(Debug, PartialEq)]
enum PickAnswer {
    Axis(CrystalOrientation, &'static str),
    Wait(PickMode, &'static str, i32),
}

/// The answer to a click while `pick` waits. `hit` is the point and the normal under the
/// pointer, `None` beside the rough; `second` is the second axis to keep. `PickMode::Off` never
/// gets here: [`click`] has returned.
fn pick_answer(pick: PickMode, hit: Option<(DVec3, DVec3)>, second: Option<f64>) -> PickAnswer {
    let Some((point, normal)) = hit else {
        return PickAnswer::Wait(
            pick,
            "The click missed the rough. Click on the rough itself.",
            2,
        );
    };
    match pick {
        PickMode::Face => align_to_face(normal.to_array(), second).map_or(
            PickAnswer::Wait(
                PickMode::Face,
                "This place has no clear direction. Click another face.",
                2,
            ),
            |orientation| {
                PickAnswer::Axis(orientation, "The crystal axis follows the face you clicked.")
            },
        ),
        PickMode::Off | PickMode::EdgeFirst => PickAnswer::Wait(
            PickMode::EdgeSecond(point.to_array()),
            "Click the second end of the edge.",
            0,
        ),
        PickMode::EdgeSecond(first) => align_to_edge(first, point.to_array(), second).map_or(
            PickAnswer::Wait(
                PickMode::EdgeSecond(first),
                "The two ends are the same point. Click another point.",
                2,
            ),
            |orientation| {
                PickAnswer::Axis(orientation, "The crystal axis follows the line you clicked.")
            },
        ),
    }
}

/// A click at `(x, y)`: used up when a pick waits for it (it sets the axis along the face or the
/// edge clicked, or says there is nothing there).
pub(in crate::gui::rough_plan) fn click(host: &Rc<Host>, x: f32, y: f32) -> bool {
    let pick = axis::pick_mode(host);
    if !pick.is_on() {
        return false;
    }
    if plan_running(host) {
        return true;
    }
    if !view_data(host).is_some_and(|(view, _, _)| view.model_shown) {
        return false;
    }
    let second = host
        .session
        .borrow()
        .history
        .model
        .orientation
        .and_then(|orientation| orientation.second_turn_deg);
    match pick_answer(pick, pick_point(host, x, y), second) {
        PickAnswer::Axis(orientation, note) => {
            axis::apply_orientation(host, Some(orientation), Some((note.to_string(), 1)));
        }
        PickAnswer::Wait(next, note, level) => {
            host.session.borrow_mut().axis.note = Some((note.to_string(), level));
            axis::set_pick(host, next);
        }
    }
    true
}

/// Whether a plan runs: it works on a snapshot of the model, so no edit of the axis may reach
/// the session meanwhile (the lock the other model edits have, `on_idle_host`).
fn plan_running(host: &Host) -> bool {
    host.window.global::<RoughPlanModel>().get_running()
}

/// What a drag that starts now turns: nothing while a plan runs; else the axis when the
/// pointer is on its tip at `tip`, else the stone being turned by hand.
fn start_drag(running: bool, tip: Option<DVec3>, turning_stone: bool) -> Option<Drag> {
    if running {
        return None;
    }
    tip.map(|tip| Drag::Axis {
        tip,
        travel: (0.0, 0.0),
    })
    .or_else(|| turning_stone.then_some(Drag::Stone))
}

/// The pointer went down on the image at `at`: a drag that starts on the axis tip turns the
/// axis. While a stone is turned by hand, a drag in the result view turns the stone. Returns
/// whether the press landed on the handle, which it also does while a plan runs and no drag
/// starts.
pub(in crate::gui::rough_plan) fn drag_begin(host: &Rc<Host>, at: (f32, f32)) -> bool {
    let tip = tip_under(host, at).map(|(_, tip, _)| tip);
    let turning_stone = {
        let fit_shown = view_data(host).is_some_and(|(view, _, _)| !view.model_shown);
        fit_shown && axis::is_turning(host)
    };
    let start = start_drag(plan_running(host), tip, turning_stone);
    LINK.with_mut(|link| {
        link.hot = matches!(start, Some(Drag::Axis { .. }));
        link.drag = start;
    });
    tip.is_some()
}

/// The pointer moved by `(dx, dy)` with the button held. Returns whether a drag of the axis or of
/// a stone used it (the camera then stays where it is).
pub(in crate::gui::rough_plan) fn drag_move(host: &Rc<Host>, dx: f32, dy: f32) -> bool {
    let step = LINK.with_mut(|link| {
        link.drag.as_mut().map(|drag| {
            if let Drag::Axis { travel, .. } = drag {
                travel.0 += dx;
                travel.1 += dy;
            }
            *drag
        })
    });
    let Some(step) = step else {
        return false;
    };
    if plan_running(host) {
        // A plan started during the drag: the drag ends without editing.
        LINK.with_mut(|link| link.drag = None);
        return true;
    }
    let Some((view, base, orientation)) = view_data(host) else {
        return true;
    };
    let Some(camera) = camera_for(view.pose) else {
        return true;
    };
    match step {
        Drag::Stone => {
            let (right, up) = (camera.right.as_dvec3(), camera.up.as_dvec3());
            if let Some(result) = axis::turn(host, right, up, dx, dy) {
                axis_view::redraw_result(host, result);
            }
        }
        Drag::Axis { tip, travel } => {
            let map = ViewMap {
                camera: &camera,
                size: view.pixels(),
                centre: view.frame.centre,
                scale: view.frame.scale,
            };
            let second = orientation.and_then(|orientation| orientation.second_turn_deg);
            if let Some(direction) =
                dragged_direction(&map, base.bounding_box_centre(), tip, travel)
                && let Some(next) = align_to_face(direction.to_array(), second)
            {
                axis::set_live(host, next);
            }
        }
    }
    true
}

/// The button went up: a drag of the axis or of a stone ends and counts as one change.
pub(in crate::gui::rough_plan) fn drag_end(host: &Rc<Host>) {
    let ended = LINK.with_mut(|link| {
        link.hot = false;
        link.drag.take()
    });
    match ended {
        Some(Drag::Axis { .. }) => axis::finish_live(host),
        Some(Drag::Stone) => axis::finish_turn(host),
        None => return,
    }
    request_render(host);
}

/// The overlay of the line through `from` and `to` (rough frame) with an optional marker at `to`.
fn line_overlay(map: &ViewMap<'_>, from: DVec3, to: DVec3, marker: Option<bool>) -> Overlay {
    let mut overlay = Overlay::default();
    if let (Some(a), Some(b)) = (map.screen(from), map.screen(to)) {
        overlay.segments.push(Segment { from: a, to: b });
        if let Some(lit) = marker {
            overlay.markers.push(Marker { at: b, lit });
        }
    }
    overlay
}

/// Draws the rough's axis with its handle into a finished frame of the rough, while the rough is
/// still the scene shown. The lines through the stones of a result come with its frame.
pub(in crate::gui::rough_plan) fn draw_overlay(host: &Host, pixels: &mut Pixels) {
    let Some((view, base, Some(orientation))) = view_data(host) else {
        return;
    };
    if !view.model_shown {
        return;
    }
    let Some(camera) = camera_for(view.pose) else {
        return;
    };
    let map = ViewMap {
        camera: &camera,
        size: view.pixels(),
        centre: view.frame.centre,
        scale: view.frame.scale,
    };
    let (width, height) = (pixels.width(), pixels.height());
    let scale = width as f32 / view.size.0;
    let (tip, tail) = axis_ends(&base, &orientation);
    let lit = LINK.with(|link| link.hot || link.drag.is_some());
    let overlay = line_overlay(&map, tail, tip, Some(lit));
    draw_handles(
        pixels.make_mut_bytes(),
        width,
        height,
        &overlay,
        AXIS_COLOUR,
        scale,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::rough_planner::view::renderer::reset_pose;

    #[test]
    fn a_stone_axis_runs_through_its_centre_along_the_crystal_axis() {
        use pleochroma_cut_core::rough_plan::saved::fixtures::sample_layout;

        let mut layout = sample_layout();
        layout.stones.truncate(2);
        layout.stones[0].stone_size_mm = [3.0, 2.0, 1.0];
        layout.stones[0].pose.center_mm = [2.0, 2.0, 2.0];
        layout.stones[1].stone_size_mm = [1.0; 3];
        layout.stones[1].pose.center_mm = [5.0, 0.0, 0.0];
        let orientation = CrystalOrientation::from_angles(0.0, 0.0, None);
        let base = RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        };
        let axes = stone_axes(&layout, &orientation, base);
        let expected = [
            [DVec3::new(2.0, -0.1, 2.0), DVec3::new(2.0, 4.1, 2.0)],
            [DVec3::new(5.0, -0.7, 0.0), DVec3::new(5.0, 0.7, 0.0)],
        ];
        assert_eq!(axes.lines.len(), expected.len());
        for ([a, b], [low, high]) in axes.lines.iter().zip(expected) {
            let close = |x: DVec3, y: DVec3| (x - y).length() < 1e-9;
            assert!(
                (close(*a, low) && close(*b, high)) || (close(*a, high) && close(*b, low)),
                "{a:?} {b:?}"
            );
        }
        assert_eq!(axes.base, base);
        layout.stones.clear();
        assert_eq!(stone_axes(&layout, &orientation, base).lines, [] as [[glam::DVec3; 2]; 0]);
    }

    #[test]
    fn every_click_of_a_pick_has_an_answer() {
        const MISSED: &str = "The click missed the rough. Click on the rough itself.";
        let up = DVec3::Y;
        let p = DVec3::new(1.0, 2.0, 3.0);
        let q = DVec3::new(1.0, 8.0, 3.0);
        for pick in [
            PickMode::Face,
            PickMode::EdgeFirst,
            PickMode::EdgeSecond(p.to_array()),
        ] {
            assert_eq!(
                pick_answer(pick, None, None),
                PickAnswer::Wait(pick, MISSED, 2)
            );
        }
        let PickAnswer::Axis(face, note) =
            pick_answer(PickMode::Face, Some((p, up)), Some(30.0))
        else {
            panic!("a face with a direction sets the axis");
        };
        assert!(face.axis.tilt_deg().abs() < 1e-9);
        assert_eq!(face.second_turn_deg, Some(30.0));
        assert_eq!(note, "The crystal axis follows the face you clicked.");
        assert_eq!(
            pick_answer(PickMode::Face, Some((p, DVec3::ZERO)), None),
            PickAnswer::Wait(
                PickMode::Face,
                "This place has no clear direction. Click another face.",
                2
            )
        );
        assert_eq!(
            pick_answer(PickMode::EdgeFirst, Some((p, up)), None),
            PickAnswer::Wait(
                PickMode::EdgeSecond(p.to_array()),
                "Click the second end of the edge.",
                0
            )
        );
        let second = PickMode::EdgeSecond(p.to_array());
        let PickAnswer::Axis(line, note) = pick_answer(second, Some((q, up)), None) else {
            panic!("two ends set the axis");
        };
        assert!(line.axis.tilt_deg().abs() < 1e-9);
        assert_eq!(note, "The crystal axis follows the line you clicked.");
        assert_eq!(
            pick_answer(second, Some((p, up)), None),
            PickAnswer::Wait(
                second,
                "The two ends are the same point. Click another point.",
                2
            )
        );
    }

    /// No drag of the axis or of a stone starts while a plan runs.
    #[test]
    fn no_drag_starts_while_a_plan_runs() {
        let tip = Some(DVec3::X);
        assert!(start_drag(true, tip, true).is_none());
        assert!(matches!(
            start_drag(false, tip, true),
            Some(Drag::Axis { .. })
        ));
        assert!(matches!(start_drag(false, None, true), Some(Drag::Stone)));
        assert!(start_drag(false, None, false).is_none());
    }

    #[test]
    fn dragging_the_tip_to_the_right_turns_the_axis_toward_the_cameras_right() {
        let camera = camera_for(reset_pose(1.5)).expect("the reset pose is a valid camera");
        let map = ViewMap {
            camera: &camera,
            size: (800, 600),
            centre: DVec3::ZERO,
            scale: 0.1,
        };
        let centre = DVec3::ZERO;
        let tip = DVec3::new(0.0, 8.0, 0.0);
        let right = camera.right.as_dvec3();
        let same = dragged_direction(&map, centre, tip, (0.0, 0.0)).expect("a direction");
        assert!((same.normalize() - DVec3::Y).length() < 1e-6, "{same:?}");
        let moved = dragged_direction(&map, centre, tip, (80.0, 0.0)).expect("a direction");
        assert!(moved.normalize().dot(right) > 0.0, "{moved:?}");
        let other = dragged_direction(&map, centre, tip, (-80.0, 0.0)).expect("a direction");
        assert!(other.normalize().dot(right) < 0.0, "{other:?}");
    }
}
