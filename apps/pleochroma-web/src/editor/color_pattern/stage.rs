//! The Color Pattern dialog's stage: the main picture, the inset, the slice handles and the
//! Stone view's render lease, the port of the desktop
//! `apps/pleochroma-cut/src/gui/color_pattern/preview.rs` and `pointer_actions.rs`.
//!
//! * Slice and Crystal are CPU rasters drawn on the page thread (`cross_section::render_slice_styled`
//!   and `render_rod`) at the picture area's aspect up to 512 px on the longest edge. The Slice
//!   outline comes from the design's last solved planes (`stone_outline_mm`); without a solve
//!   there are no planes and the picture shows a dashed circle.
//! * Stone is a Path-Traced render of the open design with the session pattern applied, on the
//!   render pool while this dialog holds the `Borrower::PatternStage` lease: the scene is the live
//!   scene (`live::live_geometry`) at 320 px square with the pattern's material, traced to 64
//!   samples; progressive frames are tonemapped as the live view (`display::live_rgba`) and shown
//!   as they arrive. The lease starts when the Stone view is shown, is dropped when the view
//!   switches to Slice or Crystal (the live render resumes), and is taken again when Stone is
//!   picked. A render Worker failure releases it; the 200 ms tick retries it while Stone is shown.
//!   Each edit restarts the trace 250 ms after the last one (`slint::Timer` debounce).
//! * The inset shows the other main view: the Slice when Stone or Crystal is large, the last
//!   Stone frame when Slice is large (or the rod without a design).
//! * Zones hidden with the eye are left out of every picture (`PatternSession::visible`).

use std::{cell::RefCell, rc::Rc, time::Duration};

use glam::Vec3;
use pleochroma::geometry::GpuFacetPlane;
use pleochroma_cut_core::material::pattern::{ColorPattern, apply_color_pattern};
use pleochroma_editor::{
    color_pattern::{
        colors::SwatchStone,
        cross_section::{
            Handle, SliceScene, SliceStyle, View, handle_fractions, handle_label, handles_for,
            render_rod, render_slice_styled, scene_oriented, stone_outline_mm, zone_at,
        },
        records::{install_zoning, pattern_save_records},
        session::{PatternTarget, VIEW_CRYSTAL, VIEW_SLICE, VIEW_STONE},
    },
    solve_policy::design_to_gpu_planes_from_solved,
    stone_orientation::oriented_for_effects,
};
use pleochroma_web_core::{
    display::live_rgba,
    host::PictureResult,
    render::Accumulator,
    render_lease::{Borrower, SceneWriter},
    scene::{DesignMaterialOverrides, MaterialInclusionsSpec, ray_refusal_of_spec, zoning_list_of},
};
use slint::{ComponentHandle, Image, ModelRc, Timer, TimerMode, VecModel};

use super::{Open, with_open};
use crate::{
    AppWindow, ColorPatternModel, PatternHandle,
    app::{Ctx, state::SolveState},
    render::{
        gpu_gate::admit_if_ready,
        lease::{self, Handlers},
        live, live_ray, now_ms,
    },
};

mod pointer;
pub use pointer::pointer;

/// The Stone render's size, pixels (square).
const STAGE_SIZE: u32 = 320;
/// Samples per pixel the Stone render traces to.
const STAGE_SAMPLES: u32 = 64;
/// The longest edge, in pixels, of a Slice or Crystal picture.
const RASTER_EDGE: f32 = 512.0;
/// How long the Stone render waits after the last edit.
const TRACE_DEBOUNCE: Duration = Duration::from_millis(250);
/// The shortest gap between two displayed Stone frames, milliseconds.
const DISPLAY_INTERVAL_MS: f64 = 100.0;
/// The picture area's size, logical pixels, before the dialog has written its own.
const DEFAULT_AREA: (f32, f32) = (420.0, 300.0);
/// The inset's size, logical pixels, before the dialog has written its own.
const DEFAULT_INSET: (f32, f32) = (210.0, 180.0);

