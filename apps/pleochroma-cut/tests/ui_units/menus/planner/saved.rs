//! The saved plans of the Rough Planner: their menu, their delete question and their name field.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, RoughPlanModel, RoughUi, SavedListUnit, SavedRoughPlanRow, click,
    element_holds_keyboard, exists, find, focus_path, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::rc::Rc;

use crate::keyboard_step::answer_steps;

/// A saved plan with the given name and id.
fn plan(name: &str, id: i32) -> SavedRoughPlanRow {
    SavedRoughPlanRow {
        id,
        name: name.into(),
        ..SavedRoughPlanRow::default()
    }
}

/// A unit that lists the given plans, and its list to change.
fn unit(plans: &[(&str, i32)]) -> (SavedListUnit, Rc<VecModel<SavedRoughPlanRow>>) {
    let ui = SavedListUnit::new().expect("the unit is built");
    answer_steps(&ui);
    ui.global::<RoughPlanModel>().set_results_tab(1);
    let rows = Rc::new(VecModel::from(
        plans
            .iter()
            .map(|&(name, id)| plan(name, id))
            .collect::<Vec<_>>(),
    ));
    ui.global::<RoughPlanModel>()
        .set_saved_plans(ModelRc::from(Rc::clone(&rows)));
    pump(0);
    (ui, rows)
}

/// The ids each callback about a saved plan got.
struct SavedCalls {
    opened: Calls<i32>,
    exported: Calls<i32>,
    deleted: Calls<i32>,
    renamed: Calls<(i32, String)>,
}

impl SavedCalls {
    fn connect(model: &RoughPlanModel<'_>) -> Self {
        let calls = Self {
            opened: Calls::default(),
            exported: Calls::default(),
            deleted: Calls::default(),
            renamed: Calls::default(),
        };
        model.on_open_saved(calls.opened.sink());
        model.on_export_saved(calls.exported.sink());
        model.on_delete_saved(calls.deleted.sink());
        let renamed = calls.renamed.sink();
        model.on_rename_saved(move |id, name| renamed((id, name.to_string())));
        calls
    }
}

/// Opens the menu of the plan "B".
fn open_menu_of_b(ui: &SavedListUnit) {
    click(&find(ui, AccessibleRole::Button, "Menu of B"));
    pump(0);
}

/// Opens the menu of the plan "B" and presses the entry `entry`; the menu closes.
fn choose(ui: &SavedListUnit, entry: &str) {
    open_menu_of_b(ui);
    click(&find(ui, AccessibleRole::Button, entry));
    pump(600);
    assert!(!exists(ui, "Export"), "{entry}");
}

#[test]
fn the_menu_of_a_saved_plan_acts_on_its_plan() {
    on_ui_thread(|| {
        let (ui, _rows) = unit(&[("A", 7), ("B", 9)]);
        let model = ui.global::<RoughPlanModel>();
        let calls = SavedCalls::connect(&model);
        let state = ui.global::<RoughUi>();

        choose(&ui, "Open");
        assert_eq!(calls.opened.take(), [9]);

        state.set_delete_id(7);
        pump(0);
        choose(&ui, "Rename");
        assert_eq!((state.get_rename_id(), state.get_delete_id()), (9, -1));
        state.set_rename_id(-1);
        pump(600);

        choose(&ui, "Export");
        assert_eq!(calls.exported.take(), [9]);

        state.set_rename_id(7);
        pump(0);
        choose(&ui, "Delete");
        assert_eq!((state.get_rename_id(), state.get_delete_id()), (-1, 9));
        assert_eq!(calls.deleted.take(), [] as [i32; 0]);
        state.set_delete_id(-1);
        model.set_running(true);
        pump(600);

        open_menu_of_b(&ui);
        let open = find(&ui, AccessibleRole::Button, "Open");
        assert_eq!(open.accessible_enabled(), Some(false));
        assert_eq!(
            open.accessible_description()
                .map_or_default(|text| text.to_string()),
            "Not while a plan is running. Wait for it to finish, or cancel it."
        );
        for other in ["Rename", "Export", "Delete"] {
            let entry = find(&ui, AccessibleRole::Button, other);
            assert_eq!(entry.accessible_enabled(), Some(true), "{other}");
        }
    });
}

/// Two quick clicks on the card of the plan called `name`.
fn double_click_card(ui: &SavedListUnit, name: &str) {
    let card = find(ui, AccessibleRole::ListItem, name);
    click(&card);
    click(&card);
    pump(0);
}

#[test]
fn a_card_names_its_own_plan() {
    on_ui_thread(|| {
        let (ui, _rows) = unit(&[("Second", 9), ("First", 7)]);
        let model = ui.global::<RoughPlanModel>();
        let calls = SavedCalls::connect(&model);
        let state = ui.global::<RoughUi>();

        click(&find(&ui, AccessibleRole::Button, "Menu of First"));
        pump(0);
        assert_eq!(state.get_menu_id(), 7);
        assert!(exists(&ui, "Export"));
        keys(&ui, "Escape");

        pump(600);
        double_click_card(&ui, "First");
        assert_eq!(calls.opened.take(), [7]);

        state.set_delete_id(7);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Yes, Delete"));
        pump(0);
        assert_eq!(calls.deleted.take(), [7]);
        assert_eq!(state.get_delete_id(), -1);

        model.set_running(true);
        pump(600);
        double_click_card(&ui, "First");
        assert_eq!(calls.opened.take(), [] as [i32; 0]);
    });
}

