//! The Crystal Axis overlay (`CrystalAxisModel`): the axis lines and markers drawn over the
//! picture in the Render, Solid and Diagram views, and the toolbar pills' switch.
//!
//! What is drawn is the rule in `pleochroma_web_core::settings::axis`: the axes of the active
//! tab's owner ([`AxisOwner`]), placed over the tab's picture with the shared placement of
//! `pleochroma_editor::manipulate::crystal_axis` (`view_of`, `traced_view`, `axis_lines`). The
//! positions published to Slint are in the view's logical coordinates: the Solid and Render
//! pictures are drawn with `image-fit: contain`, so the placed frame pixels are mapped through
//! that letterbox and scale first; the Diagram view passes its own zoom and pan to the
//! overlay, which maps the unzoomed positions to the screen.
//!
//! - **Render tab**: the camera and size of the picture on screen (`live::picture_pose`)
//!   letterboxed into the Render view's logical size (`traced_view`), with the length
//!   `traced_length` gives; only while Linked to Design is on, because an unlinked render
//!   traces the Render Settings' own material, which the Render Settings panel edits (the pill
//!   is then disabled).
//! - **Solid and Diagram tabs**: the last shown frame's geometry (`view_of`), which gives the
//!   camera (or the Diagram's profile panel) and the stone's bounding radius. The axes and
//!   silk are the design's own, whatever the Render Settings trace.
//!
//! The silk direction lines ride this overlay while the session's "Show Silk Directions"
//! switch is on (`WebApp::show_silk_directions`, set by the Stone tab's Clarity card): they
//! come from `pleochroma_editor::inclusions::silk_directions` for the traced material and
//! effects.
//!
//! # When it runs
//!
//! [`refresh`] recomputes everything from the app state and the views: from the views' poll
//! and after every trigger (`frame_landed` after each presented Solid or Diagram frame, a
//! camera move, a render size change, a tab switch, a settings edit or the link switch, the
//! toolbar pill and a Stone tab axis edit through [`show_for_session`]). The model is seeded
//! from the stored settings at start-up ([`wire`]).
//!
//! The last placed lines are kept in `ViewsState::axis_lines` for the overlay's handle hit
//! test.

use super::{VIEWS, state::ViewsState};
use crate::{
    AppModel, AppWindow, AxisLine, CrystalAxisModel,
    app::{Ctx, persist::schedule_save, state::WebApp},
    editor::guide::raise,
    render::live,
};
use pleochroma::cast::f64_to_f32;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    crystal_axis::EffectiveAxes,
    guide::viewing_events::CRYSTAL_AXIS_SHOWN,
    inclusions::silk_directions,
    manipulate::{
        ScreenSize,
        crystal_axis::{
            AxisLines, AxisView, LENGTH_FRACTION, PlacedLine, axis_lines, traced_length,
            traced_view, view_of,
        },
    },
};
use pleochroma_solid::preview::view::{ContainFit, contain_fit};
use pleochroma_web_core::settings::axis::AxisOwner;
use slint::{ComponentHandle as _, ModelRc, VecModel};

/// The Render tab's index in `AppModel.view-tab`.
const RENDER_TAB: i32 = 0;

/// The Diagram tab's index in `AppModel.view-tab`.
const DIAGRAM_TAB: i32 = 2;

/// Wires the toolbar pills' toggle (`CrystalAxisModel.show-axis-toggled`) and seeds the switch
/// from the stored settings. Call once, from [`super::wire`].
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let show = ctx.state.borrow().settings.axis.show_crystal_axis;
    let model = ui.global::<CrystalAxisModel>();
    model.set_show_axis(show);
    let c = ctx.clone();
    model.on_show_axis_toggled(move |show| toggle(&c, show));
}

/// A toolbar pill switched the overlay: the switch is stored (and the settings saved), and
/// `CRYSTAL_AXIS_SHOWN` is raised only when the line was turned on.
fn toggle(ctx: &Ctx, show: bool) {
    ctx.state.borrow_mut().settings.axis.show_crystal_axis = show;
    schedule_save(ctx);
    if show {
        raise(ctx, CRYSTAL_AXIS_SHOWN);
    }
    refresh(ctx);
}

