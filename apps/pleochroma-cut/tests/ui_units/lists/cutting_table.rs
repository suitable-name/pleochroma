//! The Cutting Instructions page: chips, the step panel, the filtered list, the ways from a step
//! into its tier.

mod source_badge;
mod step_panel;

use super::library::library;
use super::table;
use pleochroma_cut_ui_units::{
    AccessibleRole, AngleItem, Calls, CuttingTableModel, CuttingTableUnit, EditorModel, GuideModel,
    LibraryModel, click, exists, find, holds_focus, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// A row: position, code, side (-1, 0, 1), indices and note.
fn row(at: i32, code: &str, side: i32, indices: &[&str], note: &str) -> AngleItem {
    let printed = if indices.is_empty() {
        "-".to_string()
    } else {
        indices.join("-")
    };
    AngleItem {
        order_idx: at,
        side,
        code: code.into(),
        facet: code.into(),
        angle: "42.00".into(),
        index_val: printed.as_str().into(),
        index_list: indices.join("\u{1f}").as_str().into(),
        notes: note.into(),
        ..AngleItem::default()
    }
}

/// The open design's steps are drawn on the open design's gear, saved steps on the library
/// design's.
#[test]
fn the_wheel_takes_the_gear_of_the_listed_design() {
    on_ui_thread(|| {
        let ui = table(vec![row(0, "G1", 0, &["24"], "")], 1400);
        pleochroma_cut_ui_units::resize!(ui, 1400.0, 900.0);
        let library = ui.global::<LibraryModel>();
        let mut detail = library.get_current_detail();
        detail.gear = "96".into();
        library.set_current_detail(detail);
        library.set_current_angles(ModelRc::new(VecModel::from(vec![row(
            0,
            "G1",
            0,
            &["24"],
            "",
        )])));
        ui.global::<EditorModel>().set_gear_teeth(80);
        let described = || {
            find(&ui, AccessibleRole::Image, "Index Wheel")
                .accessible_description()
                .unwrap_or_default()
        };

        pump(0);
        ui.set_cursor(0);
        pump(0);
        let open = described();
        assert!(open.starts_with("80-tooth index wheel, "), "{open}");

        ui.global::<EditorModel>().set_has_design(false);
        pump(0);
        ui.set_cursor(0);
        pump(0);
        let saved = described();
        assert!(saved.starts_with("96-tooth index wheel, "), "{saved}");
    });
}

#[test]
fn the_page_names_one_place_and_one_thing() {
    on_ui_thread(|| {
        let (list, _) = library(&["A", "B"]);
        assert!(exists(&list, "Library (2 of 2)"));
        assert!(!exists(&list, "Catalog (2 of 2)"));
        let hide = find(&list, AccessibleRole::Button, "Hide the Library List");
        assert_eq!(
            hide.accessible_description().as_deref(),
            Some(
                "Shrink the library list to a thin strip to give the picture more room. Click \
                 the strip to bring it back."
            )
        );

        let (empty, _) = library(&[]);
        empty.global::<LibraryModel>().set_total_count(5);
        pump(0);
        assert!(exists(&empty, "No designs found"));

        let page = table(vec![row(0, "P1", -1, &[], "")], 1400);
        assert!(exists(&page, "NOTES \u{b7} OPEN IN DESIGN"));
        assert!(!exists(&page, "NOTES \u{b7} OPEN IN EDIT"));

        let none = table(Vec::new(), 1400);
        assert!(exists(&none, "No cutting instructions recorded for this design"));
    });
}

/// Twenty pavilion steps, one girdle step and three crown steps, the second with a tool line.
fn sides() -> Vec<AngleItem> {
    let mut rows: Vec<AngleItem> = (0..20)
        .map(|at| row(at, &format!("P{}", at + 1), -1, &[], ""))
        .collect();
    rows.push(row(20, "G1", 0, &[], ""));
    for at in 0..3 {
        rows.push(row(21 + at, &format!("C{}", at + 1), 1, &[], ""));
    }
    rows[22].second_line = "CYL".into();
    rows
}

/// The accessibility label of the card of `item`.
fn card_label(item: &AngleItem) -> String {
    let tool = if item.second_line.is_empty() {
        String::new()
    } else {
        format!(", {}", item.second_line)
    };
    format!(
        "Step {}: facet {}, angle 42.00, index -{tool}",
        item.order_idx + 1,
        item.code
    )
}

fn card_top(ui: &CuttingTableUnit, item: &AngleItem) -> f32 {
    find(ui, AccessibleRole::ListItem, &card_label(item))
        .absolute_position()
        .y
}

fn list_top(ui: &CuttingTableUnit) -> f32 {
    find(ui, AccessibleRole::List, "Cutting Instruction Steps")
        .absolute_position()
        .y
}

#[test]
fn a_filtered_list_starts_at_its_first_step() {
    on_ui_thread(|| {
        let rows = sides();
        let ui = table(rows.clone(), 1400);
        pleochroma_cut_ui_units::resize!(ui, 1400.0, 2400.0);
        let shown = |ui: &CuttingTableUnit| {
            rows.iter()
                .filter(|item| exists(ui, &card_label(item)))
                .count()
        };
        let near = |a: f32, b: f32| assert!((a - b).abs() <= 1.0, "{a} {b}");

        ui.set_filter_mode(2);
        pump(0);
        assert_eq!(shown(&ui), 3);
        near(card_top(&ui, &rows[21]), list_top(&ui));
        near(card_top(&ui, &rows[22]), card_top(&ui, &rows[21]) + 70.0);
        near(card_top(&ui, &rows[23]), card_top(&ui, &rows[22]) + 96.0);

        ui.set_filter_mode(1);
        pump(0);
        assert_eq!(shown(&ui), 20);
        near(card_top(&ui, &rows[0]), list_top(&ui));
        for at in 1..20 {
            near(card_top(&ui, &rows[at]), card_top(&ui, &rows[at - 1]) + 70.0);
        }

        ui.set_filter_mode(0);
        pump(0);
        assert_eq!(shown(&ui), 24);
        near(card_top(&ui, &rows[21]), 21.0f32.mul_add(70.0, list_top(&ui)));
    });
}

/// Tab until the list holds the keyboard.
fn tab_to_list(ui: &CuttingTableUnit) {
    for _ in 0..20 {
        if holds_focus(ui, "CuttingTableView::table_focus") {
            return;
        }
        keys(ui, "Tab");
    }
    panic!("Tab never reached the list");
}

#[test]
fn the_cursor_row_stays_in_view_under_a_filter() {
    on_ui_thread(|| {
        let rows = sides();
        let ui = table(rows.clone(), 1400);
        pleochroma_cut_ui_units::resize!(ui, 1400.0, 400.0);
        pump(0);
        tab_to_list(&ui);
        for mode in [2, 1] {
            ui.set_filter_mode(mode);
            pump(0);
            for key in ["End", "Home"] {
                keys(&ui, key);
                pump(500);
                let at = usize::try_from(ui.get_cursor()).expect("a cursor row");
                let list = find(&ui, AccessibleRole::List, "Cutting Instruction Steps");
                let card = find(&ui, AccessibleRole::ListItem, &card_label(&rows[at]));
                let top = list.absolute_position().y;
                let card_top = card.absolute_position().y;
                assert!(card_top >= top - 1.0, "{mode} {key}");
                assert!(
                    card_top + card.size().height <= top + list.size().height + 1.0,
                    "{mode} {key}"
                );
            }
        }
    });
}

/// Three steps, the second with a note, with their places in the tier table.
fn steps_with_tiers() -> Vec<AngleItem> {
    [
        row(0, "P1", -1, &[], ""),
        row(1, "P2", -1, &[], "check"),
        row(2, "P3", -1, &[], ""),
    ]
    .into_iter()
    .zip(4..)
    .map(|(item, table_row)| AngleItem { table_row, ..item })
    .collect()
}

#[test]
fn a_steps_tier_opens_from_the_keyboard_in_a_narrow_table() {
    on_ui_thread(|| {
        let ui = table(steps_with_tiers(), 900);
        let model = ui.global::<CuttingTableModel>();
        let opened = Calls::<i32>::default();
        model.on_open_tier(opened.sink());
        let copied = Calls::<i32>::default();
        let sink = copied.sink();
        model.on_copy_row_of(move |_, at| sink(at));
        assert!(!exists(&ui, "Selected Step"));

        tab_to_list(&ui);
        keys(&ui, "DownArrow");
        keys(&ui, "DownArrow");
        keys(&ui, "Tab");
        keys(&ui, "Space");
        assert_eq!(opened.take(), [5]);
        keys(&ui, "Return");
        assert_eq!(opened.take(), [5]);

        click(&find(&ui, AccessibleRole::Button, "Open P3 in Design"));
        click(&find(&ui, AccessibleRole::Button, "Open P1 in Design"));
        assert_eq!(opened.take(), [6, 4]);
        assert_eq!(copied.take(), [] as [i32; 0]);

        keys(&ui, "Tab");
        assert!(!holds_focus(&ui, "CuttingTableView::note_cell"));

        let said = |code: &str| {
            find(&ui, AccessibleRole::Button, &format!("Open {code} in Design"))
                .accessible_description()
                .unwrap_or_default()
        };
        assert!(said("P2").starts_with("check. "), "{}", said("P2"));
        assert!(!said("P1").starts_with("check"));
        assert!(!said("P3").starts_with("check"));
        let page = include_str!("../../../ui/components/cutting_table.slint");
        assert!(page.contains(r#"text: row.notes != "" ? row.notes : "Open in Design";"#));
    });
}

#[test]
fn an_arrow_takes_the_ring_back_to_the_list() {
    on_ui_thread(|| {
        let ui = table(steps_with_tiers(), 900);
        let copied = Calls::<i32>::default();
        let sink = copied.sink();
        ui.global::<CuttingTableModel>()
            .on_copy_row_of(move |_, at| sink(at));
        tab_to_list(&ui);
        keys(&ui, "DownArrow");
        keys(&ui, "DownArrow");
        keys(&ui, "Tab");
        for (key, cursor) in [("DownArrow", 2), ("UpArrow", 1), ("Home", 0), ("End", 2)] {
            keys(&ui, key);
            assert!(holds_focus(&ui, "CuttingTableView::table_focus"), "{key}");
            assert!(!holds_focus(&ui, "CuttingTableView::note_cell"), "{key}");
            assert_eq!(ui.get_cursor(), cursor, "{key}");
            keys(&ui, "Return");
            assert_eq!(copied.take(), [cursor], "{key}");
            keys(&ui, "Tab");
        }
        keys(&ui, "Escape");
        assert_eq!(ui.get_cursor(), 2);
        assert_eq!(copied.take(), [] as [i32; 0]);
    });
}

#[test]
fn a_cell_that_cannot_open_says_why() {
    on_ui_thread(|| {
        // (edited, library shown, guide open on a step without file operations) -> enabled
        for (edited, shown, locked, enabled) in [
            (true, false, false, true),
            (false, true, false, true),
            (false, true, true, false),
            (false, false, false, false),
        ] {
            let ui = table(vec![row(0, "P1", -1, &[], "")], 900);
            let editor = ui.global::<EditorModel>();
            let library = ui.global::<LibraryModel>();
            editor.set_has_design(edited);
            library.set_current_angles(ModelRc::new(VecModel::from(vec![row(
                0, "P1", -1, &[], "",
            )])));
            library.set_selected_entry_id(if shown { 1 } else { -1 });
            ui.global::<GuideModel>().set_open(locked);
            pump(0);
            let opened = Calls::<i32>::default();
            ui.global::<CuttingTableModel>().on_open_tier(opened.sink());
            let loaded = Calls::<i32>::default();
            editor.on_act_on_selected_design(loaded.sink());

            let cell = find(&ui, AccessibleRole::Button, "Open P1 in Design");
            assert_eq!(cell.accessible_enabled(), Some(enabled), "{edited} {shown} {locked}");
            let said = cell.accessible_description().unwrap_or_default();
            if !enabled && locked {
                assert_eq!(said, ui.global::<GuideModel>().get_locked_hint());
            } else if !enabled {
                assert_eq!(
                    said.as_str(),
                    "Open a design, or select one in the library, first."
                );
            }
            cell.invoke_accessible_default_action();
            pump(0);
            assert_eq!(opened.take().len(), usize::from(edited), "{edited} {shown} {locked}");
            let expected: Vec<i32> = if enabled && !edited { vec![3] } else { Vec::new() };
            assert_eq!(loaded.take(), expected, "{edited} {shown} {locked}");
        }
    });
}

/// Fails when a grayed-out Print / PDF or Start Cut Mode gives a reason that is not the real one.
#[test]
fn the_buttons_over_the_list_say_why_they_are_off() {
    on_ui_thread(|| {
        const NOTHING: &str = "Open a design, or select one in the library, first.";
        const NO_TIERS: &str = "This design has no tiers to cut yet.";
        let ui = table(Vec::new(), 900);
        let guide = ui.global::<GuideModel>();
        let check = |expected: &str, when: &str| {
            pump(0);
            for label in ["Print / PDF...", "Start Cut Mode"] {
                let button = find(&ui, AccessibleRole::Button, label);
                assert_eq!(button.accessible_enabled(), Some(false), "{label}, {when}");
                let said = button.accessible_description().unwrap_or_default();
                assert_eq!(said.as_str(), expected, "{label}, {when}");
            }
        };
        check(NO_TIERS, "an open design without steps");

        ui.global::<EditorModel>().set_has_design(false);
        check(NOTHING, "no design");

        let library = ui.global::<LibraryModel>();
        library.set_current_angles(ModelRc::new(VecModel::from(vec![row(
            0, "P1", -1, &[], "",
        )])));
        library.set_selected_entry_id(1);
        guide.set_open(true);
        check(&guide.get_locked_hint(), "a library design under the guide");

        let editor = ui.global::<EditorModel>();
        editor.set_cutting_rows(ModelRc::new(VecModel::from(vec![row(
            0, "P1", -1, &[], "",
        )])));
        editor.set_has_design(true);
        check(&guide.get_locked_hint(), "the open design under the guide");
    });
}

/// Two steps at places 4 and 2 of the tier table, the second with a note.
fn two_steps() -> Vec<AngleItem> {
    vec![
        AngleItem {
            table_row: 4,
            ..row(0, "P1", -1, &[], "")
        },
        AngleItem {
            table_row: 2,
            ..row(1, "C1", 1, &[], "Meet P1")
        },
    ]
}

/// Lists `two_steps` as the rows of the saved library design `entry` (-1 for none selected), with
/// no open design, and puts the cursor on the first of them.
fn list_saved_rows(ui: &CuttingTableUnit, entry: i32) {
    ui.global::<EditorModel>().set_has_design(false);
    let library = ui.global::<LibraryModel>();
    let rows: Vec<AngleItem> = two_steps()
        .into_iter()
        .map(|item| AngleItem {
            table_row: -1,
            ..item
        })
        .collect();
    library.set_current_angles(ModelRc::new(VecModel::from(rows)));
    library.set_selected_entry_id(entry);
    // The new list puts the cursor back to none in the next pass.
    pump(0);
    ui.set_cursor(0);
    pump(0);
}

/// The page at 1200 by 700 px with `two_steps` of the open design and the cursor on the first.
fn two_step_page() -> CuttingTableUnit {
    let ui = table(two_steps(), 1200);
    pleochroma_cut_ui_units::resize!(ui, 1200.0, 700.0);
    pump(0);
    ui.set_cursor(0);
    pump(0);
    ui
}

/// Four steps of a saved design whose printed numbers have a gap.
fn four_saved() -> Vec<AngleItem> {
    [(0, "P1"), (1, "P2"), (3, "C1"), (4, "T")]
        .map(|(order_idx, code)| AngleItem {
            order_idx,
            code: code.into(),
            facet: code.into(),
            angle: "0.00".into(),
            ..AngleItem::default()
        })
        .to_vec()
}

/// The page with `four_saved` as the rows of a library design and no open design, and the
/// positions it asks to copy.
fn four_saved_page() -> (CuttingTableUnit, Calls<i32>) {
    let ui = CuttingTableUnit::new().expect("the unit is built");
    let model = ui.global::<CuttingTableModel>();
    model.on_step_row(|_, current, step, _| (current + step).clamp(0, 3));
    model.on_row_shown(|_, _| true);
    model.on_count_rows(|_, _| 2);
    let copied = Calls::<i32>::default();
    let sink = copied.sink();
    model.on_copy_row_of(move |_, at| sink(at));
    ui.global::<LibraryModel>()
        .set_current_angles(ModelRc::new(VecModel::from(four_saved())));
    pump(0);
    (ui, copied)
}

#[test]
fn one_row_is_highlighted_shown_and_copied() {
    on_ui_thread(|| {
        let (ui, copied) = four_saved_page();
        tab_to_list(&ui);
        for _ in 0..3 {
            keys(&ui, "Down");
        }
        pump(0);
        assert_eq!(ui.get_cursor(), 2);
        assert!(exists(&ui, "Step 4"));
        assert!(exists(&ui, "C1"));
        let selected = four_saved()
            .iter()
            .filter(|item| {
                let label = format!(
                    "Step {}: facet {}, angle 0.00",
                    item.order_idx + 1,
                    item.code
                );
                find(&ui, AccessibleRole::ListItem, &label).accessible_item_selected()
                    == Some(true)
            })
            .count();
        assert_eq!(selected, 1);

        keys(&ui, "Return");
        keys(&ui, "Space");
        click(&find(&ui, AccessibleRole::Button, "Copy Step"));
        pump(600);
        click(&find(
            &ui,
            AccessibleRole::ListItem,
            "Step 5: facet T, angle 0.00",
        ));
        pump(0);
        assert_eq!(copied.take(), [2, 2, 2, 3]);
        assert_eq!(ui.get_cursor(), 3);
    });
}

#[test]
fn the_cursor_goes_when_the_list_or_its_source_changes() {
    on_ui_thread(|| {
        const HINT: &str =
            "Click a step, or move to it with Up and Down, to see it here in large type.";
        let (ui, copied) = four_saved_page();
        let library = ui.global::<LibraryModel>();
        let at_third = || {
            ui.set_cursor(2);
            pump(0);
            assert!(!exists(&ui, HINT));
        };

        at_third();
        click(&find(&ui, AccessibleRole::RadioButton, "Pavilion (2)"));
        pump(0);
        assert_eq!(ui.get_filter_mode(), 1);
        assert_eq!(ui.get_cursor(), -1, "the filter");

        at_third();
        let mut three = four_saved();
        three.pop();
        library.set_current_angles(ModelRc::new(VecModel::from(three)));
        pump(0);
        assert_eq!(ui.get_cursor(), -1, "the list");

        library.set_current_angles(ModelRc::new(VecModel::from(four_saved())));
        pump(0);
        at_third();
        let editor = ui.global::<EditorModel>();
        editor.set_cutting_rows(ModelRc::new(VecModel::from(four_saved())));
        editor.set_has_design(true);
        pump(0);
        assert_eq!(ui.get_cursor(), -1, "the source");

        for outside in [-1, 4] {
            ui.set_cursor(outside);
            pump(0);
            assert!(exists(&ui, HINT), "{outside}");
        }
        tab_to_list(&ui);
        ui.set_cursor(-1);
        pump(0);
        keys(&ui, "Return");
        assert_eq!(copied.take(), [] as [i32; 0]);
    });
}

#[test]
fn the_page_sends_the_row_or_opens_the_listed_design() {
    on_ui_thread(|| {
        let ui = two_step_page();
        let opened = Calls::<i32>::default();
        ui.global::<CuttingTableModel>().on_open_tier(opened.sink());
        let loaded = Calls::<i32>::default();
        ui.global::<EditorModel>()
            .on_act_on_selected_design(loaded.sink());
        let button = || find(&ui, AccessibleRole::Button, "Open in Design");
        let note = || find(&ui, AccessibleRole::Button, "Open C1 in Design");

        click(&button());
        click(&note());
        note().invoke_accessible_default_action();
        pump(0);
        assert_eq!(opened.take(), [4, 2, 2]);
        assert_eq!(loaded.take(), [] as [i32; 0]);

        list_saved_rows(&ui, 7);
        click(&button());
        click(&note());
        assert_eq!(loaded.take(), [3, 3]);
        assert_eq!(opened.take(), [] as [i32; 0]);
    });
}

#[test]
fn the_button_says_what_it_opens_and_why_it_cannot() {
    on_ui_thread(|| {
        let ui = two_step_page();
        let opened = Calls::<i32>::default();
        ui.global::<CuttingTableModel>().on_open_tier(opened.sink());
        let loaded = Calls::<i32>::default();
        ui.global::<EditorModel>()
            .on_act_on_selected_design(loaded.sink());
        let button = |enabled: bool| {
            let element = find(&ui, AccessibleRole::Button, "Open in Design");
            assert_eq!(element.accessible_enabled(), Some(enabled));
            element.accessible_description().unwrap_or_default()
        };
        let refused_note = || {
            let note = find(&ui, AccessibleRole::Button, "Open C1 in Design");
            assert_eq!(note.accessible_enabled(), Some(false));
            click(&note);
            note.invoke_accessible_default_action();
            pump(0);
            assert_eq!(opened.take(), [] as [i32; 0]);
            assert_eq!(loaded.take(), [] as [i32; 0]);
        };

        assert_eq!(
            button(true).as_str(),
            "Select this tier in the tier table to change its angle, indices or note."
        );

        list_saved_rows(&ui, 7);
        assert_eq!(
            button(true).as_str(),
            "Open the selected library design in the Design place. You are asked what to do with \
             unsaved changes first."
        );

        let guide = ui.global::<GuideModel>();
        guide.set_open(true);
        pump(0);
        assert_eq!(button(false), guide.get_locked_hint());
        refused_note();

        guide.set_open(false);
        list_saved_rows(&ui, -1);
        assert_eq!(
            button(false).as_str(),
            "Open a design, or select one in the library, first."
        );
        refused_note();
    });
}
