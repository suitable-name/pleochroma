//! The Rough Planner's layout card, its stone rows and its right column.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, CubePhotosUnit, ElementHandle, KeyboardHolder, KeyboardModel, PhotoSlot,
    ResultCardUnit, RightColumnUnit, RoughPlanModel, RoughPlanResult, RoughStoneRow, RoughUi,
    SavedRoughPlanRow, StoneRowsUnit, click, click_at, exists, find, focus_path, keyboard_is_held,
    keys, on_ui_thread, pump, type_text, wheel,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

const LINK: &str = "Show in Library: Layout 3";
const HINT: &str = "Narrow the library to the designs of this layout.";

const BUSY: &str = "This stone is still being worked on.";
const FITTING: &str = "Fitting the piece again...";

fn stone_row(note: &str, note_level: i32, working: bool, can_free: bool) -> RoughStoneRow {
    RoughStoneRow {
        title: "Stone 1: Oval".into(),
        can_pose: true,
        can_refit: !can_free,
        can_free,
        note: note.into(),
        note_level,
        working,
        ..RoughStoneRow::default()
    }
}

/// Every view of the rig is a row the keyboard reaches, and the button beside it loads its
/// photo without choosing it.
#[test]
fn a_view_of_the_rig_is_chosen_with_the_keyboard() {
    const CALIBRATING: &str = "A calibration is running. Wait for it to finish.";
    on_ui_thread(|| {
        let ui = CubePhotosUnit::new().expect("the unit is built");
        let slot = |name: &str, file: &str, status: &str, active: bool, loaded: bool| PhotoSlot {
            name: name.into(),
            file: file.into(),
            status: status.into(),
            active,
            loaded,
            problem: "".into(),
        };
        let show = |slots: Vec<PhotoSlot>| {
            ui.set_slots(ModelRc::new(VecModel::from(slots)));
            pump(0);
        };
        let two = vec![
            slot("+X upper", "", "", false, false),
            slot("-X upper", "b.png", "2 edges", true, true),
        ];
        let mut three = two.clone();
        three.push(slot("+Y upper", "c.png", "", false, false));
        show(three);
        let picked = Calls::default();
        ui.on_pick(picked.sink());
        let loaded = Calls::default();
        ui.on_load(loaded.sink());

        let names = [
            "+X upper, no photo",
            "-X upper, b.png \u{2014} 2 edges",
            "+Y upper, c.png",
        ];
        let row = |label: &str| find(&ui, AccessibleRole::RadioButton, label);
        for (at, name) in names.into_iter().enumerate() {
            assert_eq!(row(name).accessible_checked(), Some(at == 1), "{name}");
        }

        // Row, Load, row, Replace, row.
        for _ in 0..5 {
            keys(&ui, "Tab");
        }
        keys(&ui, "Return");
        assert_eq!(picked.take(), [2]);

        // One row of each label, so that a button is found by its text.
        show(two);
        let button = |label: &str| find(&ui, AccessibleRole::Button, label);
        click(&button("Load..."));
        pump(600);
        click(&button("Replace..."));
        pump(600);
        assert_eq!(loaded.take(), [0, 1]);
        assert!(picked.take().is_empty(), "loading chooses nothing");

        ui.set_busy(true);
        pump(0);
        assert_eq!(button("Replace...").accessible_enabled(), Some(false));
        assert_eq!(
            button("Replace...").accessible_description().as_deref(),
            Some(CALIBRATING)
        );
        click(&button("Replace..."));
        assert_eq!(loaded.take(), [] as [i32; 0]);
        click(&row(names[0]));
        assert_eq!(picked.take(), [0]);
    });
}

