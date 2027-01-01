//! The `SolidModel` callbacks: camera (orbit, zoom, pose pills, reset), hover,
//! click and double click, keyboard selection, and the view options. Every one
//! changes state and asks for a coalesced [`super::refresh`]; none draws itself.

use super::{
    VIEWS, cut_slider, request_refresh,
    state::{ViewsState, view_mode_for_tab},
};
use crate::{AppModel, AppWindow, SolidModel, app::Ctx, editor::guide::raise};
use pleochroma_editor::guide::viewing_events as events;
use pleochroma_solid::{
    cut_position::{MODEL_FINISHED, MODEL_ROUGH},
    preview::{
        CameraPose, ViewMode, camera, panel_kind_from_index,
        view::{contain_pixel, panel_index_or_none, step_selection, toggle_enlarged_panel},
    },
};
use pleochroma_web_core::cut_slider::tier_cutoff_for_handle;
use slint::ComponentHandle;

/// Wires every `SolidModel` callback.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    wire_camera(ui, ctx);
    wire_pointer(ui, ctx);
    wire_selection(ui, ctx);
}

/// The shared orbit camera as the views read it (`WebApp::view`).
fn current_pose(ctx: &Ctx) -> CameraPose {
    let app = ctx.state.borrow();
    CameraPose {
        roll: 0.0,
        yaw: app.view.yaw,
        pitch: app.view.pitch,
        distance: app.view.distance,
        pan: [0.0, 0.0],
    }
}

/// Moves the shared camera to `pose`: `WebApp::view`, the header's `AppModel`
/// camera, and `AppModel.camera-changed` (which persists it and tells the
/// renderer), then redraws.
fn set_pose(ctx: &Ctx, pose: CameraPose) {
    {
        let mut app = ctx.state.borrow_mut();
        app.view.yaw = pose.yaw;
        app.view.pitch = pose.pitch;
        app.view.distance = pose.distance;
    }
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<AppModel>();
        model.set_yaw(pose.yaw);
        model.set_pitch(pose.pitch);
        model.set_distance(pose.distance);
        model.invoke_camera_changed(pose.yaw, pose.pitch, pose.distance);
    }
    request_refresh(ctx);
}

/// The shown solid's bounding radius (zoom clamp and "Fit").
fn radius() -> f64 {
    VIEWS.with(|cell| cell.borrow().radius())
}

fn wire_camera(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<SolidModel>();
    let c = ctx.clone();
    model.on_orbit(move |dx, dy| {
        let pose = current_pose(&c);
        // Which way up the picture is, is taken once, at the first step of the drag; the
        // drag ends at the next hover (the pointer moves with no button down).
        let drag = VIEWS.with(|cell| {
            *cell
                .borrow_mut()
                .orbit_drag
                .get_or_insert_with(|| camera::OrbitDrag::begin(pose))
        });
        set_pose(&c, drag.step(pose, dx, dy));
    });
    let c = ctx.clone();
    model.on_zoom(move |delta| {
        let pose = current_pose(&c);
        let distance = camera::zoom_step(pose.distance, delta, radius(), camera::FreeBand::FULL);
        set_pose(&c, CameraPose { distance, ..pose });
    });
    let c = ctx.clone();
    model.on_set_view(move |kind| {
        // An unknown pill leaves the camera as it is.
        if let Some(view) = camera::StandardView::from_index(kind) {
            let band = camera::FreeBand::FULL;
            let result = camera::standard_view(view, current_pose(&c), radius(), band);
            set_pose(&c, result.pose);
        }
    });
    let c = ctx.clone();
    model.on_reset_camera(move || set_pose(&c, camera::RESET_POSE));
    let c = ctx.clone();
    model.on_view_size_changed(move |width, height| {
        VIEWS.with(|cell| cell.borrow_mut().view_size = (width, height));
        request_refresh(&c);
    });
    let c = ctx.clone();
    model.on_options_changed(move || {
        report_cut_slider(&c);
        request_refresh(&c);
    });
    let c = ctx.clone();
    model.on_cut_slider_moved(move |handle| {
        if let Some(ui) = c.ui.upgrade() {
            // The handle counts cutting steps in cutting order; the stored cutoff is the
            // desktop's encoding of the same position (`pleochroma_web_core::cut_slider`).
            let step_count = cut_slider::published_step_count(&ui);
            ui.global::<SolidModel>()
                .set_tier_cutoff(tier_cutoff_for_handle(handle, step_count));
        }
        report_cut_slider(&c);
        request_refresh(&c);
    });
}

