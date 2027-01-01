//! Wires every `AppModel` callback to the state: file actions to `crate::io`,
//! New Design to `EditorSession::from_template`, undo/redo to the session, and the
//! settings/camera/viewport callbacks to [`WebApp`](super::state::WebApp). Also the
//! entry point of Cutting Mode's own callbacks (`crate::editor::cutting_mode::wire`).
//!
//! Each handler mutates inside a short `borrow_mut()`, then pushes and persists.

use super::{
    Ctx,
    persist::schedule_save,
    push::{MessageKind, push_all, show_message},
    solve::auto_solve,
    state::{DesignSource, DesignState, StepKind},
};
use crate::{
    AppModel, AppWindow, RenderModel,
    editor::{
        edit::{Dirty, finish_edit_after_solve},
        guide,
    },
    io,
    render::viewport,
};
use pleochroma::optics::raytracer::LightingPreset;
use pleochroma_cut_core::FreshDesignSpec;
use pleochroma_editor::{
    EditorSession,
    guide::{
        NEW_DESIGN_CREATED,
        viewing_events::{DESIGN_REPLACED, LIGHTING_PRESET_CHOSEN, LIVE_RENDER_OPENED},
    },
    loading::{parse_new_design_form, parse_preform_form},
    templates::{template_cards, template_spec},
};
use pleochroma_render_jobs::job_view::EndReason;
use pleochroma_web_core::{
    advanced_in_use, interface_scale,
    settings::surface_glare_from_percent,
};
use slint::{ComponentHandle, TimerMode};

/// The desktop New Design dialog's preform defaults (`ui/models/editor.slint`:
/// shape 1, half-width 1.50, L/W 1.00, depth 1.50) and its fixed cylinder side count.
const NEW_PREFORM: (i32, &str, &str, &str, usize) = (1, "1.50", "1.00", "1.50", 96);

/// The New Design spec for gallery card `template_index`: the dialog's default
/// preform, and either the dialog's default gear/symmetry/mirror (96, 8, on) for
/// "Empty" or the template's own (the desktop dialog locks them to it).
fn new_design_spec(template_index: i32) -> Result<FreshDesignSpec, String> {
    let (shape, half_width, lw, depth, sides) = NEW_PREFORM;
    let preform = parse_preform_form(shape, half_width, lw, depth, sides)?;
    let (gear, symmetry, mirror) = template_spec(template_index).map_or((96, 8, true), |t| {
        (t.gear_teeth, t.symmetry_order, t.mirror)
    });
    parse_new_design_form(gear, preform, &symmetry.to_string(), mirror, 0)
}

/// Gallery "Create": replaces the design with a new one from card `template_index`,
/// after the unsaved-changes dialog (`crate::editor::unsaved`) when there are edits to
/// lose.
fn create_new_design(ctx: &Ctx, template_index: i32) {
    let c = ctx.clone();
    crate::editor::unsaved::confirm_discard(ctx, move || install_new_design(&c, template_index));
}

