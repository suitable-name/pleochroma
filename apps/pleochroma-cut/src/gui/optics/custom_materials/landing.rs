//! What the material editor does with the answer of a save or delete, on the window thread, and
//! what follows the dialog's answer to the overwrite question and its closing.
//!
//! Both landings end the busy state first and give the drafts the job took back to the editor.
//! A stored change raises `ViewportModel.material_editor_done`, on which the editor closes.

use super::{
    Drafts, handle_saved_custom_material, judge_name,
    save::{SaveStep, publish_deleted_material},
    start_save,
    transaction::EditorSource,
};
use crate::{
    BodyColorEditorModel, ColorEditorHost, EditorModel, MainWindow, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::Lost,
        messages::MessageKind,
        optics::draft_session::DraftSession,
        refresh_material_options,
        render::{
            material::{forget_library_material, show_traced_facts},
            render_body_color,
        },
        show_toast,
        startup_settings::show_traced_material,
        tutorial_events::raise,
    },
};
use pleochroma_editor::{guide::viewing_events as events, material_editor::deleted_toast};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// Puts each draft back into its slot, unless the slot holds a newer one meanwhile.
fn give_back(drafts: &DraftSession, taken: Drafts) {
    drafts.with_drafts(|held| {
        if matches!(held.source, EditorSource::Blank) {
            held.source = taken.source;
        }
    });
}

/// Wires the answers to the overwrite question and the dialog's closing.
pub(super) fn setup(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, drafts: &DraftSession) {
    let model = ui.global::<ViewportModel>();
    let ui_weak = ui.as_weak();
    let render_ctx = Arc::clone(render_ctx);
    let confirmed = drafts.clone();
    model.on_overwrite_confirmed(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let Some((form, destination)) = confirmed.with_drafts(|held| held.asked.take()) else {
            return;
        };
        ui.global::<ViewportModel>()
            .set_material_overwrite_asked("".into());
        start_save(&ui, &render_ctx, &confirmed, *form, Some(destination));
    });
    let ui_weak = ui.as_weak();
    let declined = drafts.clone();
    model.on_overwrite_declined(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if declined.with_drafts(|held| held.asked.take()).is_some() {
            ui.global::<ViewportModel>()
                .set_material_overwrite_asked("".into());
        }
    });
    let ui_weak = ui.as_weak();
    let closed = drafts.clone();
    model.on_material_editor_closed(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        closed.clear();
        // The dialog's color editor goes with the dialog.
        ui.global::<BodyColorEditorModel>()
            .invoke_close_requested(ColorEditorHost::MaterialDialog);
        let model = ui.global::<ViewportModel>();
        model.set_material_overwrite_asked("".into());
        model.invoke_selected_material_changed();
    });
}

/// Raises the number on which the open editor closes.
fn tell_editor_done(ui: &MainWindow) {
    let model = ui.global::<ViewportModel>();
    model.set_material_editor_done(model.get_material_editor_done().wrapping_add(1));
}

/// Rechecks the typed name using the drafts available after the worker finishes.
fn judge_current_name(ui: &MainWindow, drafts: &DraftSession) {
    if ui.global::<ViewportModel>().get_material_editor_open()
        && let Some(name) = drafts.last_typed_name()
    {
        judge_name(ui, drafts, &name);
    }
}

/// Tells a job that never answered. It took the drafts with it, so an open editor cannot save
/// again until the material is picked anew.
fn tell_lost(ui: &MainWindow, lost: &Lost, what: &str) {
    let sentence = lost.sentence(what);
    show_toast(ui, &sentence, MessageKind::Error);
    let model = ui.global::<ViewportModel>();
    if model.get_material_editor_open() {
        model.set_material_draft_error(sentence.into());
    }
}

/// Takes the answer of a save: publishes what was stored, or says why nothing was.
pub(super) fn land_save(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    drafts: &DraftSession,
    answer: Result<(Drafts, Result<SaveStep, String>), Lost>,
) {
    ui.global::<ViewportModel>().set_material_saving(false);
    let (taken, committed) = match answer {
        Ok(answer) => answer,
        Err(lost) => {
            judge_current_name(ui, drafts);
            tell_lost(ui, &lost, "The material could not be saved");
            return;
        }
    };
    give_back(drafts, taken);
    let outcome = match committed {
        Ok(SaveStep::Stored(committed)) => committed.publish(render_ctx),
        Ok(SaveStep::AsksOverwrite { form, destination }) => {
            judge_current_name(ui, drafts);
            let name = form.name.trim().to_owned();
            drafts.with_drafts(|held| held.asked = Some((form, destination)));
            ui.global::<ViewportModel>()
                .set_material_overwrite_asked(name.into());
            return;
        }
        Err(error) => {
            judge_current_name(ui, drafts);
            show_toast(ui, &error, MessageKind::Error);
            return;
        }
    };
    handle_saved_custom_material(ui, render_ctx, &outcome);
    // A tutorial step may wait for a material to be saved, one for a material saved from typed
    // coefficients and one for a changed curve.
    raise(ui, events::CUSTOM_MATERIAL_SAVED);
    if outcome.authored.typed_coefficients {
        raise(ui, events::COEFFICIENT_MATERIAL_SAVED);
    }
    if outcome.authored.axis_curve_changed {
        raise(ui, events::AXIS_CURVE_SAVED);
    }
    tell_editor_done(ui);
}

/// Takes the answer of a delete of `name`.
pub(super) fn land_delete(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    drafts: &DraftSession,
    name: &str,
    answer: Result<(Drafts, Result<bool, String>), Lost>,
) {
    ui.global::<ViewportModel>().set_material_saving(false);
    let (taken, deleted) = match answer {
        Ok(answer) => answer,
        Err(lost) => {
            judge_current_name(ui, drafts);
            tell_lost(ui, &lost, "The material could not be deleted");
            return;
        }
    };
    give_back(drafts, taken);
    let outcome = match deleted {
        Ok(existed) => publish_deleted_material(render_ctx, name, existed),
        Err(error) => {
            judge_current_name(ui, drafts);
            show_toast(ui, &error, MessageKind::Error);
            return;
        }
    };
    if !outcome.existed {
        judge_current_name(ui, drafts);
        show_toast(
            ui,
            &format!("'{name}' is no longer a saved material."),
            MessageKind::Error,
        );
        return;
    }
    refresh_material_options(ui, &outcome.custom_list);
    let traced = RenderContext::lock(render_ctx).material_name.clone();
    show_traced_material(ui, &traced);
    show_traced_facts(ui, render_ctx);
    forget_library_material(name);
    crate::gui::material_reference::materials_changed();
    if outcome.was_traced {
        follow_deleted_material(ui, render_ctx);
    }
    show_toast(ui, &deleted_toast(name), MessageKind::Info);
    tell_editor_done(ui);
}

/// The deleted material was the traced one: a preview in it ends, a library row is shown as it
/// is now and the open design asks its own rule. The render context is unlocked at each step.
fn follow_deleted_material(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let model = ui.global::<ViewportModel>();
    if model.get_previewing() {
        model.set_viewport_material_linked(true);
        render_body_color::clear_view_color(render_ctx);
    }
    ui.global::<EditorModel>().invoke_resync_render_material();
}

#[cfg(test)]
mod tests;
