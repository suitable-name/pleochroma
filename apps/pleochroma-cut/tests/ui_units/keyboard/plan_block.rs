//! The keyboard and the words of the Rough Planner's Plan block.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, PlanBlockUnit, RoughPlanModel, click, element_holds_keyboard, exists,
    find, focus_path, keyboard_is_held, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// The Plan block with a material, so that Plan is on.
fn plan_block_unit() -> PlanBlockUnit {
    let ui = PlanBlockUnit::new().expect("the unit is built");
    let materials: Vec<SharedString> = vec!["Quartz (SG 2.65)".into()];
    ui.global::<RoughPlanModel>()
        .set_materials(ModelRc::new(VecModel::from(materials)));
    pump(0);
    ui
}

fn holds_plan_button(ui: &PlanBlockUnit, label: &str) -> bool {
    element_holds_keyboard(ui, &find(ui, AccessibleRole::Button, label))
}

fn tab_to_plan_button(ui: &PlanBlockUnit, label: &str) {
    for _ in 0..4 {
        if holds_plan_button(ui, label) {
            break;
        }
        keys(ui, "Tab");
        pump(0);
    }
    assert!(holds_plan_button(ui, label), "{label}: {:?}", focus_path(ui));
}

/// The Plan button is off only without a material or while a mesh is read, and says which.
#[test]
fn an_error_text_does_not_switch_plan_off() {
    /// What is being read.
    #[derive(Clone, Copy)]
    enum Reading {
        Idle,
        Mesh,
        Scan,
    }

    /// The state of the window and what the button makes of it.
    struct Row {
        material: bool,
        error: &'static str,
        mesh: Reading,
        on: bool,
        said: &'static str,
    }

    const fn row(
        (material, error): (bool, &'static str),
        mesh: Reading,
        (on, said): (bool, &'static str),
    ) -> Row {
        Row {
            material,
            error,
            mesh,
            on,
            said,
        }
    }

    on_ui_thread(|| {
        let ui = plan_block_unit();
        let model = ui.global::<RoughPlanModel>();
        let planned = Calls::<()>::default();
        let sink = planned.sink();
        model.on_plan(move || sink(()));

        for case in [
            row((true, ""), Reading::Idle, (true, "Ctrl+Enter")),
            row(
                (true, "Rough X must be a number in mm."),
                Reading::Idle,
                (true, "Ctrl+Enter"),
            ),
            row((true, ""), Reading::Mesh, (false, "waits for the mesh")),
            row((true, ""), Reading::Scan, (false, "waits for the scan")),
            row((false, ""), Reading::Idle, (false, "no material available")),
        ] {
            let materials: Vec<SharedString> = if case.material {
                vec!["Quartz (SG 2.65)".into()]
            } else {
                Vec::new()
            };
            model.set_materials(ModelRc::new(VecModel::from(materials)));
            model.set_model_error(case.error.into());
            model.set_mesh_busy(!matches!(case.mesh, Reading::Idle));
            model.set_scan_reading(matches!(case.mesh, Reading::Scan));
            pump(0);
            let button = find(&ui, AccessibleRole::Button, "Plan");
            assert_eq!(button.accessible_enabled(), Some(case.on), "{}", case.said);
            assert!(exists(&ui, case.said), "{}", case.said);
            click(&button);
            pump(600);
            assert_eq!(planned.take().len(), usize::from(case.on), "{}", case.said);
        }
    });
}

#[test]
fn the_view_and_plan_say_that_a_scan_is_read() {
    on_ui_thread(|| {
        let ui = plan_block_unit();
        let model = ui.global::<RoughPlanModel>();
        model.set_mesh_busy(true);
        for (reading, kind, said) in [
            (true, 0, "waits for the scan"),
            (false, 3, "waits for the mesh"),
        ] {
            model.set_scan_reading(reading);
            model.set_base_kind(kind);
            pump(0);
            assert!(exists(&ui, said), "{said}");
        }
    });
}

#[test]
fn plan_and_cancel_hand_the_keyboard_to_each_other() {
    on_ui_thread(|| {
        let ui = plan_block_unit();
        let model = ui.global::<RoughPlanModel>();
        let planned = Calls::<()>::default();
        let sink = planned.sink();
        model.on_plan(move || sink(()));
        let cancelled = Calls::<()>::default();
        let sink = cancelled.sink();
        model.on_cancel(move || sink(()));

        tab_to_plan_button(&ui, "Plan");
        keys(&ui, "Space");
        assert_eq!(planned.take().len(), 1);
        model.set_running(true);
        pump(0);
        assert!(holds_plan_button(&ui, "Cancel the Plan"), "{:?}", focus_path(&ui));
        keys(&ui, "Space");
        assert_eq!(cancelled.take().len(), 1);
        model.set_running(false);
        pump(0);
        assert!(holds_plan_button(&ui, "Plan"), "{:?}", focus_path(&ui));
    });
}

#[test]
fn a_plan_button_that_is_off_takes_no_keyboard() {
    on_ui_thread(|| {
        let ui = plan_block_unit();
        let model = ui.global::<RoughPlanModel>();
        model.set_running(true);
        pump(0);
        tab_to_plan_button(&ui, "Cancel the Plan");
        model.set_mesh_busy(true);
        model.set_running(false);
        pump(0);
        assert!(!keyboard_is_held(&ui), "{:?}", focus_path(&ui));

        model.set_mesh_busy(false);
        model.set_running(true);
        pump(0);
        model.set_running(false);
        pump(0);
        assert!(!holds_plan_button(&ui, "Plan"), "the flag was cleared");
    });
}
