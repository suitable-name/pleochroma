//! The 3D view of the browser's Rough Planner: the picture, the camera, pointer picking and the
//! view buttons.
//!
//! The view draws on the page thread with the shared renderer
//! (`pleochroma_editor::rough_planner::view`), which the desktop window runs on its render
//! thread. Every frame is drawn at the window's scale factor, halved while the view is being
//! moved; a 120 ms idle timer redraws at full size once the pointer or the wheel rests.
//!
//! The pointer reaches this module through `RoughPlanModel.view-pointer(kind, x, y, buttons)`
//! from `ui/planner/fit_view.slint`; the arrow keys, Plus, Minus and Home arrive through the
//! screen's `view-orbit`, `view-zoom`, `view-drag-begin`, `view-drag-end` and `view-preset`
//! callbacks, and the view buttons through `view-preset`. The rules of every step (the poses,
//! the half-size rule, clicking a block edge or corner, Face from View, the double-click reset)
//! are the editor crate's `rough_planner::view::camera` and `picking` functions, so the browser
//! and the planner window behave the same.
//!
//! Model mode draws the rough of the last readout (`ShapeState::readout`): its mesh, its
//! inclusion shells and its scan layers. Result mode draws the fit scene of a selected layout:
//! its stones from the design meshes of `RoughJob::DesignMeshes`, the rough outline and the
//! saw pieces, built by `scene::build_fit_scene` when those meshes arrive. Until then the model
//! stays on screen, as the planner window keeps the model view while a result scene is built.
//!
//! - [`pointer`]: the camera drag, the wheel, the view buttons, the keys and the idle timer.
//! - [`hover`]: what is under the pointer: picking, the hint strip and the tooltip.
//! - [`click`]: clicking a cut, adding the cut a pick asked for, and result selection.
//! - [`scan_overlay`]: the scan's layers drawn into the finished frame.
//! - [`axis_gizmo`]: the Crystal Axis handle, its picks and drags, and the axis overlay drawn
//!   into every frame.

mod axis_draw;
mod axis_gizmo;
mod click;
mod hover;
mod pointer;
mod results_mesh;
mod scan_overlay;

use super::{settle::settle_or_say, with_state};
use crate::{AppWindow, RoughPlanModel, app::Ctx};
pub(in crate::planner) use click::show_place;
use click::{click_at, double_click, legend_picked, select_group, select_result};
pub(super) use hover::click_meaning_changed;
use hover::hover_at;
use pleochroma::cast::f32_to_u32;
use pleochroma_cut_core::rough_plan::{
    RoughLayout, readout::Readout, saved::staleness::DesignStatus,
};
use pleochroma_editor::{
    guide::viewing_events::{ROUGH_CUT_PLAN_OPENED, ROUGH_DESIGN_SELECTED, ROUGH_RESULT_SELECTED},
    rough_planner::{
        results::stone_draws,
        view::{
            camera::{ClickAdds, Picked, ToolClick, drag_scale},
            design_mesh::DesignMesh,
            renderer::{
                CutFaces, FrameMeta, Hover, RenderOptions, RenderRequest, ViewFrame, ViewRenderer,
                reset_pose,
            },
            scene::{
                FitInputs, ModelScene, RoughMesh, Scene, SceneKind, StoneDraw, build_fit_scene,
            },
        },
    },
};
use pleochroma_solid::preview::{CameraPose, camera::OrbitDrag};
use pointer::{drag_begin, drag_end, on_pointer, orbit, preset, resized, zoom};
use results_mesh::{ResultMeshes, overlay_snapshot};
pub(super) use results_mesh::{
    design_meshes_failed, design_meshes_ready, fit_changed, redraw_now, redraw_result,
    results_changed, show_rough,
};
use scan_overlay::ScanOverlay;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Timer};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc, time::Duration};

/// The hint over a facet while Face from View is armed.
const FACE_HINT: &str = "Click to cut this face flat";

/// The hint over the model while a plan runs and the model cannot be edited.
const LOCKED_HINT: &str = "Editing is locked while planning";

/// How long the pointer or the wheel must rest before the full-size frame is drawn.
const IDLE_QUIET: Duration = Duration::from_millis(120);

/// The longest edge of a frame in pixels, whatever the display scale.
const MAX_FRAME_EDGE: f32 = 1600.0;

