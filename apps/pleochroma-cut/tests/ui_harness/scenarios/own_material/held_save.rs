//! Material Editor saves while the design library is held or a name is taken during editing.

use super::{SETTLE, open_editor, saved_answer_is_there, template};
use crate::{
    scenarios::vault_held_save::{event_loop_marker, store_material_elsewhere},
    support::{
        Ctx,
        app::{pump, wait_until},
    },
};
use pleochroma_cut::{MainWindow, ViewportModel, harness_support};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

fn invoke_save(viewport: &ViewportModel<'_>, name: &str, ri: f32) {
    viewport.invoke_save_custom_material(name.into(), ri, 0.01, 0.0, 0, 0, 0, 0.0, 3.5, false);
}

fn save_button_reads_saving(ctx: &Ctx<'_>) -> bool {
    ctx.app.main_view().controls().iter().any(|control| {
        control.role == AccessibleRole::Button && !control.enabled && control.label == "Saving..."
    })
}

/// The editor's Save returns while another thread holds the library: the dialog stays open
/// and says so, and closes once the material is stored. Fails when the save writes on the
/// window thread or the dialog closes before the answer.
fn held_save_closes_on_the_answer(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    const NAME: &str = "Held Probe";
    let viewport = ui.global::<ViewportModel>();
    if !open_editor(ctx, ui) {
        return false;
    }
    viewport.invoke_material_name_edited(NAME.into());
    let Some(hold) = harness_support::hold_design_library(Duration::from_secs(20)) else {
        return ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
    };
    invoke_save(&viewport, NAME, 1.62);
    pump(200);
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker
            && hold.still_held()
            && viewport.get_material_editor_open()
            && save_button_reads_saving(ctx),
        "material-save-window-thread",
        "the editor waited for the design library, or does not say that it saves",
    );
    drop(hold);
    let closed = wait_until(SETTLE, || !viewport.get_material_editor_open());
    let listed = viewport
        .get_material_options()
        .iter()
        .any(|option| option.as_str() == NAME);
    ctx.expect(
        closed && listed,
        "material-save-closes",
        format!("closed = {closed}, listed = {listed}"),
    )
}

/// A name stored meanwhile is asked about and the dialog stays open; "Overwrite" saves it.
fn a_taken_name_keeps_the_editor_open(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    const NAME: &str = "Stored Later";
    let viewport = ui.global::<ViewportModel>();
    if !open_editor(ctx, ui) {
        return;
    }
    viewport.invoke_material_name_edited(NAME.into());
    if !store_material_elsewhere(ctx) {
        return;
    }
    invoke_save(&viewport, NAME, 1.62);
    let answered = saved_answer_is_there(ui);
    pump(300);
    let asked = viewport.get_material_overwrite_asked();
    ctx.expect(
        answered && viewport.get_material_editor_open() && asked == NAME,
        "material-save-asks",
        format!("answered = {answered}, asked about {asked:?}"),
    );
    viewport.invoke_overwrite_confirmed();
    let closed = wait_until(SETTLE, || !viewport.get_material_editor_open());
    ctx.expect(
        closed,
        "material-save-again",
        format!(
            "Overwrite left the editor open: {:?}",
            ui.get_toast_message()
        ),
    );
}

pub(super) fn the_material_editor_saves_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    let Some(ui) = template(ctx) else {
        return;
    };
    if held_save_closes_on_the_answer(ctx, &ui) {
        a_taken_name_keeps_the_editor_open(ctx, &ui);
    }
    ctx.check_health("material editor saving with the library held");
}