/// [`create_new_design`]'s second half, once nothing unsaved is at stake.
fn install_new_design(ctx: &Ctx, template_index: i32) {
    let spec = match new_design_spec(template_index) {
        Ok(spec) => spec,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let name = template_cards()
        .into_iter()
        .nth(usize::try_from(template_index).unwrap_or(0))
        .map_or_else(|| "Empty".to_string(), |card| card.name);
    let session = match EditorSession::try_from_template(spec, template_index) {
        Ok(session) => session,
        Err(error) => {
            show_message(ctx, MessageKind::Error, &error.to_string());
            return;
        }
    };
    {
        let mut app = ctx.state.borrow_mut();
        app.replace_design(
            DesignState::new(session, DesignSource::Template(name.clone())).with_design_uuid(
                None,
                || {
                    pleochroma_web_core::design_meta::uuid_v4_from_bytes(
                        crate::platform::random_bytes(),
                    )
                },
            ),
        );
        // A design the user just created is unsaved until the first save.
        if let Some(design) = app.design.as_mut() {
            design.session.mark_unsaved();
        }
    }
    // The Rough Planner hides when a new design replaces the open one.
    crate::planner::hide(ctx);
    crate::editor::sweep::design_changed(ctx);
    if let Some(ui) = ctx.ui.upgrade() {
        push_all(&ui, &ctx.state.borrow());
    }
    auto_solve(ctx);
    schedule_save(ctx);
    show_message(ctx, MessageKind::Success, &format!("New design: {name}."));
    // The design was replaced wholesale (the New Design dialog's path reports the same event).
    guide::raise(ctx, DESIGN_REPLACED);
    // Apply the lighting the library remembers for the new design (or bring back the normal one).
    crate::render::design_lighting::design_opened(ctx);
    crate::editor::raw_text::design_moved(ctx);
    // The guided walkthrough's first step waits for exactly this event.
    guide::notify(ctx, NEW_DESIGN_CREATED);
}

/// Undo (`redo == false`) or redo through the session.
fn undo_redo(ctx: &Ctx, redo: bool) {
    let outcome = {
        let mut app = ctx.state.borrow_mut();
        let Some(design) = app.design.as_mut() else {
            return;
        };
        if redo {
            design.session.redo()
        } else {
            design.session.undo()
        }
    };
    match outcome {
        Ok(Some(_change)) => {
            // A finish-only step (material, effects, frosting, surface) moves no mast: a
            // solved design stays solved, in either direction.
            ctx.state.borrow_mut().keep_solve_after_step(if redo {
                StepKind::Redone
            } else {
                StepKind::Undone
            });
            // A step through the history changes the design like any edit, so it ends like one:
            // the views, the results made for the old design and the lesson's goal follow it.
            finish_edit_after_solve(ctx, Dirty::All);
        }
        Ok(None) => {}
        Err(e) => show_message(
            ctx,
            MessageKind::Error,
            &format!("Cannot {}: {e}", if redo { "redo" } else { "undo" }),
        ),
    }
}

/// The file actions: open, the saves, and the PNG export dialog.
fn wire_file_actions(model: &AppModel<'_>, ctx: &Ctx) {
    let c = ctx.clone();
    model.on_open_file(move || io::picker::pick_and_open(&c));
    let c = ctx.clone();
    model.on_save_asc(move || {
        if crate::editor::settle_typed(&c) {
            io::save::save_asc(&c);
        }
    });
    let c = ctx.clone();
    model.on_save_gcs(move || {
        if crate::editor::settle_typed(&c) {
            io::save::save_gcs(&c);
        }
    });
    let c = ctx.clone();
    model.on_save_design(move || {
        if crate::editor::settle_typed(&c) {
            io::save::save_design(&c);
        }
    });
    let c = ctx.clone();
    model.on_download_cutting_sheet(move || {
        if crate::editor::settle_typed(&c) {
            io::save::download_cutting_sheet(&c);
        }
    });
    let c = ctx.clone();
    model.on_download_cutting_sheet_pdf(move || {
        if crate::editor::settle_typed(&c) {
            io::save::download_cutting_sheet_pdf(&c);
        }
    });
    let c = ctx.clone();
    model.on_download_diagram(move || {
        if crate::editor::settle_typed(&c) {
            io::save::download_diagram(&c);
        }
    });
    let c = ctx.clone();
    model.on_open_licenses(move || {
        if let Err(e) = crate::platform::out::open_tab(io::download::LICENSES_URL) {
            show_message(
                &c,
                MessageKind::Error,
                &format!("Cannot open the licenses: {e}"),
            );
        }
    });
    let c = ctx.clone();
    model.on_export_png(move || {
        if crate::editor::settle_typed(&c) {
            crate::render::open_export_dialog(&c);
        }
    });
    let c = ctx.clone();
    model.on_new_design(move |index| create_new_design(&c, index));
    let c = ctx.clone();
    model.on_undo(move || {
        if crate::editor::settle_typed(&c) {
            undo_redo(&c, false);
        }
    });
    let c = ctx.clone();
    model.on_redo(move || {
        if crate::editor::settle_typed(&c) {
            undo_redo(&c, true);
        }
    });
    let c = ctx.clone();
    model.on_dismiss_message(move || {
        c.timers.toast.stop();
        if let Some(ui) = c.ui.upgrade() {
            ui.global::<AppModel>().set_toast_visible(false);
        }
    });
}

/// Material, lighting and view tab: stored by name/label in the settings, then
/// persisted. The renderer re-renders on these.
fn wire_settings(model: &AppModel<'_>, ctx: &Ctx) {
    let c = ctx.clone();
    model.on_material_changed(move |index, label| {
        crate::render::live::header_material::choose(&c, index, label.as_str());
    });
    let c = ctx.clone();
    model.on_lighting_changed(move |index| {
        let rig = LightingPreset::from_index(index).label();
        // A chosen lighting ends a job's view; the new look counts from the person's own.
        let ended = crate::render::job_view::end(&c, EndReason::LightingChosen);
        c.state.borrow_mut().settings.lighting = rig.to_string();
        // A rig picked from the list is the new normal lighting.
        crate::render::design_lighting::normal_lighting_chosen(rig);
        schedule_save(&c);
        if ended {
            crate::render::job_view::push_look(&c);
        }
        // A lesson step may wait for a lighting rig to be chosen (the header's list and the
        // Render Settings panel's list both report here).
        guide::raise(&c, LIGHTING_PRESET_CHOSEN);
    });
    let c = ctx.clone();
    model.on_view_tab_changed(move |tab| {
        c.state.borrow_mut().settings.view_tab = tab.clamp(0, 2);
        schedule_save(&c);
        // A lesson step may wait for the Render tab to be shown.
        if tab == 0 {
            guide::raise(&c, LIVE_RENDER_OPENED);
        }
        // Show Surface Finish follows the tab: the Render and Solid tabs draw it, the
        // Diagram tab none (`views::surface_overlay`).
        if let Some(ui) = c.ui.upgrade() {
            crate::views::surface_overlay::refresh(&ui, &c);
            crate::views::axis_overlay::refresh(&c);
        }
        // A lesson step may wait for the view, whichever route chose it.
        guide::check_progress(&c);
    });
}

/// The render settings panel's surface-glare slider: its snapped percent becomes the stored
/// glare fraction, then the settings persist (which also asks the renderer to sync, so the
/// live view re-renders). A value equal to the stored one -- the slider echoing a push --
/// changes nothing.
fn wire_surface_glare(ui: &AppWindow, ctx: &Ctx) {
    let c = ctx.clone();
    ui.global::<RenderModel>()
        .on_surface_glare_edited(move |percent| {
            let glare = surface_glare_from_percent(percent);
            let hidden = {
                let mut app = c.state.borrow_mut();
                if app.settings.surface_glare.to_bits() == glare.to_bits() {
                    return;
                }
                app.settings.surface_glare = glare;
                advanced_in_use::render(&app.settings)
            };
            if let Some(ui) = c.ui.upgrade() {
                ui.global::<RenderModel>().set_advanced_in_use(hidden);
            }
            schedule_save(&c);
        });
}

/// Orbit and viewport size: kept in `WebApp::view` for the renderer; the
/// camera is also persisted with the settings. Resizes are debounced and clamped
/// (`crate::render::viewport`). Both the Solid tab's camera moves and the Render tab's orbit
/// raise `camera-changed`, and each move redraws the Show Surface Finish marks and the
/// Crystal Axis overlay.
fn wire_viewport(model: &AppModel<'_>, ctx: &Ctx) {
    let c = ctx.clone();
    model.on_camera_changed(move |yaw, pitch, distance| {
        {
            let mut app = c.state.borrow_mut();
            app.view.yaw = yaw;
            app.view.pitch = pitch;
            app.view.distance = distance;
            app.settings.camera_yaw = yaw;
            app.settings.camera_pitch = pitch;
            app.settings.camera_distance = distance;
        }
        schedule_save(&c);
        if let Some(ui) = c.ui.upgrade() {
            crate::views::surface_overlay::refresh(&ui, &c);
            crate::views::axis_overlay::refresh(&c);
        }
    });
    let c = ctx.clone();
    model.on_render_size_changed(move |logical_width, logical_height| {
        c.state.borrow_mut().render_view_size = (logical_width, logical_height);
        let settle = c.clone();
        c.timers.resize.start(
            TimerMode::SingleShot,
            viewport::RESIZE_DEBOUNCE,
            move || {
                let Some(ui) = settle.ui.upgrade() else {
                    return;
                };
                let percent = settle.state.borrow().preferences.ui_scale_percent;
                let ui_ratio = if percent == 0 {
                    1.0
                } else {
                    f32::from(percent) / 100.0
                };
                let raster_ratio =
                    interface_scale::raster_ratio(ui.window().scale_factor(), ui_ratio);
                let (width, height) =
                    viewport::clamp_render_dims(logical_width, logical_height, raster_ratio);
                {
                    let mut app = settle.state.borrow_mut();
                    app.view.render_width = width;
                    app.view.render_height = height;
                }
                crate::render::request_sync(&settle);
                crate::views::surface_overlay::refresh(&ui, &settle);
                crate::views::axis_overlay::refresh(&settle);
            },
        );
    });
}

/// Registers every `AppModel` callback, and Cutting Mode's (its header button, menu item and
/// shortcut all call `CuttingModeModel.open-cutting-mode()`, whose `open-requested` is answered
/// there).
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<AppModel>();
    wire_file_actions(&model, ctx);
    wire_settings(&model, ctx);
    wire_surface_glare(ui, ctx);
    wire_viewport(&model, ctx);
    crate::editor::cutting_mode::wire(ui, ctx);
}
