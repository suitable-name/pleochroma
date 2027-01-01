//! The result cards: what stays when their rows are brought up to date, and the design menu.

use pleochroma_ui_kit::rows::{push_rows, sync_rows};
use pleochroma_web_ui_units::{
    AccessibleRole, Calls, ElementHandle, GuideAllow, GuideModel, GuideStepData, PlannerUi,
    RoughMetric, RoughPlanModel, RoughPlanResult, RoughPlanStoneGroup, RoughStoneRow,
    WebResultsColumnUnit, click, exists, find, keyboard_is_held, keys, on_ui_thread, pump,
    type_text,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

fn metric(value: &str) -> RoughMetric {
    RoughMetric {
        label: "Size".into(),
        value: value.into(),
    }
}

/// The design `entry_id` called `name` with one figure.
fn design(entry_id: i32, name: &str, figure: &str) -> RoughPlanStoneGroup {
    RoughPlanStoneGroup {
        entry_id,
        name: name.into(),
        count: 1,
        linkable: true,
        metrics: model(vec![metric(figure)]),
        ..RoughPlanStoneGroup::default()
    }
}

fn result(rank: i32, groups: Vec<RoughPlanStoneGroup>) -> RoughPlanResult {
    RoughPlanResult {
        rank,
        total_ct: "1.00 ct".into(),
        yield_pct: "20.0 %".into(),
        stone_count: 1,
        groups: model(groups),
        ..RoughPlanResult::default()
    }
}

/// Two layouts, the first selected with the designs "Barion Oval" and "Emerald".
fn unit() -> WebResultsColumnUnit {
    let ui = WebResultsColumnUnit::new().expect("the unit is built");
    let planner = ui.global::<RoughPlanModel>();
    planner.set_results(model(vec![
        result(
            1,
            vec![
                design(1, "Barion Oval", "old figure"),
                design(2, "Emerald", "another figure"),
            ],
        ),
        result(2, Vec::new()),
    ]));
    planner.set_selected_result(0);
    planner.set_selected_group(0);
    planner.set_links_enabled(true);
    pump(0);
    ui
}

/// Brings the first row to `wanted` as `refresh_rows` does: inside the lists on screen.
fn push_first_row(ui: &WebResultsColumnUnit, wanted: Vec<RoughPlanStoneGroup>) {
    let planner = ui.global::<RoughPlanModel>();
    let shown = planner.get_results();
    let old = shown.row_data(0).expect("the first row");
    let groups: Vec<RoughPlanStoneGroup> = wanted
        .into_iter()
        .map(|mut group| {
            if let Some(before) = old
                .groups
                .iter()
                .find(|before| before.entry_id == group.entry_id)
            {
                push_rows(&before.metrics, group.metrics.iter().collect(), |_| ());
                group.metrics = before.metrics;
            }
            group
        })
        .collect();
    sync_rows(&old.groups, groups, |group| group.entry_id, |_| ());
    let first = RoughPlanResult { keep: true, ..old };
    let second = shown.row_data(1).expect("the second row");
    sync_rows(
        &shown,
        vec![first, second],
        |row| row.rank,
        |list| planner.set_results(list),
    );
    pump(0);
}

fn reason(ui: &WebResultsColumnUnit) -> String {
    find(ui, AccessibleRole::TextInput, "Reason")
        .accessible_value()
        .map_or_default(|value| value.to_string())
}

#[test]
fn a_card_keeps_its_field_and_keyboard_when_its_rows_are_refreshed() {
    on_ui_thread(|| {
        let ui = unit();
        let planner = ui.global::<RoughPlanModel>();
        ui.global::<PlannerUi>().set_stones_open(true);
        planner.set_stone_rows(model(vec![RoughStoneRow {
            title: "Stone".into(),
            ..RoughStoneRow::default()
        }]));
        pump(0);
        click(&find(&ui, AccessibleRole::TextInput, "Reason"));
        type_text(&ui, "ab");

        push_first_row(
            &ui,
            vec![
                design(1, "Barion Oval", "new figure"),
                design(2, "Emerald", "another figure"),
            ],
        );
        type_text(&ui, "c");
        assert_eq!(reason(&ui), "abc");
        let star = find(&ui, AccessibleRole::Checkbox, "Star Layout 1");
        assert_eq!(star.accessible_checked(), Some(true));

        push_first_row(
            &ui,
            vec![
                design(1, "Barion Oval", "new figure"),
                design(3, "Trillion", "a third figure"),
            ],
        );
        type_text(&ui, "d");
        assert_eq!(reason(&ui), "abcd");
        assert!(exists(&ui, "Menu of Trillion"));
        assert!(!exists(&ui, "Menu of Emerald"));

        // A new model builds every card anew: the field loses the keyboard.
        let rows: Vec<RoughPlanResult> = planner.get_results().iter().collect();
        planner.set_results(model(rows));
        pump(0);
        assert!(!keyboard_is_held(&ui));

        let figures = ElementHandle::find_by_accessible_label(&ui, "All figures")
            .next()
            .expect("the link");
        pump(600);
        click(&figures);
        pump(0);
        assert!(exists(&ui, "new figure"));
    });
}

/// Opens the menu of the design "Emerald".
fn open_menu(ui: &WebResultsColumnUnit) {
    pump(600);
    click(&find(ui, AccessibleRole::Button, "Menu of Emerald"));
    pump(0);
}

/// Whether Open in Editor of the design menu is on, and what is said of it.
fn open_entry(ui: &WebResultsColumnUnit) -> (Option<bool>, String) {
    open_menu(ui);
    let entry = find(ui, AccessibleRole::Button, "Open in Editor: Emerald");
    let said = (
        entry.accessible_enabled(),
        entry
            .accessible_description()
            .map_or_default(|text| text.to_string()),
    );
    keys(ui, "Escape");
    pump(0);
    said
}

#[test]
fn the_browsers_design_menu_acts_on_its_design_and_says_why_not() {
    on_ui_thread(|| {
        let ui = unit();
        let planner = ui.global::<RoughPlanModel>();
        planner.set_design_rule_entry(2);
        let group_calls = Calls::<(i32, i32)>::default();
        let sink = group_calls.sink();
        planner.on_select_group(move |result, group| sink((result, group)));
        let opened = Calls::<(i32, i32)>::default();
        let sink = opened.sink();
        planner.on_open_in_editor(move |result, group| sink((result, group)));
        let selected = Calls::<i32>::default();
        planner.on_select_design(selected.sink());
        let excluded = Calls::<i32>::default();
        planner.on_toggle_exclude(excluded.sink());

        for entry in [
            "Open in Editor: Emerald",
            "Show in Library: Emerald",
            "Exclude from Planner: Emerald",
            "Orientation Rule...",
        ] {
            let groups = planner.get_results().row_data(0).expect("a row").groups;
            groups.set_row_data(1, design(2, "Emerald", "a figure"));
            pump(0);
            open_menu(&ui);
            assert_eq!(group_calls.take(), [(0, 1)], "{entry}");
            // The row changes under the menu: the entries act on the design they were opened
            // for.
            groups.set_row_data(1, design(5, "Asscher", "a figure"));
            pump(0);
            click(&find(&ui, AccessibleRole::Button, entry));
            pump(0);
        }
        assert_eq!(opened.take(), [(0, 1)]);
        assert_eq!(selected.take(), [2]);
        assert_eq!(excluded.take(), [2]);
        assert_eq!(ui.global::<PlannerUi>().get_design_rule_id(), 2);

        let groups = planner.get_results().row_data(0).expect("a row").groups;
        groups.set_row_data(1, design(2, "Emerald", "a figure"));
        pump(0);
        let running = "Not while a plan is running.";
        let switch = "Switch to the local library first: this needs the design in the library.";
        assert_eq!(open_entry(&ui).0, Some(true));
        planner.set_running(true);
        assert_eq!(open_entry(&ui), (Some(false), running.to_owned()));
        planner.set_links_enabled(false);
        assert_eq!(open_entry(&ui), (Some(false), switch.to_owned()));
        planner.set_links_enabled(true);
        planner.set_running(false);

        let guide = ui.global::<GuideModel>();
        // `current` follows the steps: one step that locks file work.
        guide.set_steps(model(vec![GuideStepData {
            allow: GuideAllow {
                file_ops: false,
                ..GuideAllow::default()
            },
            ..GuideStepData::default()
        }]));
        guide.set_step_index(0);
        guide.set_open(true);
        let locked = guide.get_locked_hint().to_string();
        assert_eq!(open_entry(&ui), (Some(false), locked));
        planner.set_running(true);
        assert_eq!(open_entry(&ui), (Some(false), running.to_owned()));

        planner.set_design_rule_entry(-1);
        open_menu(&ui);
        let rule = find(&ui, AccessibleRole::Button, "Orientation Rule...");
        assert_eq!(rule.accessible_enabled(), Some(false));
    });
}