/// The stone row shows its note, greys its buttons with a reason while the stone is worked on
/// and leaves the Reason field usable.
#[test]
fn a_stone_row_shows_its_note_and_greys_its_buttons() {
    on_ui_thread(|| {
        let ui = StoneRowsUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let calls = Calls::<(i32, i32, String)>::default();
        let sink = calls.sink();
        model.on_stone_action(move |stone, action, text: SharedString| {
            sink((stone, action, text.to_string()));
        });
        let show = |row: RoughStoneRow| {
            model.set_stone_rows(ModelRc::new(VecModel::from(vec![row])));
            pump(0);
        };
        let button = |label: &str| find(&ui, AccessibleRole::Button, label);
        let segment = |label: &str| find(&ui, AccessibleRole::RadioButton, label);

        show(stone_row("", 0, false, false));
        assert!(!exists(&ui, FITTING));
        click(&button("Re-Fit"));
        assert_eq!(calls.take(), [(0, 2, String::new())]);

        show(stone_row(FITTING, 0, true, false));
        assert!(exists(&ui, FITTING));
        for element in [
            segment("1"),
            segment("2"),
            segment("3"),
            segment("4"),
            button("Re-Fit"),
            button("Lock"),
        ] {
            assert_eq!(element.accessible_enabled(), Some(false));
            assert_eq!(element.accessible_description().as_deref(), Some(BUSY));
        }
        click(&button("Re-Fit"));
        assert_eq!(calls.take(), [] as [(i32, i32, String); 0]);
        let reason = find(&ui, AccessibleRole::TextInput, "Reason");
        assert_ne!(reason.accessible_enabled(), Some(false));
        click(&reason);
        type_text(&ui, "crack");
        keys(&ui, "Return");
        assert_eq!(calls.take(), [(0, 4, "crack".to_string())]);

        let none = "No stone of this design fits the piece under the rule.";
        show(stone_row(none, 3, false, false));
        assert!(exists(&ui, none));
        assert_eq!(button("Re-Fit").accessible_enabled(), Some(true));
        assert_eq!(button("Lock").accessible_enabled(), Some(true));

        show(stone_row(FITTING, 0, true, true));
        assert_eq!(button("Free Orientation").accessible_enabled(), Some(false));

        model.set_running(true);
        show(stone_row("", 0, false, false));
        assert_eq!(button("Re-Fit").accessible_enabled(), Some(false));
        assert_ne!(
            button("Re-Fit").accessible_description().as_deref(),
            Some(BUSY)
        );
    });
}

/// The Reason field reports every text typed into it with the stone's number, and shows a
/// Reason the model changed.
#[test]
fn the_reason_field_tells_every_key_and_follows_undo() {
    on_ui_thread(|| {
        let ui = StoneRowsUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let rows = Rc::new(VecModel::from(vec![RoughStoneRow {
            stone: 4,
            ..stone_row("", 0, false, false)
        }]));
        model.set_stone_rows(ModelRc::from(Rc::clone(&rows)));
        let calls = Calls::<(i32, String)>::default();
        let sink = calls.sink();
        let echo = Rc::clone(&rows);
        model.on_stone_reason_edited(move |stone, text: SharedString| {
            let mut row = echo.row_data(0).expect("the row");
            row.reason = text.clone();
            echo.set_row_data(0, row);
            sink((stone, text.to_string()));
        });
        pump(0);
        let shown = || {
            find(&ui, AccessibleRole::TextInput, "Reason")
                .accessible_value()
                .unwrap_or_default()
                .to_string()
        };

        click(&find(&ui, AccessibleRole::TextInput, "Reason"));
        type_text(&ui, "ab");
        assert_eq!(calls.take(), [(4, "a".to_string()), (4, "ab".to_string())]);
        assert_eq!(shown(), "ab");

        let mut undone = rows.row_data(0).expect("the row");
        undone.reason = SharedString::default();
        rows.set_row_data(0, undone);
        pump(0);
        assert_eq!(shown(), "");
    });
}

