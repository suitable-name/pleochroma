//! Scenario: a custom material deleted under the open New Design dialog leaves no material
//! chosen, and nothing is cut until the cutter picks one.

use super::{press_last, press_last_or_report};
use crate::{
    scenarios::editor::open_new_design_dialog,
    support::{
        self, Ctx,
        app::{pump, wait_until},
        driving,
    },
};
use pleochroma_cut::{
    EditorModel, MainWindow, TemplateGalleryModel, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The custom material that is chosen and then deleted.
const GONE: &str = "Harness Gone";
/// A custom material that sorts in front of every built-in one.
const FRONT: &str = "AAA Harness Front";
/// What the dialog says once [`GONE`] is deleted.
const REMOVED: &str =
    "'Harness Gone' was removed from your materials. Pick another material.";

/// Saves the isotropic library material `name` with index `ri`.
fn save(ui: &MainWindow, name: &str, ri: f32) -> bool {
    let values = support::material_editor::Values {
        ri,
        gravity: 3.5,
        ..Default::default()
    };
    support::material_editor::save_new(ui, name, &values)
}

/// Where `name` stands in the dialog's material list.
fn position(ui: &MainWindow, name: &str) -> Option<i32> {
    ui.global::<TemplateGalleryModel>()
        .get_material_options()
        .iter()
        .position(|option| option.as_str() == name)
        .and_then(|index| i32::try_from(index).ok())
}

/// Picks `name` in the dialog's model, as a pick in the box does.
fn choose(ui: &MainWindow, name: &str) -> bool {
    let Some(index) = position(ui, name) else {
        return false;
    };
    let gallery = ui.global::<TemplateGalleryModel>();
    gallery.set_material_index(index);
    gallery.invoke_material_chosen(index);
    pump(200);
    true
}

/// What the dialog's Material box shows.
fn box_value(ctx: &Ctx<'_>) -> Option<String> {
    ctx.app
        .main_view()
        .by_label("Material")
        .into_iter()
        .rev()
        .find(|e| e.accessible_role() == Some(AccessibleRole::Combobox))
        .and_then(|e| e.accessible_value())
        .map(|value| value.to_string())
}

/// Whether the dialog's Create button takes a press.
fn create_enabled(ctx: &Ctx<'_>) -> Option<bool> {
    let dialog = ctx.app.main_view().root.query_descendants()
        .match_inherits("NewDesignDialog").find_first()?;
    dialog.query_descendants().match_accessible_role(AccessibleRole::Button)
        .match_accessible_label("Create").find_first()?.accessible_enabled()
}

/// A material listed in front of the chosen one leaves the chosen name shown.
fn a_new_material_keeps_the_choice(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let chosen = choose(ui, "Quartz");
    let saved = save(ui, FRONT, 1.6);
    pump(300);
    let index = ui.global::<TemplateGalleryModel>().get_material_index();
    let shown = box_value(ctx);
    let same_row = position(ui, "Quartz") == Some(index);
    let same_name = shown.as_deref() == Some("Quartz");
    ctx.expect(
        chosen && saved && same_row && same_name,
        "chosen-material-stays-shown",
        format!("chosen = {chosen}, saved = {saved}, index {index}, box {shown:?}"),
    );
}

/// Deleting the chosen material leaves the box empty and Create off.
fn delete_the_chosen_material(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let chosen = save(ui, GONE, 1.62) && choose(ui, GONE);
    let deleted = support::material_editor::delete(ui, GONE);
    let unlisted = wait_until(Duration::from_secs(10), || position(ui, GONE).is_none());
    pump(300);
    let gallery = ui.global::<TemplateGalleryModel>();
    let index = gallery.get_material_index();
    let note = gallery.get_material_note();
    let shown = box_value(ctx);
    let enabled = create_enabled(ctx);
    ctx.expect(
        chosen
            && deleted
            && unlisted
            && index == -1
            && shown.as_deref() == Some("")
            && note.as_str() == REMOVED
            && enabled == Some(false),
        "removed-material-leaves-no-choice",
        format!(
            "chosen = {chosen}, deleted = {deleted}, unlisted = {unlisted}, index {index}, \
             box {shown:?}, note {note:?}, Create enabled {enabled:?}"
        ),
    )
}

/// Presses Create with `text` as the girdle width, answers the unsaved-changes guard with
/// Discard; the error says why no new design 6.5 mm wide came up.
fn cuts_six_and_a_half(ctx: &Ctx<'_>, ui: &MainWindow, text: &str) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    open_new_design_dialog(ctx.app)?;
    ui.global::<TemplateGalleryModel>().set_width_text(text.into());
    pump(300);
    let before = harness_support::design_revision();
    let (_, create) = press_last(ctx.app, &["Create"])?;
    pump(300);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    let made = wait_until(Duration::from_secs(15), || {
        !editor.get_new_dialog_open()
            && harness_support::design_revision() != before
            && harness_support::editor_design().and_then(|design| design.girdle_diameter_mm)
                == Some(6.5)
    });
    create.judge(made);
    if made {
        Ok(())
    } else {
        Err("the new design did not come up".to_owned())
    }
}

/// The wired field reads a calculation and a decimal comma, and names a text it cannot read.
fn a_new_design_takes_a_calculated_width(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    const INVALID_WIDTH: &str = "Girdle Width 'abc' is not a number.";
    for text in ["13/2", "6,5"] {
        let made = cuts_six_and_a_half(ctx, ui, text);
        ctx.expect(
            made.is_ok(),
            "a-calculated-width-is-cut",
            format!("no 6.5 mm design from {text:?}: {made:?}"),
        );
    }
    if let Err(why) = open_new_design_dialog(ctx.app) {
        ctx.expect(false, "new-design-reopens", why);
        return;
    }
    let width = Control::named("Girdle Width in Millimeters").role(AccessibleRole::TextInput)
        .inside_component("NewDesignDialog");
    let typed = match driving::scroll_to(ctx.app, "NewDesignDialog", width)
        .and_then(|()| driving::type_into(ctx.app, width, "abc"))
    {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "an-unreadable-width-is-named", why);
            return;
        }
    };
    let problem = Control::named(INVALID_WIDTH)
        .role(AccessibleRole::Text)
        .inside_component("NewDesignDialog");
    let reached = driving::scroll_to(ctx.app, "NewDesignDialog", problem);
    let view = ctx.app.main_view();
    let visible = problem.find_all(&view).into_iter().any(|element| {
        let spot = view.spot(&element);
        spot.visible_rect().is_some_and(|shown| shown.h > 0.0 && (shown.h - spot.h).abs() < 0.5)
    });
    let draft = ui.global::<TemplateGalleryModel>().get_width_text();
    let enabled = create_enabled(ctx);
    let blocked = draft == "abc" && reached.is_ok() && visible && enabled == Some(false);
    typed.judge(blocked);
    ctx.expect(
        blocked,
        "an-unreadable-width-is-named",
        format!("draft {draft:?}, visibility of {INVALID_WIDTH:?}: {visible} ({reached:?}), Create enabled {enabled:?}"),
    );
}