/// The delay after a click that asks for a cut, the shared rule's double-click interval in
/// milliseconds.
const CLICK_DELAY: Duration = Duration::from_millis(500);

/// The pointer kinds `RoughPlanModel.view-pointer` sends (see `ui/planner/fit_view.slint`).
const POINTER_PRESS: i32 = 0;
const POINTER_MOVE: i32 = 1;
const POINTER_RELEASE: i32 = 2;
const POINTER_SCROLL: i32 = 3;
const POINTER_DOUBLE_CLICK: i32 = 4;
const POINTER_LEAVE: i32 = 5;

/// What the view's tooltip shows: its title, lines and dot color.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tip {
    /// The bold first line.
    title: String,
    /// The lines under it.
    lines: Vec<String>,
    /// The dot's color: the accent for the rough model.
    color: [u8; 3],
}

/// The rough solid the current model scene was built from: an unchanged readout (same model,
/// same mesh and inclusion allocations) keeps the scene it has.
struct BuiltScene {
    model: pleochroma_cut_core::rough_plan::RoughModel,
    mesh: Arc<pleochroma::geometry::stone_metrics::SolidMesh>,
    inclusions: Arc<pleochroma::geometry::stone_metrics::SolidMesh>,
}

/// The state of the pointer press on the image: whether the button is held and whether the
/// press has travelled far enough that its release is not a click.
#[derive(Default)]
struct Press {
    /// The pointer button is held on the image.
    held: bool,
    /// Set once the press travelled 3 px from the press point: the release is not a click.
    moved_far: bool,
}

/// What the view keeps between calls. The renderer (with its four rasterizers) is created once
/// for the page and reused for every frame.
pub(super) struct ViewPage {
    /// Draws frames on the page thread and caches the composed frame.
    renderer: ViewRenderer,
    /// The camera the next frame is drawn with.
    camera: CameraPose,
    /// The view is being moved (a drag, wheel ticks or a resize): frames are drawn at half
    /// size until the idle timer clears it.
    dragging: bool,
    /// Redraws at full size once the view has been still for [`IDLE_QUIET`].
    idle: Timer,
    /// The scene drawn: the rough model, or the fit scene of the selected result.
    scene: Option<Arc<Scene>>,
    /// The rough model built from the last readout, which the view shows whenever no result
    /// scene is shown.
    model_scene: Option<Arc<Scene>>,
    /// The solid `model_scene` was built from.
    built: Option<BuiltScene>,
    /// The image area in logical pixels, `(0, 0)` until it is laid out.
    area: (f32, f32),
    /// The state of the pointer press.
    press: Press,
    /// Where the press happened, in logical pixels.
    press_at: Option<(f32, f32)>,
    /// Where the pointer was last seen while held.
    last: (f32, f32),
    /// The orbit drag in progress, which fixes the drag's handedness for its whole length.
    orbit: Option<OrbitDrag>,
    /// Where the pointer last was over the image, `None` when outside.
    pointer: Option<(f32, f32)>,
    /// What the pointer is over, as far as the drawing is concerned.
    hover: Hover,
    /// What the pointer is over is looked up again once the next frame is on screen.
    rehover: bool,
    /// The frame on screen: its camera, its area and its pick buffer.
    shown: Option<FrameMeta>,
    /// Generation of the newest frame asked for.
    generation: u64,
    /// The clicks that asked for a cut and wait out the double-click interval.
    adds: ClickAdds<Picked>,
    /// The last click a tool used: the second click and the double-click of its gesture
    /// belong to the tool too.
    tool_click: ToolClick,
    /// Fires when the double-click interval after a click has passed.
    add_timer: Timer,
    /// The tooltip last written into the window.
    shown_tip: Option<Tip>,
    /// The result whose fit scene was asked for while the design meshes or the rough were not
    /// ready; the model stays on screen until the scene is built.
    pending_result: Option<usize>,
    /// The result the fit scene on screen is for, `None` while the model is shown.
    fit_result: Option<usize>,
    /// The plan epoch the result meshes and the rough belong to: `results_changed` rebuilds
    /// them when a new result list is installed.
    results_epoch: u64,
    /// The design meshes of the shown results' designs from `RoughJob::DesignMeshes`, by
    /// entry id; `None` is a design with no readable mesh.
    result_meshes: BTreeMap<i64, Option<Arc<DesignMesh>>>,
    /// The design-mesh job has answered for the shown results (even when it failed or found
    /// no mesh).
    meshes_ready: bool,
    /// The rough of the shown results, shared by their fit scenes.
    rough: Option<Arc<RoughMesh>>,
}

