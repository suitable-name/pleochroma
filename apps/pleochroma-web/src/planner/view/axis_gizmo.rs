//! The Crystal Axis in the browser's planner 3D view: hovering and dragging its tip, picking a
//! face or the ends of an edge, and what the overlay draws into every finished frame.
//!
//! - **Picking.** While Align to Face or Align to Edge waits for a click (`PickMode`), a click
//!   on the rough finds the face or the point under it (a ray against the rough's planes) and
//!   sets the axis. The click is used up: it does not add a cut.
//! - **Turning.** A drag that starts on the tip turns the axis, live, and counts as one undo
//!   step when the button goes up. A stone turned by hand (Free Orientation) is turned by a
//!   drag in the result view instead of the camera.
//! - **Drawing.** With the model shown, the axis is a line through the rough with a handle at
//!   its tip. With a result shown, a short line through every stone of the result shows the axis
//!   the stones were planned with (`super::axis_draw`).

use super::{axis_draw, redraw, with_view};
use crate::{
    AppWindow, RoughPlanModel,
    app::Ctx,
    planner::{axis, with_state},
};
use glam::DVec3;
use pleochroma::cast::f32_to_u32;
use pleochroma_cut_core::{
    crystal_axis::CrystalOrientation,
    rough_plan::{RoughBase, orientation::align_to_face},
};
use pleochroma_editor::rough_planner::{
    axis::state::PickMode,
    view::{
        axis_gizmo::{axis_ends, first_hit},
        pointer_look::ToolHover,
        renderer::camera_for,
        scene::WorldFrame,
    },
};
use pleochroma_solid::{preview::CameraPose, raster::project_point};
use slint::ComponentHandle;
use std::cell::RefCell;

/// How close, in logical pixels, the pointer must be to the axis tip to grab it.
pub(super) const HIT_RADIUS_PX: f32 = 9.0;

/// The hint over the axis handle.
const HANDLE_HINT: &str = "Drag to turn the crystal axis";

/// What a drag started on.
#[derive(Debug, Clone, Copy)]
pub(super) enum Drag {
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

thread_local! {
    static LINK: RefCell<Link> = RefCell::new(Link::default());
}

/// What the camera, the frame and the size of the view are, and which scene is shown.
#[derive(Clone, Copy)]
pub(super) struct View {
    pub(super) pose: CameraPose,
    /// The logical image area.
    pub(super) size: (f32, f32),
    pub(super) frame: WorldFrame,
    /// The rough is shown (not a result).
    pub(super) model_shown: bool,
}

impl View {
    /// The view size in whole pixels.
    pub(super) fn pixels(&self) -> (u32, u32) {
        (
            f32_to_u32(self.size.0.round()),
            f32_to_u32(self.size.1.round()),
        )
    }
}

/// The view's camera and size, and the map from the rough frame (mm) to the view's world units:
/// `world = (mm - centre) * scale`.
pub(super) struct ViewMap<'a> {
    pub(super) camera: &'a pleochroma::optics::raytracer::Camera,
    pub(super) size: (u32, u32),
    pub(super) centre: DVec3,
    pub(super) scale: f64,
}

impl ViewMap<'_> {
    /// The screen position of a point of the rough frame, `None` behind the camera.
    pub(super) fn screen(&self, mm: DVec3) -> Option<(f32, f32)> {
        let world = ((mm - self.centre) * self.scale).as_vec3();
        project_point(self.camera, world, self.size.0, self.size.1).map(|p| (p.0, p.1))
    }
}

/// The view of the scene on screen, the rough it shows and its orientation, `None` while
/// nothing is shown or the view has no size yet.
pub(super) fn view_data() -> Option<(View, RoughBase, Option<CrystalOrientation>)> {
    let (pose, area, model_shown, fit_shown) = with_view(|page| {
        (
            page.display_pose(),
            page.area,
            page.model_shown(),
            page.fit_result.is_some(),
        )
    });
    if !(area.0 > 0.0 && area.1 > 0.0) || (!model_shown && !fit_shown) {
        return None;
    }
    let (base, orientation) = with_state(|state| {
        if model_shown {
            Some((state.history.model.base, state.history.model.orientation))
        } else {
            let plan = state.shown.as_ref()?;
            Some((plan.model.base, plan.model.orientation))
        }
    })?;
    Some((
        View {
            pose,
            size: area,
            frame: WorldFrame::for_base(&base),
            model_shown,
        },
        base,
        orientation,
    ))
}