/// The stage's debounce timer and display throttle.
#[derive(Default)]
struct StageState {
    timer: Timer,
    last_display_ms: f64,
    /// The target and visible pattern the last Stone trace was started (or scheduled) for.
    traced: Option<(PatternTarget, ColorPattern)>,
}

thread_local! {
    static STAGE: RefCell<StageState> = RefCell::new(StageState::default());
}

fn raster_image(rgba: &pleochroma_editor::color_pattern::raster::Rgba) -> Image {
    super::push::raster_image(rgba)
}

/// A picture size with the aspect of `area` and a longest edge of `edge` (or the area's own when
/// smaller), at least 16 pixels each.
fn fit_size(area: (f32, f32), edge: f32) -> (usize, usize) {
    let (w, h) = (area.0.max(1.0), area.1.max(1.0));
    let scale = (edge / w.max(h)).min(1.0);
    let pixels = |v: f32| pleochroma::cast::f32_to_usize((v * scale).round().clamp(16.0, 4096.0));
    (pixels(w), pixels(h))
}

/// The main picture area the dialog reported, in logical pixels.
fn area_of(ui: &AppWindow) -> (f32, f32) {
    let model = ui.global::<ColorPatternModel>();
    let (w, h) = (
        model.get_preview_area_width(),
        model.get_preview_area_height(),
    );
    if w > 1.0 && h > 1.0 {
        (w, h)
    } else {
        DEFAULT_AREA
    }
}

/// The inset's area the dialog reported, in logical pixels.
fn inset_area_of(ui: &AppWindow) -> (f32, f32) {
    let model = ui.global::<ColorPatternModel>();
    let (w, h) = (model.get_inset_area_width(), model.get_inset_area_height());
    if w > 1.0 && h > 1.0 {
        (w, h)
    } else {
        DEFAULT_INSET
    }
}

/// How the Slice picture maps to millimeters, for the picture area as laid out now.
fn area_view(ui: &AppWindow, stone_width_mm: f64) -> View {
    let (w, h) = fit_size(area_of(ui), 4096.0);
    View::new(w, h, stone_width_mm)
}

/// The stone the swatches are drawn for.
const fn swatch_stone(open: &Open) -> SwatchStone<'_> {
    SwatchStone {
        path_mm: open.path_mm,
        width_mm: open.stone_width_mm,
        host: Some(&open.host),
    }
}

/// The Stone view needs a design; without one the Slice stands in.
const fn effective_view(open: &Open) -> i32 {
    if open.session.view() == VIEW_STONE && !open.design_on_view {
        VIEW_SLICE
    } else {
        open.session.view()
    }
}

/// The Crystal Axis the stone has in the open design (its own override, else the material's).
fn effective_c_axis(ctx: &Ctx, open: &Open) -> Vec3 {
    let app = ctx.state.borrow();
    app.design.as_ref().map_or(open.host.c_axis, |design| {
        oriented_for_effects(open.host.clone(), &design.session.design.render_effects).c_axis
    })
}

/// The axis a slice of `visible` is cut for: the stone's, for a pattern that follows it.
fn slice_c_axis(ctx: &Ctx, open: &Open, visible: &ColorPattern) -> Option<Vec3> {
    visible
        .axis
        .follows_crystal_axis()
        .then(|| effective_c_axis(ctx, open))
}

/// The design's last solved planes, when the solve belongs to the current generation; a
/// design without tiers is its preform, which needs no solve.
fn solved_planes(ctx: &Ctx) -> Vec<GpuFacetPlane> {
    let app = ctx.state.borrow();
    let Some(design) = &app.design else {
        return Vec::new();
    };
    if design.session.design.tiers.is_empty() {
        return design_to_gpu_planes_from_solved(&design.session.design, &[]);
    }
    let current = design.session.current_generation();
    match &app.solve {
        SolveState::Solved {
            generation, planes, ..
        } if *generation == current => planes.clone(),
        _ => Vec::new(),
    }
}

