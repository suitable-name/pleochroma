//! Presents the effective render material and maps header choices back to the catalog.

use pleochroma_web_core::settings::{RenderMaterial, material_options, render_material};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::{
    AppModel, AppWindow,
    app::{Ctx, persist::schedule_save, state::WebApp},
};

fn linked_material(app: &WebApp) -> Option<Result<RenderMaterial, String>> {
    let design = app.design.as_ref().filter(|_| app.settings.link_material)?;
    Some(render_material(
        &app.settings,
        Some(&design.session.design),
        &app.custom_materials,
    ))
}

fn catalog_row(names: &[String], name: &str) -> Option<usize> {
    names.iter().position(|row| row.eq_ignore_ascii_case(name))
}

/// Names a typed RI as the renderer does. Qualify the display row if a saved
/// material already uses the name, so keyboard and pointer picks stay distinct.
fn typed_label(names: &[String], name: String) -> String {
    if catalog_row(names, &name).is_none() {
        return name;
    }
    let mut label = format!("{name} (Design)");
    let mut number = 2;
    while catalog_row(names, &label).is_some() {
        label = format!("{name} (Design {number})");
        number += 1;
    }
    label
}

/// Refresh the header independently of the active view and the render workers.
pub fn push(ui: &AppWindow, app: &WebApp) {
    let model = ui.global::<AppModel>();
    let mut names = material_options(&app.custom_materials);
    let count = names.len();
    let (selected, description) = match linked_material(app) {
        Some(Ok(material)) if material.typed_index.is_some() => {
            names.push(typed_label(&names, material.name));
            (
                Some(count),
                "Linked to the design. Choose a catalog material to unlink.",
            )
        }
        Some(Ok(material)) => (
            catalog_row(&names, &material.name),
            "Linked to the design. Choose another material to unlink.",
        ),
        Some(Err(_)) => (
            None,
            "The linked design material is unavailable. Choose a catalog material to unlink.",
        ),
        None => (
            catalog_row(&names, &app.settings.material),
            "Choose the material used by the render.",
        ),
    };
    let shown = model.get_material_options();
    if shown.row_count() != names.len()
        || !shown
            .iter()
            .zip(&names)
            .all(|(label, name)| label.as_str() == name.as_str())
    {
        model.set_material_options(ModelRc::new(VecModel::from(
            names.into_iter().map(SharedString::from).collect::<Vec<_>>(),
        )));
    }
    model.set_material_choice_count(i32::try_from(count).unwrap_or_default());
    let index = selected
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1);
    model.set_material_index(index);
    model.set_material_description(description.into());
}

/// The displayed row and label must still identify the same catalog choice.
/// The linked RI row supplies the current label in the widget. Choosing that row
/// leaves the design, render and persisted settings as they are.
pub fn choose(ctx: &Ctx, index: i32, label: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<AppModel>();
    let changed = {
        let mut app = ctx.state.borrow_mut();
        let names = material_options(&app.custom_materials);
        let picked = usize::try_from(index)
            .ok()
            .filter(|_| index < model.get_material_choice_count())
            .filter(|&row| {
                model
                    .get_material_options()
                    .row_data(row)
                    .is_some_and(|shown| shown.as_str() == label)
            })
            .and_then(|row| names.get(row))
            .filter(|name| name.as_str() == label);
        picked.is_some_and(|name| {
            let already_linked_here = linked_material(&app)
                .and_then(Result::ok)
                .is_some_and(|material| {
                    material.typed_index.is_none() && material.name.eq_ignore_ascii_case(name)
                });
            if already_linked_here
                || (!app.settings.link_material && app.settings.material == name.as_str())
            {
                return false;
            }
            app.settings.link_material = false;
            app.settings.material.clone_from(name);
            true
        })
    };
    push(&ui, &ctx.state.borrow());
    if changed {
        schedule_save(ctx);
    }
}
