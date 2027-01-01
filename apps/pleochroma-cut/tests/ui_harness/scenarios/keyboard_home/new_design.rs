//! Scenario: Enter in a field of New Design creates the design in the wired window.

use crate::{
    scenarios::{dialogs::edit_design, editor::open_new_design_dialog},
    support::{
        Ctx,
        app::{pump, wait_until},
        driving,
    },
};
use pleochroma_cut::{
    EditorModel, MainWindow, TemplateGalleryModel, harness_routes::control::Control,
};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

/// Opens New Design on the first template, types 8 into the girdle width and presses Enter.
fn enter_eight(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if let Err(why) = open_new_design_dialog(ctx.app) {
        ctx.expect(false, "new-design-opens", why);
        return false;
    }
    ui.global::<EditorModel>().set_new_template_index(1);
    ui.global::<TemplateGalleryModel>().invoke_template_chosen(1);
    pump(200);
    let width = Control::named("Girdle Width in Millimeters").role(AccessibleRole::TextInput);
    match driving::type_into(ctx.app, width, "8") {
        Ok(credit) => {
            ctx.press("Return");
            pump(500);
            let editor = ui.global::<EditorModel>();
            let answered = wait_until(Duration::from_secs(15), || {
                editor.get_unsaved_dialog_open() || !editor.get_new_dialog_open()
            });
            credit.judge(answered);
            ctx.expect(answered, "new-design-enter", "Enter in the width did nothing")
        }
        Err(error) => ctx.expect(false, "control-missing", error),
    }
}

/// Fails if Enter in a field of New Design does nothing, or if the keys of a question asked
/// over the dialog do not come back to it.
pub(super) fn new_design_creates_on_enter_in_the_app(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !enter_eight(ctx, &ui) {
        return;
    }
    let width = || {
        editor
            .get_design_girdle_diameter_text()
            .parse::<f64>()
            .is_ok_and(|mm| (mm - 8.0).abs() < 1e-9)
    };
    let made = wait_until(Duration::from_secs(15), || {
        !editor.get_new_dialog_open() && editor.get_has_design() && width()
    });
    ctx.expect(
        made,
        "new-design-created",
        format!(
            "the girdle width is {:?}",
            editor.get_design_girdle_diameter_text()
        ),
    );
    if !edit_design(ctx) || !enter_eight(ctx, &ui) {
        return;
    }
    ctx.expect(
        editor.get_unsaved_dialog_open(),
        "new-design-asks",
        "an edited design is replaced without a question",
    );
    ctx.press("Escape");
    pump(300);
    ctx.expect(
        !editor.get_unsaved_dialog_open() && editor.get_new_dialog_open(),
        "new-design-question",
        "Escape should close the question only",
    );
    ctx.press("Escape");
    pump(300);
    ctx.expect(
        !editor.get_new_dialog_open(),
        "new-design-escape",
        "the second Escape did not close New Design",
    );
    ctx.check_health("new design from the keyboard");
}