/// The stone outline of the slice in millimeters, from the design's last solve; `None` without
/// a design or a solve (the slice draws a dashed circle).
fn outline_of(ctx: &Ctx, open: &Open, scene: &SliceScene) -> Option<Vec<(f64, f64)>> {
    if !open.design_on_view {
        return None;
    }
    let planes = solved_planes(ctx);
    if planes.is_empty() {
        return None;
    }
    stone_outline_mm(scene, &planes, f64::from(open.session.slice_pos()))
}

/// The handles of the selected zone for the Slice view; none in the other views.
fn current_handles(open: &Open) -> Vec<Handle> {
    let selected = open.session.selected();
    // A hidden layer is not drawn, so it has no handles to see or hit.
    if effective_view(open) != VIEW_SLICE
        || selected == 0
        || open.session.is_hidden(selected)
    {
        return Vec::new();
    }
    let pattern = open.session.pattern();
    pattern.zone(selected).map_or_else(Vec::new, |zone| {
        handles_for(
            selected,
            zone,
            pattern.relative_to_stone,
            open.stone_width_mm,
        )
    })
}

/// Pushes the handles of `open` (and which one is under the pointer) to the dialog, with their
/// labels and the place of the selected zone's name chip.
fn push_handles(ui: &AppWindow, open: &Open) {
    let view = area_view(ui, open.stone_width_mm);
    let pattern = open.session.pattern();
    let relative = pattern.relative_to_stone;
    let points: Vec<PatternHandle> = open
        .handles
        .iter()
        .enumerate()
        .map(|(index, handle)| {
            let (x, y) = handle_fractions(handle, view);
            let label = pattern.zone(handle.zone).map_or_else(String::new, |zone| {
                handle_label(handle, zone, relative, open.stone_width_mm)
            });
            PatternHandle {
                x,
                y,
                kind: handle.kind,
                hovered: open.hover == Some(index),
                label: label.into(),
            }
        })
        .collect();
    let model = ui.global::<ColorPatternModel>();
    let (chip_x, chip_y) = open
        .handles
        .first()
        .map_or((-1.0, -1.0), |handle| handle_fractions(handle, view));
    model.set_selected_label_x(chip_x);
    model.set_selected_label_y(chip_y);
    model.set_handle_points(ModelRc::new(VecModel::from(points)));
}

/// The inset's caption for the picture it shows: the Slice, the Stone, or else the Crystal rod.
fn inset_caption(open: &Open, inset_is_slice: bool, inset_is_stone: bool) -> String {
    if inset_is_slice {
        format!(
            "Slice {:.0} % \u{b7} drag to edit",
            f64::from(open.session.slice_pos()) * 100.0
        )
    } else if inset_is_stone {
        "Stone".to_owned()
    } else {
        "Crystal".to_owned()
    }
}

/// The render status chip's tooltip.
fn render_hint(open: &Open) -> String {
    super::push::render_hint(open)
}

// ---- refresh ---------------------------------------------------------------------------------

/// Redraws the stage for the session's view and starts, keeps or drops the Stone render lease.
pub(super) fn refresh(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let _ = with_open(|open| paint_stage(&ui, ctx, open));
    let (view, design) = with_open(|open| (effective_view(open), open.design_on_view))
        .unwrap_or((VIEW_SLICE, false));
    if view == VIEW_STONE && design {
        ensure_stone(ctx);
    } else if lease::holder() == Some(Borrower::PatternStage) {
        lease::release(ctx, Borrower::PatternStage);
    }
}