/// The axis direction from the centre `centre` to the tip's new place, after the tip at `tip`
/// was dragged. `None` when the map is degenerate or the tip lands on the centre.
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

/// The point of the rough under `(x, y)` (logical pixels) and the normal of the face there, in
/// the rough frame. Only the model view picks. A mesh rough is picked through its mesh, so a
/// ray through a notch lands on the notch's wall.
fn pick_point(view: &View, x: f32, y: f32) -> Option<(DVec3, DVec3)> {
    let camera = camera_for(view.pose)?;
    let ray = camera.generate_ray(x, y, view.size.0, view.size.1, 0.0, 0.0);
    let origin = ray.origin.as_dvec3() / view.frame.scale + view.frame.centre;
    let dir = ray.dir.as_dvec3();
    let (planes, mesh) = with_state(|state| {
        let model = &state.history.model;
        Some((model.halfspaces().ok()?, model.mesh()))
    })?;
    let convex = first_hit(&planes, origin, dir);
    // A concave rough is picked on its own surface: the convex solid would fill a notch.
    let (t, normal) = match mesh {
        Some(mesh) => mesh.first_entry_within(&planes, origin, dir, convex)?,
        None => convex?,
    };
    Some((origin + dir * t, normal))
}

/// The tip of the rough's axis under the point `cursor`, with the data it was found with: the
/// model is shown, the axis is set, the pointer is over the tip and no pick waits for a click.
fn tip_under(cursor: (f32, f32)) -> Option<(View, DVec3, DVec3)> {
    if axis::pick_mode() != PickMode::Off {
        return None;
    }
    let (view, base, orientation) = view_data()?;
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
    let near = (at.0 - cursor.0).hypot(at.1 - cursor.1) <= HIT_RADIUS_PX;
    near.then_some((view, tip, base.bounding_box_centre()))
}