pub(super) fn a_removed_material_leaves_no_choice_and_create_is_off(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>().set_new_template_index(1);
    if let Err(why) = open_new_design_dialog(ctx.app) {
        ctx.expect(false, "new-design-opens", why);
        return;
    }
    a_new_material_keeps_the_choice(ctx, &ui);
    if !delete_the_chosen_material(ctx, &ui) {
        return;
    }
    let mark = harness_support::message_mark();
    ui.global::<TemplateGalleryModel>()
        .invoke_create(1, 0, -1, "6.5".into());
    pump(300);
    ctx.expect_message(mark, "error", "Pick a material from the list.");
    let open = ui.global::<EditorModel>().get_new_dialog_open();
    ctx.expect(
        open,
        "create-without-a-material-is-refused",
        "the dialog closed on a Create without a material",
    );
    let chosen = choose(&ui, "Quartz");
    let Some(create) = press_last_or_report(ctx, &["Create"], "a-picked-material-is-cut") else {
        return;
    };
    let material = || harness_support::editor_design().and_then(|design| design.material.name);
    let made = wait_until(Duration::from_secs(15), || {
        material().as_deref() == Some("Quartz")
    });
    create.judge(ctx.expect(
        chosen && made,
        "a-picked-material-is-cut",
        format!("chosen = {chosen}, design material {:?}", material()),
    ));
    a_new_design_takes_a_calculated_width(ctx, &ui);
}