/// Paints the main picture, the inset and the handles of the dialog's current view.
fn paint_stage(ui: &AppWindow, ctx: &Ctx, open: &mut Open) {
    let view = effective_view(open);
    open.handles = current_handles(open);
    if open.hover.is_some_and(|index| index >= open.handles.len()) {
        open.hover = None;
    }
    let (area, inset_area) = (area_of(ui), inset_area_of(ui));
    open.drawn_area = area;
    let (visible, kept) = open.session.visible();
    let scene = scene_oriented(
        &visible,
        &swatch_stone(open),
        slice_c_axis(ctx, open, &visible),
    );
    let outline = outline_of(ctx, open, &scene);
    let style = SliceStyle {
        selected: kept
            .iter()
            .position(|stored| *stored == open.session.selected()),
        outline: outline.as_deref(),
    };
    let slice_pos = f64::from(open.session.slice_pos());
    let model = ui.global::<ColorPatternModel>();
    match view {
        VIEW_STONE => {
            if let Some(image) = &open.design_image {
                model.set_preview_image(image.clone());
            }
            let (w, h) = fit_size(inset_area, RASTER_EDGE);
            model.set_inset_image(raster_image(&render_slice_styled(
                &scene, slice_pos, w, h, &style,
            )));
            model.set_inset_caption(inset_caption(open, true, false).into());
            open.render_state = if open.design_image.is_some() { 1 } else { 2 };
            model.set_render_state(open.render_state);
            model.set_render_hint(render_hint(open).into());
        }
        VIEW_CRYSTAL => {
            let (w, h) = fit_size(area, RASTER_EDGE);
            model.set_preview_image(raster_image(&render_rod(&scene, w, h)));
            let (iw, ih) = fit_size(inset_area, RASTER_EDGE);
            model.set_inset_image(raster_image(&render_slice_styled(
                &scene, slice_pos, iw, ih, &style,
            )));
            model.set_inset_caption(inset_caption(open, true, false).into());
            open.render_state = 0;
            model.set_render_state(0);
        }
        _ => {
            let (w, h) = fit_size(area, RASTER_EDGE);
            model.set_preview_image(raster_image(&render_slice_styled(
                &scene, slice_pos, w, h, &style,
            )));
            if open.design_on_view {
                model.set_inset_image(open.design_image.clone().unwrap_or_default());
                model.set_inset_caption(inset_caption(open, false, true).into());
            } else {
                let (iw, ih) = fit_size(inset_area, RASTER_EDGE);
                model.set_inset_image(raster_image(&render_rod(&scene, iw, ih)));
                model.set_inset_caption(inset_caption(open, false, false).into());
            }
            open.render_state = 0;
            model.set_render_state(0);
        }
    }
    push_notice(&model, open);
    push_handles(ui, open);
}

/// Pushes what the Stone view says about its picture, and the engine the status chip names.
fn push_notice(model: &ColorPatternModel<'_>, open: &Open) {
    let stone_shown = effective_view(open) == VIEW_STONE;
    model.set_render_notice(open.messages.shown(stone_shown).into());
    model.set_render_engine(open.engine.label().into());
}

/// The stored zone at the picture fractions `(fx, fy)` of the main Slice picture.
fn zone_under(ctx: &Ctx, open: &Open, view: View, fx: f64, fy: f64) -> Option<usize> {
    let (visible, kept) = open.session.visible();
    let scene = scene_oriented(
        &visible,
        &swatch_stone(open),
        slice_c_axis(ctx, open, &visible),
    );
    let (width, height) = view.size();
    zone_at(
        &scene,
        &view,
        f64::from(open.session.slice_pos()),
        fx * width,
        fy * height,
    )
    .and_then(|at| kept.get(at).copied())
}

// ---- Stone view: the render lease ------------------------------------------------------------

/// The inputs of the Stone trace as of now: the target and the visible pattern.
fn trace_inputs(open: &Open) -> (PatternTarget, ColorPattern) {
    let (visible, _kept) = open.session.visible();
    (open.target.clone(), visible)
}

