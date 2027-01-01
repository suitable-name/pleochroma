//! Driving the material editor's Save and Delete, which work while the dialog is open and
//! answer after the callback returned.

use super::app::{pump, wait_until};
use crate::{MainWindow, ViewportModel};
use slint::ComponentHandle;
use std::time::Duration;

/// How long a save or delete may take.
const ANSWER_WAIT: Duration = Duration::from_secs(10);

/// Runs `call`, which invokes `save_custom_material` or `delete_custom_material`, waits for the
/// answer and says whether something was stored.
pub fn save_custom_material(ui: &MainWindow, call: impl FnOnce(&ViewportModel<'_>)) -> bool {
    let model = ui.global::<ViewportModel>();
    let before = model.get_material_editor_done();
    call(&model);
    let answered = wait_until(ANSWER_WAIT, || !model.get_material_saving());
    answered && model.get_material_editor_done() != before
}

/// [`save_custom_material`] that answers the overwrite question with "Overwrite": a save over
/// an existing name writes nothing until then.
#[must_use]
pub fn save_over(ui: &MainWindow, call: impl FnOnce(&ViewportModel<'_>)) -> bool {
    let saved = save_custom_material(ui, call);
    let model = ui.global::<ViewportModel>();
    if model.get_material_overwrite_asked().is_empty() {
        saved
    } else {
        save_custom_material(ui, |viewport| {
            viewport.invoke_overwrite_confirmed();
        })
    }
}

/// The arguments of `save_custom_material` by name. The default is an isotropic stone of index
/// 1.70 and dispersion 0.01, clear.
#[derive(Debug, Clone, Copy)]
pub struct Values {
    /// The refractive index.
    pub ri: f32,
    /// The dispersion.
    pub dispersion: f32,
    /// The birefringence.
    pub birefringence: f32,
    /// The color swatch.
    pub color: i32,
    /// The crystal system.
    pub system: i32,
    /// The optical character.
    pub character: i32,
    /// The biaxial delta.
    pub delta: f32,
    /// The specific gravity, 0 for none.
    pub gravity: f32,
    /// Whether the save also applies.
    pub apply: bool,
}

impl Default for Values {
    fn default() -> Self {
        Self {
            ri: 1.70,
            dispersion: 0.01,
            birefringence: 0.0,
            color: 0,
            system: 0,
            character: 0,
            delta: 0.0,
            gravity: 0.0,
            apply: false,
        }
    }
}

/// Opens the editor on the material `name`; "" is the blank form.
#[must_use]
pub fn open_on(ui: &MainWindow, name: &str) -> bool {
    let model = ui.global::<ViewportModel>();
    model.set_material_editor_open(false);
    pump(50);
    let template = if name.is_empty() { "Custom" } else { "" };
    model.invoke_open_material_editor_on(name.into(), "".into(), false, template.into());
    let opened = wait_until(ANSWER_WAIT, || model.get_material_editor_open());
    pump(100);
    opened
}

/// Opens the editor on the design's material, as the menus do.
#[must_use]
pub fn open_on_design(ui: &MainWindow) -> bool {
    let model = ui.global::<ViewportModel>();
    model.set_material_editor_open(false);
    pump(50);
    model.invoke_open_material_editor();
    let opened = wait_until(ANSWER_WAIT, || model.get_material_editor_open());
    pump(100);
    opened
}

/// Lets a dialog that heard its answer close itself, and closes one that stayed open.
fn close(ui: &MainWindow) {
    pump(200);
    let model = ui.global::<ViewportModel>();
    if model.get_material_editor_open() {
        model.set_material_editor_open(false);
        model.invoke_material_editor_closed();
    }
    pump(100);
}

/// Saves a material `name` through the blank form, over one of that name too, and leaves the
/// editor closed.
#[must_use]
pub fn save_new(ui: &MainWindow, name: &str, values: &Values) -> bool {
    if !open_on(ui, "") {
        return false;
    }
    let model = ui.global::<ViewportModel>();
    model.invoke_material_name_edited(name.into());
    let saved = save_over(ui, |viewport| {
        viewport.invoke_save_custom_material(
            name.into(),
            values.ri,
            values.dispersion,
            values.birefringence,
            values.color,
            values.system,
            values.character,
            values.delta,
            values.gravity,
            values.apply,
        );
    });
    close(ui);
    saved
}

/// Opens the editor on `name` and deletes it.
#[must_use]
pub fn delete(ui: &MainWindow, name: &str) -> bool {
    if !open_on(ui, name) {
        return false;
    }
    let deleted = save_custom_material(ui, |viewport| {
        viewport.invoke_delete_custom_material(name.into());
    });
    close(ui);
    deleted
}
