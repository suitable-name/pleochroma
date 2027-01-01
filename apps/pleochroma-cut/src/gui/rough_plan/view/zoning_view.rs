//! The Rough color wizard's reach into the rough view: colored result
//! previews, the zone handles drawn on the model view and dragged with the mouse, and the
//! polished-window brush on the mesh.
//!
//! Glue to the planner's private state. The logic lives in `gui::rough_colour` and is tested
//! there (`preview`, `handles`, `mesh_paint`, `zone_link`, `wizard::state`); this module's own
//! tests (`tests`) cover the color preparation of a result.
//!
//! * **Previews.** A result's scene is built from the effective layout (the cutter's and the
//!   wizard's poses) and its stones colored by the plan's rough color ([`stone_colours_of`],
//!   [`ColourJob`]); the builder and the thumbnail threads call [`stone_colours_of`] and the
//!   scene applies the colors (`FitScene::apply_stone_colours`).
//! * **Handles.** While the model view is shown and the wizard has a zone selected on its Fit
//!   step, the zone's handles are drawn into every frame ([`draw_overlay`]), the pointer lights
//!   the handle under it ([`hover`]), and a drag that starts on a handle edits the zone instead of
//!   orbiting the camera ([`drag_begin`], [`drag_move`], [`drag_end`]). The edits go to the wizard
//!   (`zone_link`), which applies them through `apply_with_locks` and counts the whole drag as
//!   one undo step.
//! * **Brush.** A click while the wizard paints polished windows becomes a ray in the rough's
//!   frame ([`mesh_ray`]); the wizard finds the triangles under it.

use super::{interaction::ToolHover, mesh_library::MeshLibrary, render::Pixels, request_render};
use crate::{
    RoughPlanModel,
    gui::{
        rough_colour::{
            handles::{
                HIT_RADIUS_PX, Handle, ViewMap, drag_edit, draw_overlay as draw_handles, overlay,
                pick_handle,
            },
            mesh_paint::MeshRay,
            preview::{PreviewInputs, stone_colours},
            zone_link::{self, MeshClick},
        },
        rough_plan::{format::effective_id, host::Host, run::DesignStatus},
    },
};
use pleochroma_cut_core::rough_plan::{RoughLayout, zoned_plan::DesignPlacement};
use pleochroma_editor::rough_planner::view::{
    design_mesh::MeshSource,
    renderer::camera_for,
    scene::{SceneKind, WorldFrame, rescaled_pose},
};
use pleochroma_solid::preview::CameraPose;
use slint::ComponentHandle;
use std::{borrow::Cow, cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

#[cfg(test)]
mod tests;

/// What a result's scene needs to show the plan's color: the plan's inputs and the designs'
/// statuses.
#[derive(Debug, Clone)]
pub(in crate::gui::rough_plan) struct ColourJob {
    /// The plan's rough color and its host material.
    pub(in crate::gui::rough_plan) inputs: Arc<PreviewInputs>,
    pub(in crate::gui::rough_plan) designs: BTreeMap<i64, DesignStatus>,
}

/// The color of each stone of a result (`None` keeps the palette color). `layout` is the
/// effective layout (`axis_view::drawn_layout`: the planner's and the wizard's poses are in it
/// already, never applied a second time here); the colors come from the plan's rough color,
/// read at the pose and scale the stone is DRAWN at: a design that changed since the plan is
/// scaled to the recorded width before it is colored, as the scene does. Empty without a job.
/// Runs on the builder and thumbnail threads; it reads the design placements from `meshes`.
#[must_use]
pub(in crate::gui::rough_plan) fn stone_colours_of(
    layout: &RoughLayout,
    job: Option<&ColourJob>,
    meshes: &MeshLibrary,
) -> Vec<Option<[u8; 3]>> {
    let Some(job) = job else {
        return Vec::new();
    };
    let posed = coloured_layout(layout, &job.designs, meshes);
    let placements: RefCell<BTreeMap<i64, Option<DesignPlacement>>> = RefCell::default();
    let heights: RefCell<BTreeMap<i64, Option<f64>>> = RefCell::default();
    stone_colours(
        &job.inputs,
        &posed,
        &|entry_id| {
            *placements.borrow_mut().entry(entry_id).or_insert_with(|| {
                effective_id(&job.designs, entry_id).and_then(|id| meshes.placement(id))
            })
        },
        &|entry_id| {
            *heights.borrow_mut().entry(entry_id).or_insert_with(|| {
                effective_id(&job.designs, entry_id).and_then(|id| meshes.height_units(id))
            })
        },
    )
}

/// `layout` with the stones of a changed or title-matched design at the scale the scene draws
/// them at (`scene::rescaled_pose`, which is idempotent, so the scene's own rescale of the
/// returned layout's original changes nothing): the colors are computed from what is drawn.
/// The layout is copied only when a stone is rescaled.
fn coloured_layout<'a>(
    layout: &'a RoughLayout,
    designs: &BTreeMap<i64, DesignStatus>,
    meshes: &dyn MeshSource,
) -> Cow<'a, RoughLayout> {
    let mut scaled = Cow::Borrowed(layout);
    for (index, stone) in layout.stones.iter().enumerate() {
        if matches!(
            designs.get(&stone.entry_id),
            Some(DesignStatus::Changed | DesignStatus::MatchedByTitle { .. })
        ) && let Some(id) = effective_id(designs, stone.entry_id)
            && let Ok(design) = meshes.mesh(id)
        {
            scaled.to_mut().stones[index].pose = rescaled_pose(stone, design.caliper_width()).0;
        }
    }
    scaled
}