/// Keeps the Stone render going: takes the pool when it is free and debounces edits while held.
fn ensure_stone(ctx: &Ctx) {
    if lease::holder() == Some(Borrower::PatternStage) {
        schedule_trace_if_changed(ctx);
        return;
    }
    let handlers = Handlers {
        granted: Rc::new(on_granted as fn(&Ctx)),
        progress: Rc::new(on_progress as fn(&Ctx, &Accumulator)),
        picture: Rc::new(on_picture as fn(&Ctx, PictureResult)),
        failure: Rc::new(on_failure as fn(&Ctx)),
        lost: Rc::new(on_lost as fn(&Ctx)),
    };
    if let Err(holder) = lease::acquire(ctx, Borrower::PatternStage, handlers) {
        let _ = with_open(|open| {
            open.messages.failed(format!(
                "The stone preview waits for the other render ({holder:?})."
            ));
            open.render_state = 0;
        });
        push_render_status(ctx);
    }
}

/// Restarts the trace debounce only when the target or the visible pattern changed since the
/// last trace was started or scheduled; selection and gallery changes leave the stone picture
/// as it is.
fn schedule_trace_if_changed(ctx: &Ctx) {
    let Some(inputs) = with_open(|open| {
        (effective_view(open) == VIEW_STONE && open.design_on_view).then(|| trace_inputs(open))
    })
    .flatten() else {
        return;
    };
    let changed = STAGE.with(|stage| {
        let mut stage = stage.borrow_mut();
        if stage.traced.as_ref() == Some(&inputs) {
            return false;
        }
        stage.traced = Some(inputs);
        true
    });
    if changed {
        schedule_trace(ctx);
    }
}

/// Restarts the trace debounce: the newest edit wins.
fn schedule_trace(ctx: &Ctx) {
    let c = ctx.clone();
    STAGE.with(|stage| {
        stage
            .borrow()
            .timer
            .start(TimerMode::SingleShot, TRACE_DEBOUNCE, move || {
                trace_now(&c);
            });
    });
}

/// Stops the stage timer and gives the render pool back (closing the dialog or leaving Stone).
pub(super) fn release(ctx: &Ctx) {
    STAGE.with(|stage| {
        let mut stage = stage.borrow_mut();
        stage.timer.stop();
        stage.traced = None;
    });
    if lease::holder() == Some(Borrower::PatternStage) {
        lease::release(ctx, Borrower::PatternStage);
    }
}

/// The pool granted the lease (or granted it again after another borrower): trace the current
/// stone at once.
fn on_granted(ctx: &Ctx) {
    trace_now(ctx);
}

/// A pass of the Stone trace merged: shows the running average as a progressive frame.
fn on_progress(ctx: &Ctx, acc: &Accumulator) {
    let Some(pool) = crate::workers::existing() else {
        return;
    };
    if acc.scene_id() != pool.render().scene_id() {
        return;
    }
    let samples = acc.sample_count();
    if samples == 0 {
        return;
    }
    let done = pool.render().is_done() || samples >= STAGE_SAMPLES;
    let now = now_ms();
    let throttled = STAGE.with(|stage| {
        let mut stage = stage.borrow_mut();
        let wait = stage.last_display_ms + DISPLAY_INTERVAL_MS - now;
        if !done && wait > 0.0 {
            return true;
        }
        stage.last_display_ms = now;
        false
    });
    if throttled {
        return;
    }
    let rgba = live_rgba(acc.sum(), samples);
    let (width, height) = (acc.width(), acc.height());
    let image = crate::render::rgba_image(width, height, &rgba);
    let _ = with_open(|open| {
        open.design_image = Some(image.clone());
        open.messages.drawn();
        open.render_state = i32::from(!done);
    });
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<ColorPatternModel>();
    let view = with_open(|open| open.session.view()).unwrap_or(VIEW_SLICE);
    if view == VIEW_STONE {
        model.set_preview_image(image);
    }
    model.set_render_state(i32::from(!done));
    let _ = with_open(|open| push_notice(&model, open));
    if let Some(hint) = with_open(|open| render_hint(open)) {
        model.set_render_hint(hint.into());
    }
}

