//! The saved plan cards: they act by the plan's number, what is open stays with its plan, and
//! the screen has the keyboard again when a card closes.

use pleochroma_ui_kit::rows::{kept_id, sync_rows};
use pleochroma_web_ui_units::{
    AccessibleLiveness, AccessibleRole, Calls, ElementHandle, KeyboardModel, PlannerUi,
    RoughPlanModel, SavedRoughPlanRow, WebPlannerScreenUnit, WebSavedListUnit, click, exists,
    find, holds_focus, keys, on_ui_thread, pump, step_focus, type_text,
};
use slint::{ComponentHandle, ModelRc, VecModel};

fn plan(id: i32, name: &str) -> SavedRoughPlanRow {
    SavedRoughPlanRow {
        id,
        name: name.into(),
        ..SavedRoughPlanRow::default()
    }
}

/// What the page does with a new list of saved plans.
fn show(ui: &WebSavedListUnit, rows: Vec<SavedRoughPlanRow>) {
    let planner = ui.global::<RoughPlanModel>();
    sync_rows(
        &planner.get_saved_plans(),
        rows,
        |row| row.id,
        |list| planner.set_saved_plans(list),
    );
    let plans = planner.get_saved_plans();
    let view = ui.global::<PlannerUi>();
    view.set_menu_id(kept_id(view.get_menu_id(), &plans, |row| row.id));
    view.set_rename_id(kept_id(view.get_rename_id(), &plans, |row| row.id));
    view.set_delete_id(kept_id(view.get_delete_id(), &plans, |row| row.id));
    pump(0);
}

#[test]
fn a_saved_plan_card_sends_its_plans_number() {
    on_ui_thread(|| {
        let ui = WebSavedListUnit::new().expect("the unit is built");
        let planner = ui.global::<RoughPlanModel>();
        let opened = Calls::<i32>::default();
        planner.on_open_saved(opened.sink());
        let deleted = Calls::<i32>::default();
        planner.on_delete_saved(deleted.sink());
        show(&ui, vec![plan(9, "Second"), plan(4, "First")]);
        let card = || find(&ui, AccessibleRole::ListItem, "First");
        let double = || {
            pump(600);
            click(&card());
            click(&card());
            pump(600);
        };

        double();
        assert_eq!(opened.take(), [4]);
        ui.global::<PlannerUi>().set_delete_id(4);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Yes, Delete"));
        pump(0);
        assert_eq!(deleted.take(), [4]);
        assert_eq!(ui.global::<PlannerUi>().get_delete_id(), -1);

        planner.set_running(true);
        double();
        assert_eq!(opened.take(), [] as [i32; 0]);
    });
}