/// Reports a moved Cut slider to the running lesson. The slider's `cut-slider-moved` callback
/// and `options-changed` (Preform and Diagram panel pills) both come here. The pills leave the
/// cutoff alone, so nothing is raised for them. Cutting Mode's own moves do not use either
/// callback.
fn report_cut_slider(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let cutoff = ui.global::<SolidModel>().get_tier_cutoff();
    let shown = VIEWS.with(|cell| cell.borrow().seen.as_ref().map(|seen| seen.tier_cutoff));
    if shown.unwrap_or(MODEL_FINISHED) != cutoff {
        // The event for the new position (see `viewing_events::cut_slider_event`).
        let event = match cutoff {
            MODEL_ROUGH => events::CUT_SLIDER_ROUGH,
            MODEL_FINISHED => events::CUT_SLIDER_FINISHED,
            _ => events::CUT_SLIDER_STEP,
        };
        raise(ctx, event);
    }
}

/// Which view the pointer is over: `Some(true)` Diagram, `Some(false)` Solid.
fn on_diagram(ui: &AppWindow) -> Option<bool> {
    view_mode_for_tab(ui.global::<AppModel>().get_view_tab()).map(ViewMode::is_diagram)
}

/// What is under the pointer at logical `(x, y)` in the current view: the facet
/// id, and (Diagram only) the index-wheel tooth and the panel.
struct Hit {
    facet: Option<u32>,
    tooth: Option<u32>,
    panel: Option<pleochroma_solid::diagram2d::PanelKind>,
}

/// Resolves `(x, y)` against the last frame's pick buffers through the view's
/// `image-fit: contain` mapping.
fn hit_at(diagram: bool, x: f32, y: f32) -> Hit {
    VIEWS.with(|cell| hit_in(&cell.borrow(), diagram, x, y))
}

fn hit_in(views: &ViewsState, diagram: bool, x: f32, y: f32) -> Hit {
    let (view_w, view_h) = views.view_size;
    if diagram {
        let Some(frame) = &views.diagram else {
            return Hit {
                facet: None,
                tooth: None,
                panel: None,
            };
        };
        let pixel = contain_pixel(x, y, view_w, view_h, frame.width(), frame.height());
        Hit {
            facet: pixel.and_then(|(px, py)| frame.pick_at(px, py)),
            tooth: pixel.and_then(|(px, py)| frame.tooth_at(px, py)),
            panel: pixel.and_then(|(px, py)| frame.panel_at(px, py)),
        }
    } else {
        let facet = views.pick.as_ref().and_then(|pick| {
            contain_pixel(x, y, view_w, view_h, pick.width(), pick.height())
                .and_then(|(px, py)| pick.facet_at(px, py))
        });
        Hit {
            facet,
            tooth: None,
            panel: None,
        }
    }
}

/// Sets the tooltip of the Diagram (`diagram`) or of the Solid view.
pub(super) fn set_hover_text(ui: &AppWindow, diagram: bool, text: String) {
    let model = ui.global::<SolidModel>();
    if diagram {
        model.set_diagram_hover_text(text.into());
    } else {
        model.set_hover_text(text.into());
    }
}

/// The actual hit takes precedence over the last click in the same view.
fn readout(views: &ViewsState, diagram: bool, hit: Option<Hit>) -> String {
    let (facet, tooth) = hit.map_or((None, None), |hit| (hit.facet, hit.tooth));
    match (facet, tooth) {
        (Some(id), _) => views.facet_text(Some(id)),
        (None, Some(index)) => format!("Index {index}"),
        (None, None) => views.facet_text(if diagram { views.diagram_pick } else { views.solid_pick }),
    }
}

/// A new frame may change the text or the facet under a pointer that has not moved.
pub(super) fn refresh_readouts(ui: &AppWindow, views: &ViewsState) {
    let active = on_diagram(ui);
    for diagram in [false, true] {
        let hit = views
            .pointer
            .filter(|(on_diagram, _)| *on_diagram == diagram && active == Some(diagram))
            .map(|(_, (x, y))| hit_in(views, diagram, x, y));
        set_hover_text(ui, diagram, readout(views, diagram, hit));
    }
}

/// Hover: highlight the facet under the pointer and show its text; off every
/// facet, the Diagram names a hovered wheel tooth ("Index 12"), otherwise the last
/// clicked facet's label stays readable (the desktop's rule).
fn hover(ctx: &Ctx, ui: &AppWindow, x: f32, y: f32) {
    let Some(diagram) = on_diagram(ui) else {
        return;
    };
    let hit = hit_at(diagram, x, y);
    let text = VIEWS.with(|cell| {
        let mut views = cell.borrow_mut();
        // The pointer moves with no button down: an orbit drag is over.
        views.orbit_drag = None;
        views.pointer = Some((diagram, (x, y)));
        if views.overlay.hovered != hit.facet {
            views.overlay.hovered = hit.facet;
            views.overlay_dirty = true;
        }
        readout(&views, diagram, Some(hit))
    });
    set_hover_text(ui, diagram, text);
    request_refresh(ctx);
}