/// The stage asks for no denoised picture; every frame comes from the running sum.
fn on_picture(_ctx: &Ctx, _result: PictureResult) {}

/// A render Worker failed: the stage stops and gives the pool back.
fn on_failure(ctx: &Ctx) {
    let _ = with_open(|open| {
        open.messages
            .failed("The preview could not be drawn.".to_owned());
        open.render_state = 0;
    });
    push_render_status(ctx);
    lease::release(ctx, Borrower::PatternStage);
}

/// Another borrower took the pool: the stage stops showing frames until it is granted again.
fn on_lost(ctx: &Ctx) {
    let _ = with_open(|open| open.render_state = 0);
    push_render_status(ctx);
}

/// Pushes only the render status chip's state.
fn push_render_status(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<ColorPatternModel>();
    let (state, hint) =
        with_open(|open| (open.render_state, render_hint(open))).unwrap_or((0, String::new()));
    model.set_render_state(state);
    model.set_render_hint(hint.into());
    let _ = with_open(|open| push_notice(&model, open));
}

/// Builds the stage's scene for the visible pattern and hands it to the pool.
fn trace_now(ctx: &Ctx) {
    // A debounce can fire after the pool went to another borrower: then the stage sets no
    // scene and gives up nothing; `on_granted` traces when the pool comes back.
    let Some(tenure) = lease::tenure(Borrower::PatternStage) else {
        return;
    };
    let Some((visible, target, host, width)) = with_open(|open| {
        if effective_view(open) != VIEW_STONE || !open.design_on_view {
            return None;
        }
        let (visible, _kept) = open.session.visible();
        Some((
            visible,
            open.target.clone(),
            open.host.clone(),
            open.stone_width_mm,
        ))
    })
    .flatten() else {
        return;
    };
    STAGE.with(|stage| stage.borrow_mut().traced = None);
    let pool = match live::ensure_pool(ctx) {
        Ok(pool) => pool,
        Err(reason) => {
            stage_failed(ctx, reason);
            return;
        }
    };
    let (mut spec, tools) = match live::live_geometry(ctx, &pool) {
        Ok(geometry) => geometry,
        Err(reason) => {
            stage_failed(ctx, reason);
            lease::release(ctx, Borrower::PatternStage);
            return;
        }
    };
    spec.width = STAGE_SIZE;
    spec.height = STAGE_SIZE;
    if !apply_stage_material(ctx, &mut spec, &target, &host, &visible, width) {
        stage_failed(
            ctx,
            "The pattern's zones could not be built for the preview.".to_owned(),
        );
        lease::release(ctx, Borrower::PatternStage);
        return;
    }
    let engine = ctx.state.borrow().settings.engine_spec();
    if let Some(reason) = ray_refusal_of_spec(engine, &spec) {
        stage_failed(ctx, reason.to_string());
        lease::release(ctx, Borrower::PatternStage);
        return;
    }
    let effects = live::effects::live_effects(ctx);
    let render = pool.render();
    let _ = with_open(|open| open.engine = engine.engine);
    // The sentence about what the picture leaves out stands on the stage (`push_notice`).
    let note = |sentence: Option<&str>| {
        let _ = with_open(|open| open.messages.noted(sentence.map(str::to_owned)));
    };
    let writer = SceneWriter::Borrower(tenure);
    if !live_ray::deliver_noting(render, note, spec, tools, engine, effects, writer) {
        return;
    }
    admit_if_ready(ctx, &pool);
    render.start(STAGE_SAMPLES);
    STAGE.with(|stage| {
        let mut stage = stage.borrow_mut();
        stage.last_display_ms = 0.0;
        stage.traced = Some((target.clone(), visible.clone()));
    });
    let _ = with_open(|open| {
        open.render_state = 1;
    });
    push_render_status(ctx);
}