impl ViewPage {
    /// A fresh view: the reset camera, no scene and no size yet.
    fn new() -> Self {
        Self {
            renderer: ViewRenderer::default(),
            camera: reset_pose(1.5),
            dragging: false,
            idle: Timer::default(),
            scene: None,
            model_scene: None,
            built: None,
            area: (0.0, 0.0),
            press: Press::default(),
            press_at: None,
            last: (0.0, 0.0),
            orbit: None,
            pointer: None,
            hover: Hover::None,
            rehover: false,
            shown: None,
            generation: 0,
            adds: ClickAdds::default(),
            tool_click: ToolClick::default(),
            add_timer: Timer::default(),
            shown_tip: None,
            pending_result: None,
            fit_result: None,
            results_epoch: 0,
            result_meshes: BTreeMap::new(),
            meshes_ready: false,
            rough: None,
        }
    }

    /// The model scene shown, when the rough is on screen.
    fn model(&self) -> Option<&ModelScene> {
        let scene = self.scene.as_deref()?;
        match &scene.kind {
            SceneKind::Model(model) => Some(&**model),
            SceneKind::Fit(_) => None,
        }
    }

    /// Whether the rough model is shown.
    fn model_shown(&self) -> bool {
        self.model().is_some()
    }

    /// The camera of the picture on screen, which is what the pointer points at; the newest
    /// camera until the first frame is there.
    fn display_pose(&self) -> CameraPose {
        self.shown.as_ref().map_or(self.camera, |shown| shown.pose)
    }

    /// Builds the model scene of `readout`, or drops the scenes for `None`. Returns whether the
    /// model changed. A changed model replaces a shown result scene; a result scene stays when
    /// the model did not change.
    fn set_readout(&mut self, readout: Option<Readout>) -> bool {
        let Some(readout) = readout else {
            let had = self.model_scene.is_some() || self.scene.is_some();
            self.model_scene = None;
            self.scene = None;
            self.built = None;
            self.fit_result = None;
            self.pending_result = None;
            self.shown = None;
            self.hover = Hover::None;
            return had;
        };
        let same = self.built.as_ref().is_some_and(|built| {
            built.model == readout.model
                && Arc::ptr_eq(&built.mesh, &readout.mesh)
                && Arc::ptr_eq(&built.inclusions, &readout.inclusions)
        });
        if same {
            return false;
        }
        let model_scene = ModelScene::new(&readout.mesh, &readout.model)
            .with_inclusions(&readout.inclusions, &readout.model);
        let scene = Arc::new(Scene::new(SceneKind::Model(Box::new(model_scene))));
        self.model_scene = Some(Arc::clone(&scene));
        self.scene = Some(scene);
        self.fit_result = None;
        self.pending_result = None;
        self.built = Some(BuiltScene {
            model: readout.model,
            mesh: readout.mesh,
            inclusions: readout.inclusions,
        });
        self.hover = Hover::None;
        self.shown = None;
        true
    }

    /// Builds the fit scene of `layout` from the result meshes, or `None` while the meshes or
    /// the rough are not there. A design the library no longer holds is drawn as a gray box.
    fn build_fit(
        &self,
        layout: &RoughLayout,
        titles: &BTreeMap<i64, String>,
        statuses: &BTreeMap<i64, DesignStatus>,
    ) -> Option<Arc<Scene>> {
        let rough = self.rough.clone()?;
        let mut mesh_ids = stone_draws(layout, statuses);
        for draw in mesh_ids.values_mut() {
            if let StoneDraw::Design(id) | StoneDraw::Changed(id) | StoneDraw::Matched(id) = *draw
                && !crate::library::has_entry(id)
            {
                *draw = StoneDraw::Deleted;
            }
        }
        let inputs = FitInputs {
            layout,
            rough: &rough,
            titles,
            mesh_ids: &mesh_ids,
        };
        let meshes = ResultMeshes {
            meshes: &self.result_meshes,
        };
        let fit = build_fit_scene(&inputs, &meshes);
        Some(Arc::new(Scene::new(SceneKind::Fit(Box::new(fit)))))
    }