/// A refresh that writes, inserts and locks other rows leaves what is typed in one row and the
/// keyboard alone; only a new Reason from the model replaces the draft.
#[test]
fn a_typed_reason_and_the_keyboard_stay_while_another_row_changes() {
    on_ui_thread(|| {
        let ui = StoneRowsUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let calls = Calls::<(i32, i32, String)>::default();
        let sink = calls.sink();
        model.on_stone_action(move |stone, action, text: SharedString| {
            sink((stone, action, text.to_string()));
        });
        let row = |stone: i32, reason: &str| RoughStoneRow {
            stone,
            reason: reason.into(),
            ..stone_row("", 0, false, false)
        };
        let rows = Rc::new(VecModel::from(vec![row(0, ""), row(1, "crack")]));
        model.set_stone_rows(ModelRc::from(Rc::clone(&rows)));
        pump(0);
        // The Reason fields in the order of the rows.
        let fields = || -> Vec<ElementHandle> {
            ElementHandle::find_by_accessible_label(&ui, "Reason")
                .filter(|element| element.accessible_role() == Some(AccessibleRole::TextInput))
                .collect()
        };
        let texts = || -> Vec<String> {
            fields()
                .iter()
                .map(|field| field.accessible_value().unwrap_or_default().to_string())
                .collect()
        };

        click(&fields()[1]);
        keys(&ui, "Ctrl+A");
        type_text(&ui, "flaw");

        let mut locked = rows.row_data(0).expect("stone 0");
        locked.locked = true;
        rows.set_row_data(0, locked);
        pump(0);
        assert_eq!(texts(), ["", "flaw"]);
        let mut moved = rows.row_data(1).expect("stone 1");
        moved.angle_text = "Axis 30\u{b0} from the table normal".into();
        rows.set_row_data(1, moved);
        pump(0);
        assert_eq!(texts(), ["", "flaw"]);
        rows.insert(0, row(2, ""));
        pump(0);
        assert_eq!(texts(), ["", "", "flaw"]);
        assert!(keyboard_is_held(&ui));
        assert_eq!(calls.take(), [] as [(i32, i32, String); 0]);

        let mut stored = rows.row_data(2).expect("stone 1");
        stored.reason = "from the file".into();
        rows.set_row_data(2, stored);
        pump(0);
        assert_eq!(texts(), ["", "", "from the file"]);
    });
}

/// The three buttons of a stone stand in two rows in the width the narrow right column leaves
/// them, so no font makes a row too wide.
#[test]
fn the_button_rows_of_the_planner_fit_the_narrow_window() {
    on_ui_thread(|| {
        let ui = StoneRowsUnit::new().expect("the unit is built");
        pleochroma_cut_ui_units::resize!(ui, 268.0, 400.0);
        let model = ui.global::<RoughPlanModel>();
        model.set_stone_rows(ModelRc::new(VecModel::from(vec![RoughStoneRow {
            can_refit: true,
            locked: true,
            ..stone_row("", 0, false, true)
        }])));
        pump(0);
        let button = |label: &str| find(&ui, AccessibleRole::Button, label);
        let [refit, unlock, free] = ["Re-Fit", "Unlock", "Free Orientation"].map(button);
        let (refit_at, unlock_at, free_at) = (
            refit.absolute_position(),
            unlock.absolute_position(),
            free.absolute_position(),
        );
        assert!((refit_at.y - unlock_at.y).abs() < 0.5, "one row");
        assert!(free_at.y >= refit_at.y + refit.size().height, "below it");
        assert!(
            refit_at.x + refit.size().width <= unlock_at.x,
            "side by side"
        );
        let right = unlock_at.x + unlock.size().width;
        assert!(right <= 260.0, "{right}");
    });
}