#[test]
fn an_open_delete_question_stays_with_its_plan() {
    const QUESTION: &str = "Delete \"A\"? This cannot be undone.";
    on_ui_thread(|| {
        let (ui, rows) = unit(&[("A", 7)]);
        let calls = SavedCalls::connect(&ui.global::<RoughPlanModel>());
        let state = ui.global::<RoughUi>();
        state.set_delete_id(7);
        pump(0);
        rows.insert(0, plan("B", 11));
        pump(0);
        assert!(exists(&ui, QUESTION));
        assert!(!exists(&ui, "Delete \"B\"? This cannot be undone."));

        click(&find(&ui, AccessibleRole::Button, "Yes, Delete"));
        pump(0);
        assert_eq!(calls.deleted.take(), [7]);
        assert_eq!(state.get_delete_id(), -1);

        rows.insert(0, plan("C", 9));
        state.set_delete_id(9);
        pump(0);
        assert!(
            focus_path(&ui)
                .iter()
                .any(|name| name.contains("KitButton")),
            "{:?}",
            focus_path(&ui)
        );
        keys(&ui, "Return");
        assert_eq!(state.get_delete_id(), -1);
        assert_eq!(calls.deleted.take(), [] as [i32; 0]);
    });
}

/// The text of the name field of the plan "A".
fn typed(ui: &SavedListUnit) -> String {
    find(ui, AccessibleRole::TextInput, "New Name of A")
        .accessible_value()
        .map_or_default(|value| value.to_string())
}

/// Closes the name field of the plan 7 and opens it again.
fn reopen(ui: &SavedListUnit) {
    let state = ui.global::<RoughUi>();
    state.set_rename_id(-1);
    pump(0);
    state.set_rename_id(7);
    pump(0);
}

/// A name is refused once more, as Rust does it.
fn refuse(ui: &SavedListUnit) {
    let state = ui.global::<RoughUi>();
    state.set_rename_problem("A saved plan needs a name.".into());
    state.set_rename_refusals(state.get_rename_refusals() + 1);
    pump(0);
}

#[test]
fn a_name_being_typed_survives_a_new_plan_in_the_list() {
    on_ui_thread(|| {
        let (ui, rows) = unit(&[("A", 7)]);
        let calls = SavedCalls::connect(&ui.global::<RoughPlanModel>());
        let state = ui.global::<RoughUi>();
        state.set_rename_id(7);
        pump(0);

        type_text(&ui, "Aqua");
        assert_eq!(typed(&ui), "Aqua");
        rows.insert(0, plan("B", 11));
        pump(0);
        assert_eq!(typed(&ui), "Aqua");
        keys(&ui, "Return");
        assert_eq!(calls.renamed.take(), [(7, "Aqua".to_string())]);

        for round in 0..2 {
            refuse(&ui);
            assert!(exists(&ui, "A saved plan needs a name."), "{round}");
            assert!(
                focus_path(&ui)
                    .iter()
                    .any(|name| name.contains("InlineEdit")),
                "{round}: {:?}",
                focus_path(&ui)
            );
            keys(&ui, "Return");
            assert_eq!(calls.renamed.take(), [(7, "Aqua".to_string())], "{round}");
        }

        refuse(&ui);
        type_text(&ui, "x");
        click(&find(&ui, AccessibleRole::Button, "Save"));
        let saved = calls.renamed.take();
        assert_eq!(saved.len(), 1);
        assert!(saved[0].1.contains('x'), "{saved:?}");

        reopen(&ui);
        type_text(&ui, "z");
        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        pump(0);
        assert_eq!(state.get_rename_id(), -1);
        assert_eq!(calls.renamed.take(), [] as [(i32, std::string::String); 0]);
        reopen(&ui);
        assert_eq!(typed(&ui), "A");
        assert_eq!(state.get_rename_problem(), "");

        keys(&ui, "Escape");
        pump(0);
        assert_eq!(state.get_rename_id(), -1);
        assert_eq!(calls.renamed.take(), [] as [(i32, std::string::String); 0]);
        reopen(&ui);
        assert_eq!(typed(&ui), "A");
        assert_eq!(state.get_rename_problem(), "");

        type_text(&ui, "Beryl");
        keys(&ui, "Tab");
        pump(0);
        assert_eq!(calls.renamed.take(), [(7, "Beryl".to_string())]);
        for label in ["Save", "Cancel"] {
            let button = find(&ui, AccessibleRole::Button, label);
            assert!(!element_holds_keyboard(&ui, &button), "{label}");
        }
    });
}