    /// Draws the current scene with the current camera and switches, taking the frame for the
    /// window into `shown`. Everything that decides the frame comes from the window, so the
    /// request is assembled here without holding any other borrow.
    fn render(
        &mut self,
        ui: &AppWindow,
        model: &RoughPlanModel<'_>,
        overlay: Option<&ScanOverlay>,
    ) -> RenderOutcome {
        let Some(scene) = self.scene.clone() else {
            self.shown = None;
            return RenderOutcome::Clear;
        };
        let (area_width, area_height) = self.area;
        if !(area_width > 0.0 && area_height > 0.0) {
            return RenderOutcome::Unchanged;
        }
        let size = frame_size(self.area, ui.window().scale_factor(), self.dragging);
        if size.0 == 0 || size.1 == 0 {
            return RenderOutcome::Unchanged;
        }
        let armed = model.get_face_from_view_armed();
        if matches!(self.hover, Hover::Facet(_)) && !armed {
            self.hover = Hover::None;
        }
        let options = RenderOptions {
            cut_faces: CutFaces::of(model.get_show_cut_faces()),
            show_rough: model.get_show_rough(),
            show_saw: model.get_show_saw(),
            show_stones: model.get_show_stones(),
            selected_cut: usize::try_from(model.get_selected_cut()).ok(),
            highlight_group: usize::try_from(model.get_selected_group()).ok(),
            hover: self.hover,
        };
        let model_scene = matches!(&scene.kind, SceneKind::Model(_));
        self.generation += 1;
        let request = RenderRequest {
            generation: self.generation,
            scene,
            pose: self.camera,
            size,
            area: self.area,
            options,
        };
        let mut rendered = self.renderer.render_frame(&request);
        if let (Some(overlay), true) = (overlay, model_scene) {
            scan_overlay::draw(
                &mut rendered.frame.rgba,
                rendered.frame.width,
                rendered.frame.height,
                overlay,
                rendered.meta.pose,
                rendered.meta.area,
            );
        }
        axis_gizmo::draw_frame(
            &mut rendered.frame,
            &rendered.meta,
            model_scene,
            self.fit_result,
        );
        self.shown = Some(rendered.meta);
        let rehover = if self.rehover && !self.dragging && !self.press.held {
            self.rehover = false;
            self.pointer
        } else {
            None
        };
        RenderOutcome::Frame {
            frame: rendered.frame,
            rehover,
        }
    }
}

/// What one call of [`redraw`] does with the window's image.
enum RenderOutcome {
    /// Nothing changed and the image stays.
    Unchanged,
    /// There is nothing to show: the image is emptied.
    Clear,
    /// A finished frame, and where the pointer stands for a fresh hover lookup.
    Frame {
        frame: ViewFrame,
        rehover: Option<(f32, f32)>,
    },
}

thread_local! {
    static VIEW: RefCell<ViewPage> = RefCell::new(ViewPage::new());
}

/// Runs `f` on the view's state (never across an `.await`).
fn with_view<R>(f: impl FnOnce(&mut ViewPage) -> R) -> R {
    VIEW.with_borrow_mut(f)
}

/// The size in pixels of the next frame: the image area at the display scale, halved while the
/// view is being moved. The longer side is at most [`MAX_FRAME_EDGE`]; `(0, 0)` until the area
/// is laid out.
fn frame_size(area: (f32, f32), scale_factor: f32, interactive: bool) -> (u32, u32) {
    let (width, height) = area;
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
        f32_to_u32((width * scale).round().max(1.0)),
        f32_to_u32((height * scale).round().max(1.0)),
    )
}

/// The page's clock now, in milliseconds, for the click rules.
fn now_ms() -> f64 {
    crate::app::coalesce_now().as_secs_f64() * 1000.0
}

/// The model's revision, which a click that asks for a cut carries until it is added.
fn revision() -> u64 {
    with_state(|state| state.history.revision)
}