fn wire_pointer(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<SolidModel>();
    let c = ctx.clone();
    model.on_hover(move |x, y| {
        if let Some(ui) = c.ui.upgrade() {
            hover(&c, &ui, x, y);
        }
    });
    let c = ctx.clone();
    model.on_pointer_left(move || {
        let changed = VIEWS.with(|cell| {
            let mut views = cell.borrow_mut();
            views.orbit_drag = None;
            views.pointer = None;
            let changed = views.overlay.hovered.take().is_some();
            views.overlay_dirty |= changed;
            if let Some(ui) = c.ui.upgrade() {
                refresh_readouts(&ui, &views);
            }
            changed
        });
        if changed {
            request_refresh(&c);
        }
    });
    let c = ctx.clone();
    model.on_click(move |x, y| {
        if let Some(ui) = c.ui.upgrade() {
            click(&c, &ui, x, y);
        }
    });
    let c = ctx.clone();
    model.on_double_click(move |x, y| {
        let Some(ui) = c.ui.upgrade() else {
            return;
        };
        if on_diagram(&ui) != Some(true) {
            return;
        }
        let model = ui.global::<SolidModel>();
        let next = panel_index_or_none(toggle_enlarged_panel(
            panel_kind_from_index(model.get_enlarged_panel()),
            hit_at(true, x, y).panel,
        ));
        model.set_enlarged_panel(next);
        // A lesson step may wait for a panel to be enlarged (not for it to go back to all
        // three). The pills report it from Slint (`diagram_toolbar.slint`).
        if next >= 0 {
            raise(&c, events::DIAGRAM_PANEL_ENLARGED);
        }
        request_refresh(&c);
    });
}

/// A click: a facet selects it (highlight) and its tier (the tier list); in the
/// Diagram a wheel tooth is reported in `SolidModel.clicked-tooth`; a click on
/// nothing clears the selection (the desktop's rules for both views).
fn click(ctx: &Ctx, ui: &AppWindow, x: f32, y: f32) {
    let Some(diagram) = on_diagram(ui) else {
        return;
    };
    // While the Slice tool holds a provisional tier the frame's facet -> tier table may
    // name that tier (an index the design does not have), so a click selects nothing
    // until Keep or Discard.
    if VIEWS.with(|cell| cell.borrow().manip.has_provisional()) {
        return;
    }
    let hit = hit_at(diagram, x, y);
    let model = ui.global::<SolidModel>();
    if diagram && hit.facet.is_none() {
        if let Some(tooth) = hit.tooth {
            model.set_clicked_tooth(i32::try_from(tooth).unwrap_or(-1));
            return;
        }
        model.set_clicked_tooth(-1);
    }
    let (tier, label) = VIEWS.with(|cell| {
        let mut views = cell.borrow_mut();
        views.overlay.selected_facet = hit.facet;
        if diagram && hit.facet.is_none() {
            views.overlay.hovered = None;
        }
        if !diagram {
            // The facet the drag handles sit on (a miss forgets it).
            views.manip.remember_facet(hit.facet);
        }
        views.overlay_dirty = true;
        let tier = hit.facet.and_then(|facet| {
            views
                .tables
                .facet_tier
                .get(facet as usize)
                .copied()
                .flatten()
        });
        if diagram {
            views.diagram_pick = hit.facet;
        } else {
            views.solid_pick = hit.facet;
        }
        (tier, views.facet_text(hit.facet))
    });
    set_hover_text(ui, diagram, label);
    match (hit.facet, tier) {
        // A facet with no tier (a preform plane) stays lit but selects nothing new.
        (Some(_), None) => request_refresh(ctx),
        (Some(_), Some(tier)) => {
            super::select_tier(ctx, Some(tier));
            // A lesson step may wait for a facet to be picked, and for the tier it selects.
            // The tier table's own click reports itself (`editor::selection::select`); this
            // path does not go through it.
            raise(ctx, events::FACET_PICKED);
            raise(ctx, events::TIER_SELECTED);
        }
        (None, _) => super::select_tier(ctx, None),
    }
}

fn wire_selection(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<SolidModel>();
    let c = ctx.clone();
    model.on_step_selection(move |delta| {
        let next = {
            let app = c.state.borrow();
            let count = app
                .design
                .as_ref()
                .map_or(0, |d| d.session.design.tiers.len());
            step_selection(app.selected_tier, delta, count)
        };
        super::select_tier(&c, next);
        // The arrow keys in a view select a tier like a click does (the desktop reports every
        // route); clearing the selection is not a selection.
        if next.is_some() {
            raise(&c, events::TIER_SELECTED);
        }
    });
    let c = ctx.clone();
    model.on_clear_selection(move || super::select_tier(&c, None));
}