/// Shows the stone's Crystal Axis over the picture for this session after an axis edit: the
/// overlay's toolbar switch is turned on without saving it (the desktop's
/// `show_axis_for_session`), and the overlay is recomputed.
pub fn show_for_session(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<CrystalAxisModel>();
    if !model.get_show_axis() {
        model.set_show_axis(true);
    }
    refresh(ctx);
}

/// Recomputes the overlay from the app state and the views (see the module doc comment).
pub fn refresh(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Ok(app) = ctx.state.try_borrow() else {
        return;
    };
    VIEWS.with(|cell| publish(&ui, &app, &mut cell.borrow_mut()));
}

/// Recomputes the overlay after a Solid or Diagram frame landed (its geometry is new).
pub fn frame_landed(ui: &AppWindow, app: &WebApp, views: &mut ViewsState) {
    publish(ui, app, views);
}

/// Publishes the pills' state and the overlay's lines for the current app state, or clears
/// the overlay. A refresh that places the same lines as the last published keeps the model
/// untouched, so the poll does not rewrite it.
fn publish(ui: &AppWindow, app: &WebApp, views: &mut ViewsState) {
    let model = ui.global::<CrystalAxisModel>();
    let render_linked = app.settings.link_material;
    let design = app.design.as_ref().map(|state| &state.session.design);
    let owner = owner_of(ui);
    let axes = design.and_then(|design| owner.axes(&app.settings, design, &app.custom_materials));
    let available = axes.is_some();
    let biaxial = axes.as_ref().is_some_and(|axes| axes.alpha.is_some());
    if model.get_render_linked() != render_linked {
        model.set_render_linked(render_linked);
    }
    if model.get_available() != available {
        model.set_available(available);
    }
    if model.get_biaxial() != biaxial {
        model.set_biaxial(biaxial);
    }
    let placed = if model.get_show_axis() {
        match (design, axes.as_ref()) {
            (Some(design), Some(axes)) => placed_lines(ui, app, views, design, axes),
            _ => None,
        }
    } else {
        None
    };
    let Some(lines) = placed else {
        clear(&model, views);
        return;
    };
    if views.axis_lines.as_ref() == Some(&lines) && model.get_overlay_visible() {
        return;
    }
    write_lines(&model, &lines);
    views.axis_lines = Some(lines);
}

/// Hides the overlay and forgets the last placed lines: the switch is off, the material has no
/// axis, or the active tab has no picture to place the lines over.
fn clear(model: &CrystalAxisModel<'_>, views: &mut ViewsState) {
    let had_lines = views.axis_lines.take().is_some();
    if had_lines || model.get_overlay_visible() || model.get_second_visible() {
        model.set_overlay_visible(false);
        model.set_second_visible(false);
        model.set_third_lines(ModelRc::default());
        model.set_optic_lines(ModelRc::default());
        model.set_silk_lines(ModelRc::default());
    }
}

/// Publishes the placed lines: the Crystal Axis line and the Second Axis line (each with its
/// marker at the upper end), and the read-only Y, optic and silk lines.
fn write_lines(model: &CrystalAxisModel<'_>, lines: &AxisLines) {
    model.set_axis_line(model_line(&lines.axis));
    model.set_second_visible(lines.second.is_some());
    if let Some(second) = &lines.second {
        model.set_second_line(model_line(second));
    }
    model.set_third_lines(model_lines(&lines.third));
    model.set_optic_lines(model_lines(&lines.optic));
    model.set_silk_lines(model_lines(&lines.silk));
    model.set_overlay_visible(true);
}

/// `lines` as the model's line structs.
fn model_lines(lines: &[PlacedLine]) -> ModelRc<AxisLine> {
    ModelRc::new(VecModel::from(
        lines.iter().map(model_line).collect::<Vec<_>>(),
    ))
}

/// One placed line as the model draws it: from its lower end to its upper end (`to`).
const fn model_line(line: &PlacedLine) -> AxisLine {
    AxisLine {
        x0: line.from.0,
        y0: line.from.1,
        x1: line.to.0,
        y1: line.to.1,
    }
}