/// Registers the view's callbacks on the planner model. Called from `planner::wire`.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RoughPlanModel>();
    let c = ctx.clone();
    model.on_view_pointer(move |kind, x, y, buttons| on_pointer(&c, kind, x, y, buttons));
    let c = ctx.clone();
    model.on_view_resized(move |width, height| resized(&c, width, height));
    let c = ctx.clone();
    model.on_view_orbit(move |dx, dy| orbit(&c, dx, dy));
    let c = ctx.clone();
    model.on_view_zoom(move |delta| zoom(&c, delta));
    let c = ctx.clone();
    model.on_view_drag_begin(move || drag_begin(&c));
    let c = ctx.clone();
    model.on_view_drag_end(move || drag_end(&c));
    let c = ctx.clone();
    model.on_view_hover(move |x, y| {
        if let Some(ui) = c.ui.upgrade() {
            hover_at(&ui, x, y);
        }
    });
    let c = ctx.clone();
    model.on_view_click(move |x, y| click_at(&c, x, y));
    let c = ctx.clone();
    model.on_view_double_click(move |x, y| double_click(&c, x, y));
    let c = ctx.clone();
    model.on_view_preset(move |kind| preset(&c, kind));
    let c = ctx.clone();
    model.on_view_toggles_changed(move || {
        if let Some(ui) = c.ui.upgrade() {
            click_meaning_changed(&ui);
            redraw(&ui);
        }
    });
    // A tutorial step may wait for a result, a design row or a Cut Plan to be picked; only a
    // click reports it, not the results the planner selects for itself.
    let c = ctx.clone();
    model.on_select_result(move |index| {
        if settle_or_say(&c) && select_result(&c, index) {
            crate::editor::guide::raise(&c, ROUGH_RESULT_SELECTED);
        }
    });
    let c = ctx.clone();
    model.on_select_group(move |result, group| {
        if settle_or_say(&c) && select_group(&c, result, group) {
            crate::editor::guide::raise(&c, ROUGH_DESIGN_SELECTED);
        }
    });
    let c = ctx.clone();
    model.on_legend_picked(move |group| {
        if settle_or_say(&c) {
            legend_picked(&c, group);
        }
    });
    let c = ctx.clone();
    model.on_cut_plan_toggled(move |index| {
        if index >= 0 {
            crate::editor::guide::raise(&c, ROUGH_CUT_PLAN_OPENED);
        }
    });
}

/// Rebuilds the model scene from the rough's last readout when its solid changed, and redraws
/// the picture. Called when the readout answers, when the rough is emptied and when the screen
/// opens.
pub(super) fn refresh(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let readout = with_state(|state| state.shape.readout().cloned());
    // Whether this is the rough of the shown results: an opened saved plan brings its own,
    // and its readout arrives after the plan is on screen.
    let of_results = readout.as_ref().is_some_and(|readout| {
        with_state(|state| {
            state
                .shown
                .as_ref()
                .is_some_and(|plan| plan.model == readout.model)
        })
    });
    let changed = with_view(|page| page.set_readout(readout));
    if changed {
        // The model changed: a shown result of another model is left.
        let model = ui.global::<RoughPlanModel>();
        let kept = usize::try_from(model.get_selected_result())
            .ok()
            .filter(|_| of_results);
        if let Some(index) = kept {
            click::show_result(ctx, index);
        } else if model.get_selected_result() >= 0 || model.get_view_mode() != 0 {
            model.set_selected_result(-1);
            model.set_selected_group(-1);
            model.set_view_mode(0);
        }
        with_view(|page| page.rehover = true);
    }
    redraw(&ui);
}

/// Draws the view into `RoughPlanModel.view-image`. A canvas of no size draws nothing; without
/// a scene the image is emptied.
fn redraw(ui: &AppWindow) {
    let model = ui.global::<RoughPlanModel>();
    let overlay = overlay_snapshot(&model);
    let outcome = with_view(|page| page.render(ui, &model, overlay.as_ref()));
    match outcome {
        RenderOutcome::Unchanged => {}
        RenderOutcome::Clear => {
            if model.get_view_image().size().width > 0 {
                model.set_view_image(Image::default());
            }
        }
        RenderOutcome::Frame { frame, rehover } => {
            let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                &frame.rgba,
                frame.width,
                frame.height,
            );
            model.set_view_image(Image::from_rgba8(buffer));
            if let Some((x, y)) = rehover {
                hover_at(ui, x, y);
            }
        }
    }
}
