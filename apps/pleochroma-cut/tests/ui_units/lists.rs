//! Focus and draft text in repeated rows, and the cutting table's rows and cursor.

mod cutting_table;
mod history;
mod jobs;
mod library;
mod library_cursor;
mod paths;
mod planner;
mod reference;
mod stone_tab;

mod tier_table;
mod tier_tables;
mod trials;
mod tune;

use pleochroma_cut_ui_units::{
    AccessibleRole, AngleItem, CmWheelMark, CtWheel, CuttingTableModel, CuttingTableUnit,
    EditorModel, LibraryModel, RowsRow, RowsUnit, exists, find, keyboard_is_held, keys,
    on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model, ModelExt, ModelRc, SharedString, VecModel};
use std::rc::Rc;

fn row(id: i32, text: &str) -> RowsRow {
    RowsRow { id, text: text.into() }
}

#[test]
fn a_field_keeps_keyboard_and_text_when_another_row_changes() {
    on_ui_thread(|| {
        let ui = RowsUnit::new().expect("the unit is built");
        let rows = Rc::new(VecModel::from(vec![row(1, "a"), row(2, "b")]));
        ui.set_rows(ModelRc::from(Rc::clone(&rows)));
        let assert_text = |label, expected| {
            let value = find(&ui, AccessibleRole::TextInput, label).accessible_value();
            assert_eq!(value.as_deref(), Some(expected));
        };

        pump(0);
        for chord in ["Tab", "Tab", "End"] {
            keys(&ui, chord);
        }
        type_text(&ui, "x");
        assert_text("Row 2", "bx");

        rows.set_row_data(0, row(1, "z"));
        pump(0);
        type_text(&ui, "y");
        assert_text("Row 1", "z");
        assert_text("Row 2", "bxy");

        rows.insert(0, row(9, "new"));
        pump(0);
        type_text(&ui, "w");
        assert_text("Row 9", "new");
        assert_text("Row 2", "bxyw");

        rows.remove(0);
        pump(0);
        assert_text("Row 2", "bxyw");
        assert!(keyboard_is_held(&ui));

        ui.set_rows(ModelRc::new(VecModel::from(vec![row(1, "z"), row(2, "b")])));
        pump(0);
        assert_text("Row 2", "b");
        assert!(!keyboard_is_held(&ui));
    });
}

fn step(order_idx: i32, side: i32, code: &str) -> AngleItem {
    AngleItem {
        order_idx,
        side,
        code: code.into(),
        ..AngleItem::default()
    }
}

fn four() -> Vec<AngleItem> {
    vec![
        step(0, -1, "P1"),
        step(1, -1, "P2"),
        step(2, -1, "P3"),
        step(3, 1, "C1"),
    ]
}

const fn shows(side: i32, mode: i32) -> bool {
    mode == 0 || (mode == 1 && side < 0) || (mode == 2 && side > 0)
}

fn shown_rows(angles: &ModelRc<AngleItem>, mode: i32) -> impl Iterator<Item = AngleItem> + '_ {
    angles.model_tracker().track_row_count_changes();
    (0..angles.row_count())
        .filter_map(|row| angles.row_data_tracked(row))
        .filter(move |row| shows(row.side, mode))
}

fn count_rows(angles: &ModelRc<AngleItem>, mode: i32) -> i32 {
    i32::try_from(shown_rows(angles, mode).count()).unwrap_or(0)
}

fn step_row(angles: &ModelRc<AngleItem>, current: i32, delta: i32, mode: i32) -> i32 {
    angles.model_tracker().track_row_count_changes();
    let positions: Vec<i32> = (0_i32..)
        .zip(0..angles.row_count())
        .filter(|&(_, at)| {
            angles
                .row_data_tracked(at)
                .is_some_and(|row| shows(row.side, mode))
        })
        .map(|(position, _)| position)
        .collect();
    let Some(last) = positions.len().checked_sub(1) else {
        return -1;
    };
    let target = match positions.iter().position(|&position| position == current) {
        Some(position) => {
            let delta = isize::try_from(delta).unwrap_or(if delta < 0 { isize::MIN } else { isize::MAX });
            position.saturating_add_signed(delta).min(last)
        }
        None if delta < -1 || delta == 1 => 0,
        None => last,
    };
    positions[target]
}

/// The plain rule of `split_indices`: the list's parts, none for an empty list.
fn split_indices(list: &str) -> Vec<SharedString> {
    if list.is_empty() {
        return Vec::new();
    }
    list.split('\u{1f}').map(SharedString::from).collect()
}

/// A wheel with one mark per index, without geometry.
fn wheel_of(list: &str, teeth: i32) -> CtWheel {
    let marks: Vec<CmWheelMark> = split_indices(list)
        .into_iter()
        .map(|label| CmWheelMark {
            label,
            ..CmWheelMark::default()
        })
        .collect();
    if marks.is_empty() {
        return CtWheel::default();
    }
    let caption = format!("{teeth}-tooth index wheel, {} indices marked", marks.len()).into();
    CtWheel {
        caption,
        marks: ModelRc::new(VecModel::from(marks)),
        ..CtWheel::default()
    }
}