/// Re-Fit and Free Orientation are there when the stone offers them, Lock always is, and the
/// row of Free Orientation takes no room without it.
#[test]
fn the_rows_of_buttons_follow_what_the_stone_offers() {
    on_ui_thread(|| {
        let ui = StoneRowsUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let calls = Calls::<(i32, i32, String)>::default();
        let sink = calls.sink();
        model.on_stone_action(move |stone, action, text: SharedString| {
            sink((stone, action, text.to_string()));
        });
        let show = |can_refit: bool, can_free: bool| {
            model.set_stone_rows(ModelRc::new(VecModel::from(vec![RoughStoneRow {
                can_refit,
                ..stone_row("", 0, false, can_free)
            }])));
            pump(600);
        };
        let reason_at = || {
            find(&ui, AccessibleRole::TextInput, "Reason")
                .absolute_position()
                .y
        };
        model.set_free_stone(-1);

        for can_refit in [false, true] {
            show(can_refit, true);
            let with_free = reason_at();
            show(can_refit, false);
            let without = reason_at();
            assert!(
                (with_free - without - 32.0).abs() < 0.5,
                "{can_refit}: {with_free} {without}"
            );
            for can_free in [false, true] {
                show(can_refit, can_free);
                assert_eq!(exists(&ui, "Re-Fit"), can_refit);
                assert_eq!(exists(&ui, "Free Orientation"), can_free);
                let offered = [
                    ("Lock", 3, true),
                    ("Re-Fit", 2, can_refit),
                    ("Free Orientation", 1, can_free),
                ];
                for (label, action, there) in offered {
                    if there {
                        click(&find(&ui, AccessibleRole::Button, label));
                        pump(600);
                        assert_eq!(calls.take(), [(0, action, String::new())], "{label}");
                    }
                }
            }
        }

        model.set_free_stone(0);
        show(false, true);
        assert!(exists(&ui, "Done Turning"));
    });
}

/// The link stands in the open layout only, asks for the layout's position, and is greyed out
/// with its reason without a local library.
#[test]
fn an_open_layout_links_to_its_designs_in_the_library() {
    on_ui_thread(|| {
        let ui = ResultCardUnit::new().expect("the unit is built");
        ui.set_result(RoughPlanResult {
            rank: 3,
            ..Default::default()
        });
        ui.set_rank_index(2);
        let model = ui.global::<RoughPlanModel>();
        let shown = Calls::<i32>::default();
        model.on_show_result_in_library(shown.sink());
        let selected = Calls::<i32>::default();
        model.on_select_design(selected.sink());
        let link = || find(&ui, AccessibleRole::Button, LINK);

        model.set_selected_result(0);
        pump(0);
        assert!(!exists(&ui, LINK), "the layout is closed");

        model.set_selected_result(2);
        pump(0);
        assert_eq!(link().accessible_enabled(), Some(true));
        assert_eq!(link().accessible_description().as_deref(), Some(HINT));

        click(&link());
        assert_eq!(shown.take(), [2]);
        assert_eq!(selected.take(), [] as [i32; 0]);
        link().invoke_accessible_default_action();
        assert_eq!(shown.take(), [2]);

        model.set_links_enabled(false);
        pump(0);
        assert_eq!(link().accessible_enabled(), Some(false));
        assert_eq!(
            link().accessible_description().as_deref(),
            Some("Switch to the local library first: this needs the designs in the library.")
        );

        click(&link());
        link().invoke_accessible_default_action();
        assert_eq!(shown.take(), [] as [i32; 0]);
        assert_eq!(selected.take(), [] as [i32; 0]);

        model.set_links_enabled(true);
        pump(0);
        assert_eq!(link().accessible_description().as_deref(), Some(HINT));
    });
}

