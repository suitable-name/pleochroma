//! What the dialog restores for its main and per-axis coefficient fields.

use crate::{
    fields::{answer_axis, answer_dispersion},
    holder::answer_holder,
    support::{overwrite, pick},
};
use pleochroma_cut_ui_units::{
    AccessibleRole, AxisCurvesModel, DispersionEditorModel, KeyboardHolder, KeyboardModel,
    MaterialEditorDialogUnit, MaterialRulesModel, MaterialTemplateView, PhysicscolorModel,
    PreferencesModel, ViewportModel, click, find, find_id, focus_path, keyboard_is_held, keys,
    on_ui_thread, pump,
};
use pleochroma_editor::material_editor::dispersion::{ModelKind, cauchy_seed_texts};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

const ORDINARY: [&str; 6] = ["1.0396", "0.2318", "1.0105", "0.006", "0.020", "103.56"];
const EXTRAORDINARY: [&str; 6] = ["1.0496", "0.2328", "1.0115", "0.007", "0.021", "104.56"];

struct Draft {
    values: ModelRc<f32>,
    choices: ModelRc<i32>,
    texts: ModelRc<SharedString>,
    dispersion_left_at: ModelRc<f32>,
    axes_left_at: ModelRc<f32>,
}

impl Draft {
    fn read(physics: &PhysicscolorModel<'_>) -> Self {
        Self {
            values: physics.get_draft_values(),
            choices: physics.get_draft_choices(),
            texts: physics.get_draft_coefficients(),
            dispersion_left_at: physics.get_draft_dispersion_left_at(),
            axes_left_at: physics.get_draft_axes_left_at(),
        }
    }

    fn restore(&self, physics: &PhysicscolorModel<'_>) {
        physics.set_restored_values(self.values.clone());
        physics.set_restored_choices(self.choices.clone());
        physics.set_restored_coefficients(self.texts.clone());
        physics.set_restored_dispersion_left_at(self.dispersion_left_at.clone());
        physics.set_restored_axes_left_at(self.axes_left_at.clone());
        physics.set_restore_serial(physics.get_restore_serial() + 1);
    }
}

fn editor() -> MaterialEditorDialogUnit {
    let ui = MaterialEditorDialogUnit::new().expect("the unit is built");
    pleochroma_cut_ui_units::resize!(&ui, 700.0, 1500.0);
    ui.global::<PreferencesModel>().set_simple_mode(false);
    answer_holder!(ui);
    answer_dispersion(&ui.global::<DispersionEditorModel>());
    answer_axis(&ui.global::<AxisCurvesModel>());

    let rules = ui.global::<MaterialRulesModel>();
    rules.set_template_labels(ModelRc::new(VecModel::from(vec![
        "Custom".into(),
        "Quartz".into(),
    ])));
    rules.on_template_index(|name| if name == "Quartz" { 1 } else { -1 });
    rules.on_template(|name| MaterialTemplateView {
        found: name == "Quartz",
        name: "Quartz".into(),
        ri: 1.544,
        disp: 0.013,
        biref: 0.009,
        crystal_system_idx: 3,
        optical_character_idx: 1,
        ..MaterialTemplateView::default()
    });
    let model = ui.global::<ViewportModel>();
    model.set_material_editor_template("Quartz".into());
    model.set_material_editor_open(true);
    pump(50);
    ui
}

fn press(ui: &MaterialEditorDialogUnit, name: &str) {
    click(&find(ui, AccessibleRole::RadioButton, name));
}

fn leave_curves(ui: &MaterialEditorDialogUnit) {
    click(&find_id(ui, "MaterialDispersionCoefficients::simple-mode"));
    click(&find_id(ui, "MaterialAxisCurves::simple-mode"));
}

fn enter_curves(ui: &MaterialEditorDialogUnit) {
    press(ui, "Coefficients");
    press(ui, "Curves");
}

fn field_name(prefix: &str, name: &str) -> String {
    format!("{prefix} Coefficient {name}")
}