/// The page with `rows` as the open design's cutting rows on a 96 gear, at `width` x 800 px.
pub fn table(rows: Vec<AngleItem>, width: u16) -> CuttingTableUnit {
    let ui = CuttingTableUnit::new().expect("the unit is built");
    let table = ui.global::<CuttingTableModel>();
    table.on_split_indices(|list| ModelRc::new(VecModel::from(split_indices(&list))));
    table.on_shown_as_text(|list, _, _| {
        let count = split_indices(&list).len();
        count == 0 || count >= 16
    });
    table.on_chip_columns(|list, _, _| {
        i32::try_from(split_indices(&list).len().min(6)).unwrap_or(0)
    });
    table.on_wheel_of(|list, teeth| wheel_of(&list, teeth));
    table.on_row_shown(|side, mode| match mode {
        1 => side < 0,
        2 => side > 0,
        _ => true,
    });
    table.on_count_rows(|angles, mode| count_rows(&angles, mode));
    table.on_step_row(|angles, current, delta, mode| step_row(&angles, current, delta, mode));

    let editor = ui.global::<EditorModel>();
    editor.set_has_design(true);
    editor.set_enabled(true);
    editor.set_gear_teeth(96);
    editor.set_cutting_rows(ModelRc::new(VecModel::from(rows)));
    pleochroma_cut_ui_units::resize!(ui, f32::from(width), 800.0);
    ui
}

#[test]
fn the_cutting_table_forgets_its_cursor_with_its_rows() {
    on_ui_thread(|| {
        let ui = CuttingTableUnit::new().expect("the unit is built");
        let library = ui.global::<LibraryModel>();
        let rows = Rc::new(VecModel::from(four()));
        library.set_current_angles(ModelRc::from(Rc::clone(&rows)));
        ui.global::<CuttingTableModel>()
            .on_count_rows(|angles, mode| count_rows(&angles, mode));
        pump(0);

        ui.set_cursor(2);
        rows.set_row_data(1, step(1, -1, "P9"));
        pump(0);
        assert_eq!(ui.get_cursor(), 2);

        rows.push(step(4, 1, "C2"));
        pump(0);
        assert_eq!(ui.get_cursor(), -1);

        ui.set_cursor(1);
        ui.set_filter_mode(1);
        pump(0);
        assert_eq!(ui.get_cursor(), -1);

        ui.set_filter_mode(0);
        pump(0);
        ui.set_cursor(1);
        rows.remove(0);
        pump(0);
        assert_eq!(ui.get_cursor(), -1);

        ui.set_cursor(1);
        rows.set_vec(Vec::new());
        pump(0);
        assert_eq!(ui.get_cursor(), -1);

        let other = Rc::new(VecModel::from(four()));
        rows.set_vec(four());
        pump(0);
        ui.set_cursor(1);
        library.set_current_angles(ModelRc::from(Rc::clone(&other)));
        pump(0);
        assert_eq!(ui.get_cursor(), -1);

        assert!(exists(&ui, "Pavilion (3)"));
        assert!(exists(&ui, "Crown (1)"));
        other.set_row_data(2, step(2, 1, "C0"));
        pump(0);
        assert!(exists(&ui, "Pavilion (2)"));
        assert!(exists(&ui, "Crown (2)"));
    });
}

#[test]
fn the_page_shows_the_rows_of_the_open_design() {
    on_ui_thread(|| {
        let rows = [
            (0, -1, "P1", "3-27-51", "3\u{1f}27\u{1f}51"),
            (1, -1, "P2", "4, 56", "4\u{1f}56"),
            (2, 1, "C1", "12", "12"),
        ]
        .map(|(order_idx, side, code, index_val, index_list)| AngleItem {
            index_val: index_val.into(),
            index_list: index_list.into(),
            ..step(order_idx, side, code)
        });
        let ui = table(rows.into(), 1200);
        for label in ["Pavilion (2)", "Crown (1)", "Index Chip 27", "Index Chip 56", "Index Chip 12"] {
            assert!(exists(&ui, label), "missing {label}");
        }

        let model = ui.global::<CuttingTableModel>();
        let rows = ui.global::<EditorModel>().get_cutting_rows();
        for (current, delta, filter, expected) in
            [(-1, 1, 0, 0), (2, 1, 0, 2), (0, 1_000_000, 1, 1), (-1, 1, 2, 2)]
        {
            assert_eq!(model.invoke_step_row(rows.clone(), current, delta, filter), expected);
        }
        let fifteen = ["1"; 15].join("\u{1f}");
        assert!(!model.invoke_shown_as_text(fifteen.as_str().into(), 500.0, 13.0));
        assert!(model.invoke_shown_as_text(format!("{fifteen}\u{1f}16").into(), 500.0, 13.0));
        assert_eq!(model.invoke_split_indices("".into()).row_count(), 0);
    });
}