#[test]
fn the_design_link_is_spoken_as_it_is_drawn() {
    use pleochroma_cut_ui_units::RoughPlanStoneGroup;

    on_ui_thread(|| {
        let ui = ResultCardUnit::new().expect("the unit is built");
        let groups = [("Oval", 3, 41), ("Round", 1, 21)].map(|(name, count, entry_id)| {
            RoughPlanStoneGroup {
                name: name.into(),
                count,
                entry_id,
                linkable: true,
                ..RoughPlanStoneGroup::default()
            }
        });
        ui.set_result(RoughPlanResult {
            rank: 1,
            groups: ModelRc::new(VecModel::from(Vec::from(groups))),
            ..RoughPlanResult::default()
        });
        ui.set_rank_index(0);
        let model = ui.global::<RoughPlanModel>();
        model.set_selected_result(0);
        model.set_links_enabled(true);
        let selected = Calls::<i32>::default();
        model.on_select_design(selected.sink());
        pump(0);

        for (caption, entry_id) in [("3 × Oval", 41), ("1 × Round", 21)] {
            let card = find(&ui, AccessibleRole::ListItem, caption);
            let name = format!("{caption}, Show in Library");
            let link = find(&ui, AccessibleRole::Button, &name);
            let drawn = card.accessible_label().expect("the card name");
            assert_eq!(link.accessible_label().as_deref(), Some(name.as_str()));
            assert!(name.starts_with(drawn.as_str()));
            assert_eq!(link.accessible_enabled(), Some(true));
            link.invoke_accessible_default_action();
            assert_eq!(selected.take(), [entry_id]);
        }

        model.set_links_enabled(false);
        pump(0);
        let link = find(&ui, AccessibleRole::Button, "3 × Oval, Show in Library");
        assert_eq!(link.accessible_enabled(), Some(false));
        assert_eq!(
            link.accessible_description().as_deref(),
            Some("Switch to the local library to select this design.")
        );
        click(&link);
        link.invoke_accessible_default_action();
        assert!(
            selected.take().is_empty(),
            "a disabled design must not be selected"
        );
    });
}

fn layout_label(rank: i32) -> String {
    format!("Layout {rank}: 1.00 ct, yield 20 %, 2 stones")
}

fn plan_name(id: i32) -> String {
    format!("Plan {id}")
}

fn saved_plan(id: i32, name: &str) -> SavedRoughPlanRow {
    SavedRoughPlanRow {
        id,
        name: name.into(),
        ..SavedRoughPlanRow::default()
    }
}