#[test]
fn an_open_name_or_question_stays_with_its_plan_in_the_browser() {
    on_ui_thread(|| {
        let ui = WebSavedListUnit::new().expect("the unit is built");
        let weak = ui.as_weak();
        ui.global::<KeyboardModel>().on_step(move |forward| {
            if let Some(ui) = weak.upgrade() {
                step_focus(&ui, forward);
            }
        });
        let planner = ui.global::<RoughPlanModel>();
        let view = ui.global::<PlannerUi>();
        let deleted = Calls::<i32>::default();
        planner.on_delete_saved(deleted.sink());
        let renamed = Calls::<(i32, String)>::default();
        let sink = renamed.sink();
        planner.on_rename_saved(move |id, name| sink((id, name.to_string())));
        show(&ui, vec![plan(7, "A")]);

        view.set_delete_id(7);
        pump(0);
        show(&ui, vec![plan(11, "B"), plan(7, "A")]);
        assert!(exists(&ui, "Delete \"A\"? This cannot be undone."));
        assert!(!exists(&ui, "Delete \"B\"? This cannot be undone."));
        click(&find(&ui, AccessibleRole::Button, "Yes, Delete"));
        pump(0);
        assert_eq!(deleted.take(), [7]);
        assert_eq!(view.get_delete_id(), -1);

        view.set_rename_id(7);
        pump(0);
        type_text(&ui, "Aqua");
        show(&ui, vec![plan(12, "C"), plan(11, "B"), plan(7, "A")]);
        let typed = || {
            find(&ui, AccessibleRole::TextInput, "New Name of A")
                .accessible_value()
                .map_or_default(|value| value.to_string())
        };
        assert_eq!(typed(), "Aqua");
        assert!(holds_focus(&ui, "InlineEdit::field"));
        keys(&ui, "Return");
        assert_eq!(renamed.take(), [(7, "Aqua".to_owned())]);

        view.set_rename_problem("A saved plan needs a name.".into());
        view.set_rename_refusals(view.get_rename_refusals() + 1);
        pump(0);
        assert!(holds_focus(&ui, "InlineEdit::field"));
        let said = find(&ui, AccessibleRole::Text, "A saved plan needs a name.");
        assert_eq!(
            said.accessible_live_region(),
            Some(AccessibleLiveness::Assertive)
        );
        keys(&ui, "Return");
        assert_eq!(renamed.take(), [(7, "Aqua".to_owned())]);

        view.set_rename_id(11);
        pump(0);
        show(&ui, vec![plan(12, "C"), plan(7, "A")]);
        assert_eq!(view.get_rename_id(), -1);
        view.set_delete_id(12);
        pump(0);
        show(&ui, vec![plan(7, "A")]);
        assert_eq!(view.get_delete_id(), -1);

        view.set_rename_id(7);
        pump(0);
        keys(&ui, "Ctrl+A");
        keys(&ui, "Backspace");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(view.get_rename_id(), -1);
        assert_eq!(renamed.take(), [] as [(i32, String); 0]);
    });
}

#[test]
fn the_shortcuts_work_after_a_saved_plans_card_closes() {
    on_ui_thread(|| {
        let ui = WebPlannerScreenUnit::new().expect("the unit is built");
        let planner = ui.global::<RoughPlanModel>();
        let view = ui.global::<PlannerUi>();
        let shown = Calls::<()>::default();
        let sink = shown.sink();
        planner.on_show_saved_plans(move || sink(()));
        planner.set_open(true);
        planner.set_results_tab(1);
        planner.set_saved_plans(ModelRc::new(VecModel::from(vec![
            plan(7, "A"),
            plan(9, "B"),
        ])));
        pump(0);
        let shortcut = |row: &str| {
            pump(0);
            keys(&ui, "Ctrl+O");
            pump(0);
            assert_eq!(shown.take().len(), 1, "{row}");
        };
        let button = |label: &str| -> ElementHandle { find(&ui, AccessibleRole::Button, label) };
        let ask = |id: i32| {
            view.set_delete_id(id);
            pump(0);
        };
        let name = |id: i32| {
            view.set_rename_id(id);
            pump(0);
        };

        ask(7);
        keys(&ui, "Return");
        assert_eq!(view.get_delete_id(), -1);
        shortcut("Cancel by key");
        ask(7);
        keys(&ui, "Escape");
        assert_eq!(view.get_delete_id(), -1);
        shortcut("Escape on the question");
        ask(7);
        click(&button("Yes, Delete"));
        shortcut("Yes, Delete");

        name(7);
        keys(&ui, "Escape");
        assert_eq!(view.get_rename_id(), -1);
        shortcut("Escape in the name");
        name(7);
        click(&button("Cancel"));
        shortcut("Cancel of the name");
        name(7);
        type_text(&ui, "x");
        keys(&ui, "Return");
        view.set_rename_id(-1);
        shortcut("a name kept by Return");

        ask(7);
        planner.set_results_tab(0);
        shortcut("another tab over the question");
        view.set_delete_id(-1);
        pump(0);
        name(7);
        planner.set_results_tab(0);
        shortcut("another tab over the name");
        view.set_rename_id(-1);
        pump(0);

        name(7);
        type_text(&ui, "y");
        let field = || find(&ui, AccessibleRole::TextInput, "Rough X (mm)");
        click(&field());
        pump(0);
        view.set_rename_id(-1);
        pump(0);
        keys(&ui, "End");
        type_text(&ui, "5");
        let typed = field()
            .accessible_value()
            .map_or_default(|value| value.to_string());
        assert!(typed.ends_with('5'), "{typed}");
    });
}
