//! "Edit Material..." and "Duplicate as Custom..." open the Material Editor on the right
//! material.

use super::{
    super::editor::{Card, show_edit_tab, template_design},
    open_on,
};
use crate::support::{Ctx, SecondaryWindow, WindowView, app::pump, driving, effects::Credit};
use pleochroma_cut::{
    MainWindow, MaterialReferenceModel, ViewportModel, harness_routes::control::Control,
    harness_support,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::time::Duration;

/// The user's own material of the scenario.
const OWN: &str = "Harness Melon";
/// The editor's component.
const EDITOR: &str = "MaterialEditorDialog";
/// How long the editor may take to open or close.
const SETTLE: Duration = Duration::from_secs(30);

/// Presses `label` in the Material Reference, which drives `callback`, and waits for the editor.
fn open_editor_by(ctx: &mut Ctx<'_>, ui: &MainWindow, label: &str, callback: &str) -> bool {
    let control = Control::named(label).in_window(SecondaryWindow::MaterialReference);
    let credit = match driving::press(ctx.app, control) {
        Ok(credit) => credit.drives(callback),
        Err(why) => {
            ctx.expect(false, "mr-editor-button", why);
            return false;
        }
    };
    let viewport = ui.global::<ViewportModel>();
    let open = ctx.wait_for("the Material Editor opens", SETTLE, || {
        viewport.get_material_editor_open()
    });
    credit.judge(open);
    if open {
        pump(300);
        // The one callback that opens the editor; each of the two buttons goes through it.
        Credit::callback("ViewportModel.open_material_editor_on").verified();
    }
    open
}

/// The text of the editor's name field.
fn name_field(ctx: &Ctx<'_>) -> Option<String> {
    let field = Control::named("Material Name").inside_component(EDITOR);
    driving::field_text(ctx.app, field)
}

fn expect_name(ctx: &mut Ctx<'_>, wanted: &str) {
    let name = name_field(ctx);
    ctx.expect(
        name.as_deref() == Some(wanted),
        "mr-editor-name",
        format!("the name field reads {name:?}, not {wanted:?}"),
    );
}

/// Presses `control` in the editor; a finding when it is not there.
fn press_to_close(ctx: &mut Ctx<'_>, control: Control<'_>) -> Option<Credit> {
    match driving::press(ctx.app, control) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "mr-editor-cancel", why);
            None
        }
    }
}

/// Closes the editor with its "Cancel". A new material (`is_new`) counts as edited, so the
/// editor asks first and is closed with "Discard".
fn close_editor(ctx: &mut Ctx<'_>, ui: &MainWindow, is_new: bool) -> bool {
    let cancel = Control::named("Cancel").inside_component(EDITOR);
    let Some(mut credit) = press_to_close(ctx, cancel) else {
        return false;
    };
    if is_new {
        let asked = ctx.wait_for("the editor asks before discarding", SETTLE, || {
            WindowView::of("MainWindow", ui).has("Discard")
        });
        credit.judge(asked);
        if !asked {
            return false;
        }
        let discard = Control::named("Discard").inside_component("ConfirmActionDialog");
        let Some(next) = press_to_close(ctx, discard) else {
            return false;
        };
        credit = next;
    }
    let viewport = ui.global::<ViewportModel>();
    let closed = ctx.wait_for("the Material Editor closes", SETTLE, || {
        !viewport.get_material_editor_open()
    });
    credit.judge(closed);
    pump(200);
    closed
}

/// "Edit Material..." on the user's own material: the editor shows that material.
fn edit_own(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if open_on(ctx, ui, OWN).is_none()
        || !open_editor_by(
            ctx,
            ui,
            "Edit Material...",
            "MaterialReferenceModel.edit_material",
        )
    {
        return false;
    }
    expect_name(ctx, OWN);
    let ri = ui.global::<ViewportModel>().get_selected_custom_material_ri();
    ctx.expect(
        (ri - 1.55).abs() < 1e-3,
        "mr-editor-ri",
        format!("the editor shows the refractive index {ri}, not 1.55"),
    );
    close_editor(ctx, ui, false)
}

/// "Duplicate as Custom..." on a built-in material opens a copy and stores nothing.
fn duplicate_built_in(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if open_on(ctx, ui, "Diamond").is_none()
        || !open_editor_by(
            ctx,
            ui,
            "Duplicate as Custom...",
            "MaterialReferenceModel.duplicate_as_custom",
        )
    {
        return false;
    }
    let stored = Database::new(harness_support::database_path().to_str())
        .ok()
        .and_then(|db| db.get_custom_material("Custom Diamond").ok());
    ctx.expect(
        stored.is_some_and(|row| row.is_none()),
        "mr-duplicate-stored",
        "Duplicate as Custom stored a material before Save",
    );
    close_editor(ctx, ui, true)
}

/// "Duplicate as Custom..." on the details page of the user's own material names the copy.
fn duplicate_own_from_details(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let Some(window) = open_on(ctx, ui, OWN) else {
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    model.invoke_row_opened(model.get_selected());
    // The page is built off the window thread; the table has no copy button for an own material.
    if !ctx.wait_for("the details page opens", SETTLE, || model.get_page() == 1) {
        return;
    }
    pump(300);
    if !open_editor_by(
        ctx,
        ui,
        "Duplicate as Custom...",
        "MaterialReferenceModel.duplicate_as_custom",
    ) {
        return;
    }
    expect_name(ctx, "Harness Melon Copy");
    close_editor(ctx, ui, true);
}

/// The two buttons of the Material Reference open the editor: on the own material, on a copy
/// of a built-in material and on a copy of the own one.
pub(super) fn run(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("a patterned material", |_| {
        harness_support::seed_patterned_material(OWN)
    }) {
        return;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if edit_own(ctx, &ui) && duplicate_built_in(ctx, &ui) {
        duplicate_own_from_details(ctx, &ui);
    }
    ctx.check_health("the Material Editor from the Material Reference");
}