/// The planner's right column with twenty layouts and twenty saved plans, none chosen.
fn right_column() -> RightColumnUnit {
    let ui = RightColumnUnit::new().expect("the unit is built");
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>().on_holder(move || {
        if weak.upgrade().as_ref().is_none_or(keyboard_is_held) {
            KeyboardHolder::Control
        } else {
            KeyboardHolder::Nothing
        }
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_selected_result(-1);
    let results: Vec<RoughPlanResult> = (1..=20)
        .map(|rank| RoughPlanResult {
            rank,
            total_ct: "1.00 ct".into(),
            yield_pct: "20 %".into(),
            stone_count: 2,
            ..Default::default()
        })
        .collect();
    model.set_results(ModelRc::new(VecModel::from(results)));
    let plans: Vec<SavedRoughPlanRow> = (1..=20).map(|id| saved_plan(id, &plan_name(id))).collect();
    model.set_saved_plans(ModelRc::new(VecModel::from(plans)));
    pump(0);
    ui
}

/// The first of the rows `labels` that is on screen, and where it stands.
fn top_row(ui: &RightColumnUnit, labels: &[String]) -> (String, f32) {
    let label = labels
        .iter()
        .find(|label| exists(ui, label))
        .expect("a row on screen");
    let row = find(ui, AccessibleRole::ListItem, label);
    (label.clone(), row.absolute_position().y)
}

fn center_of_row(ui: &RightColumnUnit, label: &str) -> (f32, f32) {
    let row = find(ui, AccessibleRole::ListItem, label);
    let (at, size) = (row.absolute_position(), row.size());
    (at.x + size.width / 2.0, at.y + size.height / 2.0)
}

/// Tabs through the column; the keyboard never lands inside the component `list`.
fn tab_never_enters(ui: &RightColumnUnit, list: &str) {
    let mut reached = false;
    for _ in 0..40 {
        keys(ui, "Tab");
        let path = focus_path(ui);
        reached |= !path.is_empty();
        assert!(!path.iter().any(|name| name.starts_with(list)), "{path:?}");
    }
    assert!(reached);
}

/// Tabs until the keyboard is inside the component `list`.
fn tab_enters(ui: &RightColumnUnit, list: &str) {
    let entered = (0..40).any(|_| {
        keys(ui, "Tab");
        focus_path(ui).iter().any(|name| name.starts_with(list))
    });
    assert!(entered, "{list}: {:?}", focus_path(ui));
}

/// Whether a line field holds the keyboard.
fn in_a_line_field(ui: &RightColumnUnit) -> bool {
    focus_path(ui).iter().any(|name| name.contains("LineEdit"))
}

/// A change of the tab keeps the scroll position of both lists.
#[test]
fn each_tab_of_the_planner_keeps_its_place() {
    on_ui_thread(|| {
        let ui = right_column();
        let model = ui.global::<RoughPlanModel>();
        let layouts: Vec<String> = (1..=20).map(layout_label).collect();
        let plans: Vec<String> = (1..=20).map(plan_name).collect();

        wheel(&find(&ui, AccessibleRole::ListItem, &layouts[2]), -300.0);
        pump(500);
        let layout_place = top_row(&ui, &layouts);
        assert_ne!(layout_place.0, layouts[0], "the layouts scrolled");

        model.set_results_tab(1);
        pump(0);
        wheel(&find(&ui, AccessibleRole::ListItem, &plans[2]), -200.0);
        pump(500);
        let plan_place = top_row(&ui, &plans);
        assert_ne!(plan_place.0, plans[0], "the plans scrolled");

        model.set_results_tab(0);
        pump(0);
        assert_eq!(top_row(&ui, &layouts), layout_place);
        model.set_results_tab(1);
        pump(0);
        assert_eq!(top_row(&ui, &plans), plan_place);
    });
}

/// The hidden list takes no key and no click.
#[test]
fn the_hidden_tab_is_out_of_reach() {
    on_ui_thread(|| {
        let ui = right_column();
        let model = ui.global::<RoughPlanModel>();
        let selected = Calls::<i32>::default();
        model.on_select_result(selected.sink());
        let opened = Calls::<i32>::default();
        model.on_open_saved(opened.sink());
        let layout = center_of_row(&ui, &layout_label(3));

        // The segment sets its tab, also when it is on already.
        for _ in 0..2 {
            click(&find(&ui, AccessibleRole::RadioButton, "Saved Plans"));
            pump(600);
            assert_eq!(model.get_results_tab(), 1);
        }
        assert!(!exists(&ui, &layout_label(3)));
        tab_never_enters(&ui, "ResultsColumn");
        click_at(&ui, layout.0, layout.1);
        pump(600);
        assert_eq!(selected.take(), [] as [i32; 0]);
        assert_eq!(opened.take(), [] as [i32; 0]);

        // The walk with Tab scrolled the plans to the rows it reached: back to the top, so that
        // a plan stands under the point pressed below.
        let names: Vec<String> = (1..=20).map(plan_name).collect();
        let shown = names
            .iter()
            .filter(|label| exists(&ui, label))
            .nth(2)
            .expect("rows on screen");
        wheel(&find(&ui, AccessibleRole::ListItem, shown), 10_000.0);
        pump(500);
        let plan = center_of_row(&ui, &plan_name(3));
        model.set_results_tab(0);
        pump(600);
        assert!(!exists(&ui, &plan_name(3)));
        tab_never_enters(&ui, "SavedList");
        // Twice without a pause: a double click would open a plan.
        click_at(&ui, plan.0, plan.1);
        click_at(&ui, plan.0, plan.1);
        assert_eq!(opened.take(), [] as [i32; 0]);

        // The names searched for above are the ones the keyboard meets in a shown list.
        tab_enters(&ui, "ResultsColumn");
        model.set_results_tab(1);
        pump(600);
        tab_enters(&ui, "SavedList");
    });
}

/// The name row and the rename field take the keyboard when they open, and the replace
/// question stands only while it is asked.
#[test]
fn the_save_row_takes_the_keyboard_when_it_opens() {
    on_ui_thread(|| {
        let ui = right_column();
        let model = ui.global::<RoughPlanModel>();
        model.set_saved_plans(ModelRc::new(VecModel::from(vec![saved_plan(7, "A")])));
        model.set_results_tab(1);
        pump(0);

        model.set_results_tab(0);
        model.set_save_name_open(true);
        pump(0);
        type_text(&ui, "Aqua");
        assert_eq!(model.get_save_name(), "Aqua");

        model.set_save_name_open(false);
        model.set_results_tab(1);
        pump(0);
        ui.global::<RoughUi>().set_rename_id(7);
        pump(0);
        type_text(&ui, "B");
        let field = find(&ui, AccessibleRole::TextInput, "New Name of A");
        assert_eq!(field.accessible_value().as_deref(), Some("B"));

        assert!(!exists(&ui, "Keep"));
        model.set_confirm_replace_open(true);
        pump(0);
        assert!(exists(&ui, "Keep"));
        model.set_confirm_replace_open(false);
        pump(0);
        assert!(!exists(&ui, "Keep"));
    });
}

/// A name row that was left open while its tab was away has the keyboard when it is back.
#[test]
fn the_open_save_row_takes_the_keyboard_again_with_its_tab() {
    on_ui_thread(|| {
        let ui = right_column();
        let model = ui.global::<RoughPlanModel>();
        model.set_save_name_open(true);
        pump(0);
        assert!(in_a_line_field(&ui), "{:?}", focus_path(&ui));
        model.set_results_tab(1);
        pump(150);
        assert!(!in_a_line_field(&ui), "{:?}", focus_path(&ui));
        keys(&ui, "Tab");

        model.set_results_tab(0);
        pump(0);
        type_text(&ui, "x");
        assert_eq!(model.get_save_name(), "x");
    });
}

/// A save that is refused may open the name row while its tab is away: the row takes the
/// keyboard only when the tab is back.
#[test]
fn a_save_row_that_opens_on_a_hidden_tab_waits_for_it() {
    on_ui_thread(|| {
        let ui = right_column();
        let model = ui.global::<RoughPlanModel>();
        model.set_results_tab(1);
        pump(0);
        model.set_save_name_open(true);
        pump(150);
        assert!(!in_a_line_field(&ui), "{:?}", focus_path(&ui));

        model.set_results_tab(0);
        pump(0);
        type_text(&ui, "x");
        assert_eq!(model.get_save_name(), "x");
    });
}

/// A rename field that is hidden with the keyboard in it applies its text; a refusal that
/// comes then waits for the tab.
#[test]
fn a_plan_name_typed_before_a_tab_change_is_kept() {
    on_ui_thread(|| {
        let ui = right_column();
        let model = ui.global::<RoughPlanModel>();
        let state = ui.global::<RoughUi>();
        model.set_saved_plans(ModelRc::new(VecModel::from(vec![saved_plan(7, "A")])));
        let renamed = Calls::<(i32, String)>::default();
        let sink = renamed.sink();
        model.on_rename_saved(move |id, name| sink((id, name.to_string())));
        let editing = || {
            focus_path(&ui)
                .iter()
                .any(|name| name.contains("InlineEdit"))
        };
        model.set_results_tab(1);
        pump(0);
        state.set_rename_id(7);
        pump(0);
        type_text(&ui, "Aqua");

        model.set_results_tab(0);
        pump(150);
        assert_eq!(renamed.take(), [(7, "Aqua".to_string())]);
        assert!(!editing(), "{:?}", focus_path(&ui));

        state.set_rename_problem("The library is busy.".into());
        state.set_rename_refusals(state.get_rename_refusals() + 1);
        pump(0);
        assert!(!editing(), "{:?}", focus_path(&ui));

        model.set_results_tab(1);
        pump(0);
        let field = find(&ui, AccessibleRole::TextInput, "New Name of A");
        assert_eq!(field.accessible_value().as_deref(), Some("Aqua"));
        assert!(editing(), "{:?}", focus_path(&ui));
        keys(&ui, "Return");
        assert_eq!(renamed.take(), [(7, "Aqua".to_string())]);
    });
}