/// The lines of the axis overlay in the active tab's view, in its logical coordinates (the
/// Diagram view's unzoomed ones), or `None` when the tab has no picture to place them over.
fn placed_lines(
    ui: &AppWindow,
    app: &WebApp,
    views: &ViewsState,
    design: &Design,
    axes: &EffectiveAxes,
) -> Option<AxisLines> {
    let (view, length) = active_view(ui, app, views)?;
    let owner = owner_of(ui);
    let silk = if app.show_silk_directions {
        owner
            .material(&app.settings, design, &app.custom_materials)
            .map_or_else(Vec::new, |material| {
                silk_directions(material, &owner.effects(&app.settings, design))
            })
    } else {
        Vec::new()
    };
    axis_lines(&view, length, axes, &silk, 1.0)
}

/// Whose axes the active tab shows: the picture's on the Render tab, else the design's.
fn owner_of(ui: &AppWindow) -> AxisOwner {
    if ui.global::<AppModel>().get_view_tab() == RENDER_TAB {
        AxisOwner::Picture
    } else {
        AxisOwner::Design
    }
}

/// The active tab's view and the axis length in model units, or `None` when that tab has no
/// picture to place the lines over.
fn active_view(ui: &AppWindow, app: &WebApp, views: &ViewsState) -> Option<(AxisView, f32)> {
    match ui.global::<AppModel>().get_view_tab() {
        RENDER_TAB => render_view(app, views),
        tab if tab == super::SOLID_TAB => frame_view(views, false),
        tab if tab == DIAGRAM_TAB => frame_view(views, true),
        _ => None,
    }
}

/// The Render tab's view: the camera and size of the picture on screen letterboxed into the
/// Render view's logical size, and the length `traced_length` gives. Only while Linked to
/// Design is on: an unlinked render traces the Render Settings' own material, which its panel
/// edits.
fn render_view(app: &WebApp, views: &ViewsState) -> Option<(AxisView, f32)> {
    if !app.settings.link_material {
        return None;
    }
    let (camera, size) = live::picture_pose(app);
    let view = traced_view(
        camera.camera().ok()?,
        app.render_view_size,
        (size.0 as f32, size.1 as f32),
    )?;
    let length = traced_length(
        Some(LENGTH_FRACTION * f64_to_f32(views.radius())),
        camera.distance,
    );
    Some((view, length))
}

/// The Solid or Diagram tab's view from the last shown frame (`view_of`), mapped from the
/// raster's pixels into the view's logical coordinates: the image is drawn with
/// `image-fit: contain` over the view's size (`views.view_size`). `diagram` picks the
/// Diagram's profile panel; a frame of the other kind is not the active tab's picture yet.
fn frame_view(views: &ViewsState, diagram: bool) -> Option<(AxisView, f32)> {
    let geometry = views.geometry.as_ref()?;
    if geometry.diagram.is_some() != diagram {
        return None;
    }
    let (view, length) = view_of(geometry)?;
    let fit = contain_fit(
        views.view_size.0,
        views.view_size.1,
        geometry.size.0,
        geometry.size.1,
    )?;
    Some((view_in_logical(view, fit), length))
}

/// `view` re-expressed in the Web view's logical coordinates: `view_of` places the frame in
/// its raster's pixels, and `image-fit: contain` draws those through `fit` (scaled and
/// letterboxed). `axis_lines` then places the lines at a scale of `1.0`.
fn view_in_logical(view: AxisView, fit: ContainFit) -> AxisView {
    match view {
        AxisView::Camera { camera, size, .. } => AxisView::Camera {
            camera,
            size: ScreenSize::new(size.width * fit.scale, size.height * fit.scale),
            offset: (fit.offset_x, fit.offset_y),
        },
        AxisView::Profile { center, scale, .. } => AxisView::Profile {
            center: (
                center.0.mul_add(fit.scale, fit.offset_x),
                center.1.mul_add(fit.scale, fit.offset_y),
            ),
            scale: scale * fit.scale,
            offset: (0.0, 0.0),
        },
    }
}
