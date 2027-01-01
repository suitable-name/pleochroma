//! A new material made while the design is in a built-in material with color zones.

use pleochroma_cut::{MainWindow, PhysicscolorModel, ViewportModel, Zoning, harness_routes::control::Control};
use pleochroma_cut::harness_support;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

use super::super::settle_typed::pick_in_editor;
use super::{EDITOR, apply, open_editor, press_in, saved_answer_is_there, template};
use crate::support::{Ctx, HarnessApp, app::pump, driving, material_editor, reach};

/// A template design in Ametrine with the Material Editor opened from the Stone tab.
fn editor_on_ametrine(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = template(ctx)?;
    if !ctx.expect(
        apply(&ui, "Ametrine"),
        "built-in-zones-setup",
        "the design did not take Ametrine",
    ) {
        return None;
    }
    open_editor(ctx, &ui).then_some(ui)
}

/// Types `name` into the open editor and presses Save.
fn save_as_new(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str) -> bool {
    let field = Control::named("Material Name").role(AccessibleRole::TextInput);
    match driving::type_into(ctx.app, field, name) {
        Ok(credit) => {
            pump(200);
            let save = press_in(ctx, EDITOR, "Save");
            let saved = save.is_some() && saved_answer_is_there(ui);
            pump(500);
            let viewport = ui.global::<ViewportModel>();
            viewport.set_material_editor_open(false);
            pump(300);
            let listed = viewport
                .get_material_options()
                .iter()
                .any(|option| option.as_str() == name);
            credit.judge(saved && listed);
            if let Some(button) = save {
                button.judge(saved && listed);
            }
            ctx.expect(
                saved && listed,
                "built-in-zones-saved",
                format!("saved = {saved}, {name} listed = {listed}"),
            )
        }
        Err(error) => ctx.expect(false, "control-missing", error),
    }
}

/// Fails if the copy of Ametrine made from the Stone tab has no color zones.
pub(super) fn a_copy_of_a_built_in_with_zones(ctx: &mut Ctx<'_>) {
    const NAME: &str = "My Ametrine";
    let Some(ui) = editor_on_ametrine(ctx) else {
        return;
    };
    if !save_as_new(ctx, &ui, NAME) {
        return;
    }
    let opened = material_editor::open_on(&ui, NAME);
    let zoning = ui.global::<Zoning>();
    let swatches = zoning.get_pattern_swatches().row_count();
    let can_edit = zoning.get_pattern_can_edit();
    ctx.expect(
        opened && swatches == 2 && can_edit,
        "built-in-zones-copy",
        format!("opened = {opened}, {swatches} swatches, Edit Pattern = {can_edit}"),
    );
    ui.global::<ViewportModel>().set_material_editor_open(false);
    pump(300);
    ctx.check_health("a copy of a built-in material with zones");
}

/// Fails if a material made from a template takes the zones of the selected material.
pub(super) fn a_template_does_not_inherit_the_zones_of_the_selection(ctx: &mut Ctx<'_>) {
    const NAME: &str = "My Ruby";
    let Some(ui) = editor_on_ametrine(ctx) else {
        return;
    };
    let preset = Control::named("Preset Template")
        .role(AccessibleRole::Combobox)
        .inside_component("MaterialTemplateSelector");
    let picked = template_shows(ctx.app, preset, "Custom")
        && pick_in_editor(ctx.app, "Preset Template", "Ruby")
        && template_shows(ctx.app, preset, "Ruby")
        && ruby_draft(ctx.app, &ui);
    let swatches = ui.global::<Zoning>().get_pattern_swatches().row_count();
    if !ctx.expect(
        picked && swatches == 0,
        "built-in-zones-template",
        format!("picked = {picked}, {swatches} swatches"),
    ) {
        return;
    }

    let retained = pick_in_editor(ctx.app, "Preset Template", "Custom")
        && template_shows(ctx.app, preset, "Custom")
        && ruby_draft(ctx.app, &ui)
        && ui.global::<Zoning>().get_pattern_swatches().row_count() == 0;
    if !ctx.expect(
        retained,
        "built-in-zones-custom",
        "selecting Custom should keep Ruby's name, optics and absence of zones",
    ) || !save_as_new(ctx, &ui, NAME) {
        return;
    }
    if let Err(why) = check_saved_without_zones(NAME) {
        ctx.expect(false, "built-in-zones-none", why);
    }
    ctx.check_health("a template beside a built-in material with zones");
}

fn check_saved_without_zones(name: &'static str) -> Result<(), String> {
    let path = harness_support::database_path();
    let reader = std::thread::Builder::new()
        .name("template-material-read".into())
        .spawn(move || {
            let file = path.to_str().ok_or("the fixture database path is not UTF-8")?;
            let db = Database::open_read_only(file)
                .map_err(|why| format!("open the saved material database read-only: {why:#}"))?;
            let row = db.get_custom_material(name)
                .map_err(|why| format!("read the saved material {name:?}: {why:#}"))?
                .ok_or_else(|| format!("the material {name:?} is missing from the database"))?;
            if row.name != name {
                return Err(format!("the saved material name is {:?}, expected {name:?}", row.name));
            }
            if db.load_material_zoning(name)
                .map_err(|why| format!("read saved zoning for {name:?}: {why:#}"))?
                .is_some()
            {
                return Err(format!("the material {name:?} inherited stored zones"));
            }
            Ok(())
        })
        .map_err(|why| format!("start the material reader: {why}"))?;
    reach("the saved material read finishes off the window thread", Duration::from_secs(10), || {
        reader.is_finished()
    })?;
    reader.join().map_err(|_| "the material reader panicked".to_owned())?
}

fn template_shows(app: &HarnessApp, preset: Control<'_>, choice: &str) -> bool {
    let matches = preset.find_all(&app.main_view());
    matches!(
        matches.as_slice(),
        [combo] if combo.accessible_value().as_deref() == Some(choice)
    )
}

fn ruby_draft(app: &HarnessApp, ui: &MainWindow) -> bool {
    let physics = ui.global::<PhysicscolorModel>();
    let values = physics.get_draft_values();
    let choices = physics.get_draft_choices();
    let name = Control::named("Material Name")
        .inside_component("MaterialTemplateSelector")
        .role(AccessibleRole::TextInput);
    driving::field_text(app, name).as_deref() == Some("Custom Ruby")
        && [1.768, 0.0106, -0.008].into_iter().enumerate().all(|(index, expected)| {
            values.row_data(index).is_some_and(|got| (got - expected).abs() < 0.000_001)
        })
        && choices.row_data(0) == Some(3) // Trigonal
        && choices.row_data(1) == Some(2) // Uniaxial negative
        && choices.row_data(2) == Some(0) // Simple dispersion
        && choices.row_data(4) == Some(0) // Simple axis curves
}
