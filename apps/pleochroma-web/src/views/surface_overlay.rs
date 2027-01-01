//! The Show Surface Finish overlay (`SurfaceModel`): a dot on every facet with a surface
//! finish, tinted by its grade, and a short scratch tick on polished facets.
//!
//! The marks come from `pleochroma_editor::surface_finish` (`surface_facets`, `surface_marks`
//! and `place_marks`) and the scratch direction from the Faceting Machine preference. They
//! are drawn on the Solid tab, over the solid raster through its letterbox, and on the Render
//! tab, with the camera and size of the picture on screen, letterboxed like it. The Diagram tab and a stone shown partly cut (the Cut slider or Cutting Mode's
//! step pictures) draw none.
//!
//! The centroids and facet normals are those of the last planned solid frame, so the marks are
//! drawn only while that frame's cache describes the design as it is now: the Render tab can
//! show a render of a newer design while the solid frame is still the older one, and then
//! draws none until the views have planned a frame of the new design.

use super::{CUTOFF_ALL, SOLID_TAB, VIEWS, manip::fit_of, state::ViewsState};
use crate::{
    AppModel, AppWindow, SolidModel, SurfaceModel, SurfaceTick,
    app::{Ctx, state::WebApp},
    render::live,
};
use pleochroma::{cast::f64_to_f32, optics::raytracer::Camera};
use pleochroma_editor::{
    manipulate::{ScreenSize, target::camera_for_pose},
    surface_finish::{PlacedMark, TICK_HALF_LENGTH, place_marks, surface_facets, surface_marks},
};
use pleochroma_solid::preview::view::{ContainFit, contain_fit};
use slint::{Color, ComponentHandle as _, Model as _, ModelRc, VecModel};

/// The Render tab's index in `AppModel.view-tab`.
const RENDER_TAB: i32 = 0;

/// The Diagram tab's index in `AppModel.view-tab`.
const DIAGRAM_TAB: i32 = 2;

/// Wires `SurfaceModel.overlay-changed`: the Solid toolbar's and the Render toolbar's Surface
/// Finish pills and the Tier tab's Show Surface Finish `CheckBox` all end here. Call once, from
/// [`super::wire`].
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let weak = ui.as_weak();
    let c = ctx.clone();
    ui.global::<SurfaceModel>().on_overlay_changed(move || {
        if let Some(ui) = weak.upgrade() {
            refresh(&ui, &c);
        }
    });
}

/// Recomputes the marks from the switch, the tab, the design and its solve cache, the camera
/// and the Faceting Machine, and publishes them to `SurfaceModel`. Called after a camera move
/// or a render size change, on a tab switch, after a finish edit or a machine change, and on
/// the overlay switch; while the Render tab is showing, also from the views' poll.
pub fn refresh(ui: &AppWindow, ctx: &Ctx) {
    let Ok(app) = ctx.state.try_borrow() else {
        return;
    };
    VIEWS.with(|cell| publish(ui, &app, &mut cell.borrow_mut()));
}

/// Recomputes the marks after a solid frame landed (its geometry and solve cache are new).
pub fn frame_landed(ui: &AppWindow, app: &WebApp, views: &mut ViewsState) {
    publish(ui, app, views);
}

/// Hides the marks: nothing drawn and no marks kept.
fn clear(ui: &AppWindow, views: &mut ViewsState) {
    let had = views.surface_marks.take().is_some();
    let model = ui.global::<SurfaceModel>();
    if had || model.get_overlay_visible() || model.get_ticks().row_count() > 0 {
        model.set_overlay_visible(false);
        model.set_ticks(ModelRc::new(VecModel::from(Vec::<SurfaceTick>::new())));
    }
}