/// Where the pointer is, which handle is lit and which is dragged.
#[derive(Default)]
struct Link {
    /// The handle the pointer is over or drags, as an index into the wizard's handle list.
    hot: Option<usize>,
    /// The handle drag under way.
    drag: Option<ActiveDrag>,
}

/// A handle drag: the handle as it was when the pointer went down (the mapping from pixels to the
/// parameter stays fixed for the whole drag) and how far the pointer has travelled since.
struct ActiveDrag {
    handle: Handle,
    travel: (f32, f32),
}

crate::gui::window_local::window_local! {
    static LINK: Link, holds: |_| false;
}

/// What the camera, the frame and the size of the model view are, copied out of the session.
#[derive(Clone, Copy)]
struct ViewData {
    pose: CameraPose,
    size: (f32, f32),
    frame: WorldFrame,
}

impl ViewData {
    /// The view size in whole pixels (`view_data` rejects sizes <= 0; the cast saturates).
    fn pixels(&self) -> (u32, u32) {
        (
            pleochroma::cast::f32_to_u32(self.size.0.round()),
            pleochroma::cast::f32_to_u32(self.size.1.round()),
        )
    }
}

/// The model view's camera and frame, or `None` while another scene is shown or the view has no
/// size yet. The borrow of the session ends here.
fn view_data(host: &Host) -> Option<ViewData> {
    let session = host.session.borrow();
    let view = &session.view;
    if !matches!(
        view.scene.as_deref().map(|scene| &scene.kind),
        Some(SceneKind::Model(_))
    ) || view.view_size.0 <= 0.0
        || view.view_size.1 <= 0.0
    {
        return None;
    }
    Some(ViewData {
        // The camera of the picture on screen: the handles are drawn on it and picked in it.
        pose: view.display_pose(),
        size: view.view_size,
        frame: WorldFrame::for_base(&session.history.model.base),
    })
}

/// The handle under the point `cursor` (logical pixels), with the data it was found with.
fn handle_under(host: &Host, cursor: (f32, f32)) -> Option<(usize, Vec<Handle>)> {
    let data = view_data(host)?;
    let set = zone_link::current_handles()?;
    let camera = camera_for(data.pose)?;
    let map = ViewMap {
        camera: &camera,
        size: data.pixels(),
        centre: data.frame.centre,
        scale: data.frame.scale,
    };
    let index = pick_handle(&map, &set.handles, cursor, HIT_RADIUS_PX)?;
    Some((index, set.handles))
}

/// The pointer moved over the image. Lights the handle under it and says what the view is to
/// show for it.
pub(in crate::gui::rough_plan) fn hover(host: &Rc<Host>, x: f32, y: f32) -> ToolHover {
    if LINK.with(|link| link.drag.is_some()) {
        return ToolHover::Dragging;
    }
    let found = (x >= 0.0 && y >= 0.0)
        .then(|| handle_under(host, (x, y)))
        .flatten();
    let lit = found.as_ref().map(|(index, _)| *index);
    let changed = LINK.with_mut(|link| {
        let changed = link.hot != lit;
        link.hot = lit;
        changed
    });
    if changed {
        request_render(host);
    }
    found.map_or(ToolHover::Free, |(index, handles)| {
        ToolHover::Hint(handles[index].kind.hint())
    })
}

/// Takes the wizard's answer to a click on the rough: a refusal is written into the view's hint,
/// the line that shows the refusals of a drag. Returns whether the click is used up.
fn take_mesh_click(model: &RoughPlanModel<'_>, click: MeshClick) -> bool {
    if let Some(reason) = click.refusal() {
        model.set_view_hint(reason.into());
    }
    click.is_used()
}