fn type_curves(ui: &MaterialEditorDialogUnit) {
    enter_curves(ui);
    pick(ui, "Dispersion Model", -1);
    pick(ui, "Axis Curve Model", -1);
    for ((label, ordinary), extraordinary) in ModelKind::Sellmeier3
        .labels()
        .iter()
        .zip(ORDINARY)
        .zip(EXTRAORDINARY)
    {
        overwrite(ui, &format!("Coefficient {label}"), ordinary);
        overwrite(ui, &field_name("Axis Curve", label), extraordinary);
    }
}

fn assert_typed_curves(ui: &MaterialEditorDialogUnit) {
    for ((label, ordinary), extraordinary) in ModelKind::Sellmeier3
        .labels()
        .iter()
        .zip(ORDINARY)
        .zip(EXTRAORDINARY)
    {
        let value = |field: &str| find(ui, AccessibleRole::TextInput, field).accessible_value();
        assert_eq!(
            value(&format!("Coefficient {label}")).as_deref(),
            Some(ordinary)
        );
        assert_eq!(
            value(&field_name("Axis Curve", label)).as_deref(),
            Some(extraordinary)
        );
    }
}

fn assert_proposed_curves(ui: &MaterialEditorDialogUnit, index: f32, delta: f32, birefringence: f32) {
    for (field, ri) in [
        ("Coefficient A", index),
        ("Axis Curve Coefficient A", index + birefringence),
    ] {
        let expected = cauchy_seed_texts(ri, delta);
        let shown = find(ui, AccessibleRole::TextInput, field).accessible_value();
        assert_eq!(shown.as_deref(), Some(expected[0].as_str()));
    }
}

#[test]
fn typed_coefficients_survive_an_undo_to_simple() {
    on_ui_thread(|| {
        let ui = editor();
        let physics = ui.global::<PhysicscolorModel>();
        type_curves(&ui);
        assert_typed_curves(&ui);
        let typed = Draft::read(&physics);

        leave_curves(&ui);
        let simple = Draft::read(&physics);
        assert_eq!(simple.dispersion_left_at.row_count(), 2);
        assert_eq!(simple.axes_left_at.row_count(), 5);
        enter_curves(&ui);
        assert_typed_curves(&ui);

        physics.set_show_physics_section(true);
        pump(50);
        let weak = ui.as_weak();
        physics.on_undo(move || {
            let ui = weak.upgrade().expect("the dialog is open");
            simple.restore(&ui.global::<PhysicscolorModel>());
        });
        let weak = ui.as_weak();
        physics.on_redo(move || {
            let ui = weak.upgrade().expect("the dialog is open");
            typed.restore(&ui.global::<PhysicscolorModel>());
        });

        keys(&ui, "Ctrl+Z");
        pump(0);
        let modes = || {
            let choices = physics.get_draft_choices();
            (choices.row_data(2), choices.row_data(4))
        };
        assert_eq!(modes(), (Some(0), Some(0)));
        keys(&ui, "Ctrl+Y");
        pump(0);
        assert_eq!(modes(), (Some(1), Some(1)));
        assert_typed_curves(&ui);

        keys(&ui, "Ctrl+Z");
        pump(0);
        assert_eq!(modes(), (Some(0), Some(0)));
        enter_curves(&ui);
        assert_typed_curves(&ui);
    });
}

#[test]
fn a_restored_simple_draft_reseeds_after_a_number_edit_or_template() {
    on_ui_thread(|| {
        let ui = editor();
        let physics = ui.global::<PhysicscolorModel>();
        type_curves(&ui);
        leave_curves(&ui);

        let mut simple = Draft::read(&physics);
        let changed = [1.71, 0.037, 0.009, 0.0, 0.0];
        simple.values = ModelRc::new(VecModel::from(changed.to_vec()));
        simple.restore(&physics);
        pump(0);
        enter_curves(&ui);
        assert_proposed_curves(&ui, changed[0], changed[1], changed[2]);

        leave_curves(&ui);
        pick(&ui, "Preset Template", -1);
        pick(&ui, "Preset Template", 1);
        let preset = Draft::read(&physics);
        assert_eq!(preset.dispersion_left_at.row_count(), 0);
        assert_eq!(preset.axes_left_at.row_count(), 0);
        enter_curves(&ui);
        preset.restore(&physics);
        pump(0);
        enter_curves(&ui);
        assert_proposed_curves(&ui, 1.544, 0.013, 0.009);
    });
}