/// The pointer moved over the image. Lights the handle under it and answers what the handle and a
/// waiting pick say about that point.
pub(super) fn hover(ui: &AppWindow, x: f32, y: f32) -> ToolHover {
    if LINK.with(|link| link.borrow().drag.is_some()) {
        return ToolHover::Dragging;
    }
    // `tip_under` answers nothing while a pick waits, so a lit handle goes dark then.
    let over = (x >= 0.0 && y >= 0.0) && tip_under((x, y)).is_some();
    let changed = LINK.with(|link| {
        let mut link = link.borrow_mut();
        let changed = link.hot != over;
        link.hot = over;
        changed
    });
    if changed {
        redraw(ui);
    }
    let pick = axis::pick_mode();
    if pick.is_on() && view_data().is_some_and(|(view, _, _)| view.model_shown) {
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

/// A click at `(x, y)`: used up when a pick waits for it (it sets the axis along the face or the
/// edge clicked, or says there is nothing there).
pub(super) fn click(ctx: &Ctx, ui: &AppWindow, x: f32, y: f32) -> bool {
    let pick = axis::pick_mode();
    if !pick.is_on() {
        return false;
    }
    if ui.global::<RoughPlanModel>().get_running() {
        return true;
    }
    let Some((view, _, _)) = view_data() else {
        return false;
    };
    if !view.model_shown {
        return false;
    }
    let second = axis::current_second();
    let Some((point, normal)) = pick_point(&view, x, y) else {
        axis::set_note(
            ctx,
            Some((
                "The click missed the rough. Click on the rough itself.".to_string(),
                2,
            )),
        );
        axis::set_pick(ctx, pick);
        return true;
    };
    match pick {
        PickMode::Face => {
            if !axis::apply_face(
                ctx,
                normal.to_array(),
                second,
                ("The crystal axis follows the face you clicked.", 1),
            ) {
                axis::set_pick(ctx, PickMode::Face);
            }
        }
        PickMode::EdgeFirst => {
            axis::set_note(
                ctx,
                Some(("Click the second end of the edge.".to_string(), 0)),
            );
            axis::set_pick(ctx, PickMode::EdgeSecond(point.to_array()));
        }
        PickMode::EdgeSecond(first) => {
            if !axis::apply_edge(
                ctx,
                first,
                point.to_array(),
                second,
                ("The crystal axis follows the line you clicked.", 1),
            ) {
                axis::set_note(
                    ctx,
                    Some((
                        "The two ends are the same point. Click another point.".to_string(),
                        2,
                    )),
                );
                axis::set_pick(ctx, PickMode::EdgeSecond(first));
            }
        }
        PickMode::Off => {}
    }
    true
}

/// What a drag that starts now turns: nothing while a plan runs; else the axis when the pointer
/// is on its tip at `tip`, else the stone being turned by hand.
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

/// The pointer went down on the image: a drag that starts on the axis tip turns the axis. While
/// a stone is turned by hand, a drag in the result view turns the stone. Returns whether the
/// drag belongs to the axis or the stone (the camera then stays where it is).
pub(super) fn drag_begin(ui: &AppWindow, x: f32, y: f32) -> bool {
    let tip = tip_under((x, y)).map(|(_, tip, _)| tip);
    let turning_stone = {
        let fit_shown = view_data().is_some_and(|(view, _, _)| !view.model_shown);
        fit_shown && axis::is_turning()
    };
    let running = ui.global::<RoughPlanModel>().get_running();
    let start = start_drag(running, tip, turning_stone);
    LINK.with(|link| {
        let mut link = link.borrow_mut();
        link.hot = matches!(start, Some(Drag::Axis { .. }));
        link.drag = start;
    });
    start.is_some()
}

/// Whether a drag of the axis or of a stone is under way.
pub(super) fn drag_active() -> bool {
    LINK.with(|link| link.borrow().drag.is_some())
}

/// The pointer moved by `(dx, dy)` with the button held. Returns whether a drag of the axis or of
/// a stone used it (the camera then stays where it is).
pub(super) fn drag_move(ctx: &Ctx, ui: &AppWindow, dx: f32, dy: f32) -> bool {
    let step = LINK.with(|link| {
        let mut link = link.borrow_mut();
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
    if ui.global::<RoughPlanModel>().get_running() {
        // A plan started during the drag: the drag ends without editing.
        LINK.with(|link| link.borrow_mut().drag = None);
        return true;
    }
    let Some((view, base, orientation)) = view_data() else {
        return true;
    };
    let Some(camera) = camera_for(view.pose) else {
        return true;
    };
    match step {
        Drag::Stone => {
            let (right, up) = (camera.right.as_dvec3(), camera.up.as_dvec3());
            if let Some(result) = axis::turn_stone(ctx, right, up, dx, dy) {
                super::redraw_result(ctx, result);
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
                axis::set_live(ctx, next);
            }
        }
    }
    true
}

/// The button went up: a drag of the axis or of a stone ends and counts as one change.
pub(super) fn drag_end(ctx: &Ctx, ui: &AppWindow) {
    let ended = LINK.with(|link| {
        let mut link = link.borrow_mut();
        link.hot = false;
        link.drag.take()
    });
    match ended {
        Some(Drag::Axis { .. }) => axis::finish_live(ctx),
        Some(Drag::Stone) => axis::finish_turn(ctx),
        None => return,
    }
    redraw(ui);
}

/// Draws the Crystal Axis into a finished frame: the rough's axis with its handle while the
/// model is shown, a line through every stone while a result is.
pub(super) fn draw_frame(
    frame: &mut pleochroma_editor::rough_planner::view::renderer::ViewFrame,
    meta: &pleochroma_editor::rough_planner::view::renderer::FrameMeta,
    model_shown: bool,
    fit_result: Option<usize>,
) {
    axis_draw::draw(frame, meta, model_shown, fit_result);
}

/// Whether the axis handle is lit by the pointer or a drag.
pub(super) fn lit() -> bool {
    LINK.with(|link| {
        let link = link.borrow();
        link.hot || link.drag.is_some()
    })
}