/// Publishes the marks of the current state, or clears them. A refresh that computes the same
/// marks as the last published keeps the model untouched, so the poll on a still Render tab
/// does not rewrite it.
fn publish(ui: &AppWindow, app: &WebApp, views: &mut ViewsState) {
    let model = ui.global::<SurfaceModel>();
    if !model.get_show_overlay() {
        clear(ui, views);
        return;
    }
    let Some(found) = marks(ui, app, views) else {
        clear(ui, views);
        return;
    };
    if views.surface_marks.as_ref() == Some(&found) {
        return;
    }
    let ticks: Vec<SurfaceTick> = found.1.iter().map(|mark| tick_at(mark, found.0)).collect();
    views.surface_marks = Some(found);
    model.set_ticks(ModelRc::new(VecModel::from(ticks)));
    model.set_overlay_visible(true);
}

/// The placed marks and the letterbox that maps them to the view's logical coordinates, or
/// `None` when nothing is drawn: the Diagram tab, a partly cut stone, a design without a
/// surface finish, or no solid frame of this design.
fn marks(
    ui: &AppWindow,
    app: &WebApp,
    views: &ViewsState,
) -> Option<(ContainFit, Vec<PlacedMark>)> {
    let tab = ui.global::<AppModel>().get_view_tab();
    if tab == DIAGRAM_TAB || ui.global::<SolidModel>().get_tier_cutoff() != CUTOFF_ALL {
        return None;
    }
    let generation = app.design.as_ref()?.session.current_generation();
    if views.frame_generation != views.cache_generation || views.cache_generation != generation {
        return None;
    }
    let (design, masts) = views.cache.as_ref()?;
    let geometry = views.geometry.as_ref()?;
    // A stone shown partly cut (the Cut slider and Cutting Mode's step pictures) numbers its
    // facets unlike the finished design, so it carries no marks. The Diagram panel layout is
    // never a Solid frame, and draws none either.
    if geometry.visible_tiers.is_some() || geometry.diagram.is_some() {
        return None;
    }
    let (camera, frame, fit) = frame_of(app, views, tab)?;
    let facets = surface_facets(design, masts, &geometry.facet_centroids)?;
    let half_length = TICK_HALF_LENGTH * f64_to_f32(views.radius());
    let found = surface_marks(&facets, &app.faceting_machine, camera.origin, half_length);
    let size = ScreenSize::new(frame.0 as f32, frame.1 as f32);
    let placed = place_marks(&found, &camera, size);
    (!placed.is_empty()).then_some((fit, placed))
}

/// The camera and the raster size of `tab`, and the letterbox that maps the raster's pixels
/// to the view's logical coordinates.
fn frame_of(
    app: &WebApp,
    views: &ViewsState,
    tab: i32,
) -> Option<(Camera, (u32, u32), ContainFit)> {
    let geometry = views.geometry.as_ref()?;
    if tab == SOLID_TAB {
        let camera = camera_for_pose(geometry.camera)?;
        let fit = fit_of(views)?;
        return Some((camera, geometry.size, fit));
    }
    if tab != RENDER_TAB {
        return None;
    }
    // The Render tab: the camera and size of the picture on screen (no roll or pan), which may
    // be older than the pose asked for, letterboxed into the logical size the render view last
    // reported. A picture of another design, or none, carries no marks.
    let shown = live::displayed_frame()?;
    let generation = app.design.as_ref()?.session.current_generation();
    if shown.design != (app.design_epoch, generation) {
        return None;
    }
    let camera = shown.camera.camera().ok()?;
    let frame = (shown.width, shown.height);
    let fit = contain_fit(
        app.render_view_size.0,
        app.render_view_size.1,
        frame.0,
        frame.1,
    )?;
    Some((camera, frame, fit))
}

/// A placed mark as the overlay draws it: its projected centre and tick ends mapped from the
/// pick-frame pixel into the view's logical coordinates, and its tint.
const fn tick_at(mark: &PlacedMark, fit: ContainFit) -> SurfaceTick {
    let (cx, cy) = fit.to_view(mark.centre.0, mark.centre.1);
    let (x0, y0) = fit.to_view(mark.from.0, mark.from.1);
    let (x1, y1) = fit.to_view(mark.to.0, mark.to.1);
    let [red, green, blue] = mark.tint;
    SurfaceTick {
        cx,
        cy,
        x0,
        y0,
        x1,
        y1,
        tint: Color::from_rgb_u8(red, green, blue),
    }
}