/// A click at `(x, y)` while the wizard paints polished windows: used up whether it lands on
/// the mesh or misses it. `false` while nothing is painted.
pub(in crate::gui::rough_plan) fn paint_click(host: &Rc<Host>, x: f32, y: f32) -> bool {
    mesh_ray(host, x, y).is_some_and(|ray| {
        take_mesh_click(
            &host.window.global::<RoughPlanModel>(),
            zone_link::mesh_click(&ray),
        )
    })
}

/// The point `(x, y)` (logical pixels) of the model view as a ray in the rough's frame, mm.
///
/// The view's world is the rough's frame with its bounding-box centre at the origin, scaled so
/// half the box diagonal is one unit (`WorldFrame`), so the ray is the camera's ray moved and
/// scaled back.
pub(in crate::gui::rough_plan) fn mesh_ray(host: &Host, x: f32, y: f32) -> Option<MeshRay> {
    let data = view_data(host)?;
    let ray = camera_for(data.pose)?.generate_ray(x, y, data.size.0, data.size.1, 0.0, 0.0);
    Some(MeshRay {
        origin: ray.origin.as_dvec3() / data.frame.scale + data.frame.centre,
        dir: ray.dir.as_dvec3(),
    })
}

/// Starts the wizard's side of a handle drag. `false`: the wizard refused, and the view's hint
/// says why.
fn begin_wizard_drag(model: &RoughPlanModel<'_>) -> bool {
    match zone_link::drag_begin() {
        Ok(()) => true,
        Err(sentence) => {
            model.set_view_hint(sentence.into());
            false
        }
    }
}

/// The pointer went down on the image at `at`: a drag that starts on a handle edits the zone.
/// Returns whether the press landed on a handle.
pub(in crate::gui::rough_plan) fn drag_begin(host: &Rc<Host>, at: (f32, f32)) -> bool {
    let Some((index, handles)) = handle_under(host, at) else {
        return false;
    };
    if !begin_wizard_drag(&host.window.global::<RoughPlanModel>()) {
        return false;
    }
    LINK.with_mut(|link| {
        link.hot = Some(index);
        link.drag = Some(ActiveDrag {
            handle: handles[index],
            travel: (0.0, 0.0),
        });
    });
    true
}

/// The pointer moved by `(dx, dy)` with the button held.
///
/// Returns whether a handle drag used it (the camera then stays where it is).
pub(in crate::gui::rough_plan) fn drag_move(host: &Rc<Host>, dx: f32, dy: f32) -> bool {
    let step = LINK.with_mut(|link| {
        link.drag.as_mut().map(|drag| {
            drag.travel.0 += dx;
            drag.travel.1 += dy;
            (drag.handle, drag.travel)
        })
    });
    let Some((handle, travel)) = step else {
        return false;
    };
    let Some(data) = view_data(host) else {
        return true;
    };
    let Some(camera) = camera_for(data.pose) else {
        return true;
    };
    let map = ViewMap {
        camera: &camera,
        size: data.pixels(),
        centre: data.frame.centre,
        scale: data.frame.scale,
    };
    if let Some(edit) = drag_edit(&map, &handle, (0.0, 0.0), travel)
        && let Err(message) = zone_link::drag_to(&edit)
    {
        host.window
            .global::<RoughPlanModel>()
            .set_view_hint(message.into());
    }
    true
}

/// The button went up: a handle drag ends and counts as one change of the zones.
pub(in crate::gui::rough_plan) fn drag_end(host: &Rc<Host>) {
    let ended = LINK.with_mut(|link| {
        link.hot = None;
        link.drag.take().is_some()
    });
    if ended {
        // Whether the zones changed does not matter here: the view is redrawn either way.
        let _ = zone_link::drag_end();
        request_render(host);
    }
}

/// Draws the handles of the wizard's selected zone into a finished frame of the model view.
pub(in crate::gui::rough_plan) fn draw_overlay(host: &Host, pixels: &mut Pixels) {
    let Some(data) = view_data(host) else {
        return;
    };
    let Some(set) = zone_link::current_handles() else {
        return;
    };
    let Some(camera) = camera_for(data.pose) else {
        return;
    };
    let map = ViewMap {
        camera: &camera,
        size: data.pixels(),
        centre: data.frame.centre,
        scale: data.frame.scale,
    };
    let lit = LINK.with(|link| link.hot);
    let drawn = overlay(&map, &set.handles, lit);
    let (width, height) = (pixels.width(), pixels.height());
    let scale = width as f32 / data.size.0;
    draw_handles(
        pixels.make_mut_bytes(),
        width,
        height,
        &drawn,
        set.colour,
        scale,
    );
}

/// The frame is drawn again (the zones changed in the wizard).
pub(in crate::gui::rough_plan) fn redraw(host: &Rc<Host>) {
    request_render(host);
}