/// Puts the pattern's material into the stage scene: the design's own material with the pattern
/// override for a stone target, or the material's material with the pattern's zones installed
/// for a material target.
fn apply_stage_material(
    ctx: &Ctx,
    spec: &mut pleochroma_web_core::scene::SceneSpec,
    target: &PatternTarget,
    host: &pleochroma::optics::materials::GemMaterial,
    visible: &ColorPattern,
    width: f64,
) -> bool {
    match target {
        PatternTarget::Stone => {
            let selection = ctx
                .state
                .borrow()
                .design
                .as_ref()
                .map(|design| design.session.design.material.clone());
            let Some(selection) = selection else {
                return false;
            };
            let mut overrides = DesignMaterialOverrides::from_selection(&selection);
            overrides.color_pattern_override = Some(visible.clone());
            spec.material.name.clone_from(&host.name);
            spec.material
                .set_physics_color(&ctx.state.borrow().custom_records, &host.name);
            spec.material.linked_design = Some(overrides);
        }
        PatternTarget::Material { name } => {
            let material = stage_material(ctx, host, name, visible, width);
            spec.material.name.clone_from(&host.name);
            spec.material
                .set_physics_color(&ctx.state.borrow().custom_records, name);
            spec.material.linked_design = None;
            if let Some(existing) = spec
                .material
                .custom_materials
                .iter_mut()
                .find(|item| item.name.eq_ignore_ascii_case(&host.name))
            {
                *existing = material;
            } else {
                spec.material.custom_materials.push(material);
            }
            spec.material.custom_material_zoning = zoning_list_of(&spec.material.custom_materials);
            spec.material.custom_material_inclusions =
                MaterialInclusionsSpec::list_of(&spec.material.custom_materials);
        }
    }
    true
}

/// The material a material-target preview traces: the stored record's pattern zones installed on
/// the host material, else the pattern applied to the host directly.
fn stage_material(
    ctx: &Ctx,
    host: &pleochroma::optics::materials::GemMaterial,
    name: &str,
    visible: &ColorPattern,
    width: f64,
) -> pleochroma::optics::materials::GemMaterial {
    let record = ctx.state.borrow().custom_record(name).cloned();
    if let Some(record) = record
        && let Ok(saved) = pattern_save_records(&record.record, visible, width)
    {
        let mut material = host.clone();
        if let Some((json, relative, _version)) = &saved.zoning
            && install_zoning(&mut material, json, *relative, width).is_ok()
        {
            return material;
        }
    }
    apply_color_pattern(host.clone(), visible, width).unwrap_or_else(|_| host.clone())
}

/// Keeps the stage's render note and clears its state.
fn stage_failed(ctx: &Ctx, note: String) {
    let _ = with_open(|open| {
        open.messages.failed(note);
        open.render_state = 0;
    });
    push_render_status(ctx);
}

/// The dialog watches its own size: the `narrow` flag follows it, the pictures redraw for a
/// changed picture area (no drag running), and the Stone view retries the render lease.
pub(super) fn tick(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some(view) = with_open(|open| (effective_view(open), open.design_on_view)) else {
        return;
    };
    let (view, design) = view;
    let model = ui.global::<ColorPatternModel>();
    let narrow = super::window_narrow(&ui);
    if model.get_narrow() != narrow {
        model.set_narrow(narrow);
    }
    let area = area_of(&ui);
    let resized = with_open(|open| {
        let (old, new) = (open.drawn_area, area);
        open.drag.is_none() && ((old.0 - new.0).abs() > 2.0 || (old.1 - new.1).abs() > 2.0)
    })
    .unwrap_or(false);
    if resized {
        refresh(ctx);
    }
    if view == VIEW_STONE && design && lease::holder() != Some(Borrower::PatternStage) {
        ensure_stone(ctx);
    }
}
