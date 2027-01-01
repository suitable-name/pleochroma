//! The keyboard cursor of the library's cutting-instructions table.
//!
//! `cutting_table.slint` hides the rows that a Pavilion or Crown filter leaves out, and Slint
//! has no loop to find the next visible row. So Up, Down, Home and End call
//! `CuttingTableModel.step_row(angles, current, step, mode)`, which returns the position in the
//! list the cursor moves to. The logic is a pure function over the positions of the visible rows
//! ([`step_row_cursor`]), so tests can run without a window.

use crate::gui::messages::MessageKind;
use super::shared::side_shown_in_mode;
use crate::{
    AngleItem, CtWheel, CuttingTableModel, EditorModel, MainWindow,
    gui::{index_list, model_sync::tracked_rows, show_toast},
};
use pleochroma::cast::f32_to_usize;
use pleochroma_editor::cutting_mode::{
    dial::{IndexWheel, MarkedIndex},
    display::marked_caption,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

/// The position in the list of every row that the filter `mode` (0 = All, 1 = Pavilion,
/// 2 = Crown) shows, in the order the table draws them.
fn visible_positions(angles: &[AngleItem], mode: i32) -> Vec<i32> {
    (0..)
        .zip(angles)
        .filter(|(_, angle)| side_shown_in_mode(angle.side, mode))
        .map(|(position, _)| position)
        .collect()
}

/// Where the cursor goes when it moves `step` rows from `current` over the rows `visible`.
///
/// `visible` holds their positions in the list, top to bottom. The result is one of `visible`, or
/// `-1` when the list is empty.
///
/// - `current` is one of the rows: move by `step` and stop at the first or last row (no wrap).
///   A step far larger than the list (Home and End pass one) lands on the end.
/// - `current` is not one of the rows (the cursor is unset at `-1`, or the filter just hid its
///   row): a single step down lands on the first row and a single step up on the last; a long
///   step is Home or End and lands on the end it points to.
#[must_use]
pub(super) fn step_row_cursor(visible: &[i32], current: i32, step: i32) -> i32 {
    let Some(last) = visible.len().checked_sub(1) else {
        return -1;
    };
    let target = match visible.iter().position(|&index| index == current) {
        Some(position) => {
            let wanted = i64::try_from(position)
                .unwrap_or(0)
                .saturating_add(i64::from(step));
            usize::try_from(wanted.max(0)).map_or(0, |wanted| wanted.min(last))
        }
        None if step.unsigned_abs() > 1 => {
            if step > 0 {
                last
            } else {
                0
            }
        }
        None => {
            if step > 0 {
                0
            } else {
                last
            }
        }
    };
    visible.get(target).copied().unwrap_or(-1)
}

/// Wires the questions of the Cutting Instructions list: the cursor, the counts of the filter,
/// the index chips and opening a step's tier. The two copy callbacks are wired in
/// `library::clipboard`.
pub(in crate::gui) fn setup_cutting_table_callbacks(ui: &MainWindow) {
    ui.global::<CuttingTableModel>()
        .on_step_row(|angles, current, step, mode| {
            let angles = tracked_rows(&angles);
            step_row_cursor(&visible_positions(&angles, mode), current, step)
        });
    // The page counts the rows it shows, which may be the open design's rows rather than the
    // library's.
    ui.global::<CuttingTableModel>()
        .on_count_rows(|angles, mode| super::shared::count_angles_for_mode(&tracked_rows(&angles), mode));
    ui.global::<CuttingTableModel>()
        .on_split_indices(|list| ModelRc::new(VecModel::from(index_list::texts(&list))));
    ui.global::<CuttingTableModel>()
        .on_shown_as_text(|list, room, font_size| shown_as_text(&list, room, font_size));
    ui.global::<CuttingTableModel>()
        .on_chip_columns(|list, room, font_size| {
            i32::try_from(chip_columns(&list, room, font_size)).unwrap_or(i32::MAX)
        });
    ui.global::<CuttingTableModel>()
        .on_wheel_of(|list, teeth| wheel_of(&list, teeth));
    ui.global::<CuttingTableModel>()
        .on_row_shown(side_shown_in_mode);

    // The button and the note of a step of the open design: the Design place with the tier of
    // that row selected and shown in the Tier form (tier table and inspector unfolded, the tier
    // editor pane), and the viewport given back to the editor's design (`commands::show_tier`).
    let ui_weak = ui.as_weak();
    ui.global::<CuttingTableModel>().on_open_tier(move |row| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let tiers = ui.global::<EditorModel>().get_tiers().row_count();
        if usize::try_from(row).is_ok_and(|row| row < tiers) {
            crate::gui::commands::show_tier(&ui, row);
        } else {
            // The tier went away since the list was built.
            show_toast(
                &ui,
                "This step's tier is no longer in the open design.",
                MessageKind::Info,
            );
        }
    });
}

/// The wheel of the indices in `list` on a gear of `teeth` teeth: a mark for each text that
/// names a position, none ticked. No teeth or no such text: the empty wheel.
fn wheel_of(list: &str, teeth: i32) -> CtWheel {
    let Some(teeth) = u32::try_from(teeth).ok().filter(|teeth| *teeth > 0) else {
        return CtWheel::default();
    };
    let marks: Vec<MarkedIndex> = index_list::texts(list)
        .into_iter()
        .filter_map(|text| {
            index_list::value(&text).map(|value| MarkedIndex {
                value,
                text: text.to_string(),
                ticked: false,
            })
        })
        .collect();
    if marks.is_empty() {
        return CtWheel::default();
    }
    let wheel = IndexWheel::of_marks(teeth, &marks);
    CtWheel {
        caption: marked_caption(teeth, marks.len()).into(),
        minor: wheel.minor_ticks.into(),
        major: wheel.major_ticks.into(),
        spokes: wheel.spokes.into(),
        marks: ModelRc::new(VecModel::from(index_list::wheel_marks(wheel.marks))),
        numbers: ModelRc::new(VecModel::from(index_list::wheel_scale(wheel.scale))),
    }
}

/// From this many indices on a row shows them as text, however wide it is.
const TEXT_FROM: usize = 16;
/// What a chip (`CtChip`) is wider than its text, and the space to the next chip, in px.
const CHIP_PADDING: f32 = 14.0;
const CHIP_SPACING: f32 = 5.0;

/// The width of a chip (`CtChip`) with `text`: the widest a bold character gets, in parts of the
/// font size (a digit 0.7, any other 1.0), and the padding.
fn chip_width(text: &str, font_size: f32) -> f32 {
    let ems: f32 = text
        .chars()
        .map(|c| if c.is_ascii_digit() { 0.7 } else { 1.0 })
        .sum();
    ems.mul_add(font_size, CHIP_PADDING)
}

/// The columns of a grid of the chips of `list`; the widest chip counts for all. 0 for an empty
/// list and when one chip alone is wider than `room`.
fn chip_columns(list: &str, room: f32, font_size: f32) -> usize {
    let chips = index_list::texts(list);
    let Some(widest) = chips
        .iter()
        .map(|chip| chip_width(chip, font_size))
        .reduce(f32::max)
    else {
        return 0;
    };
    if widest > room {
        return 0;
    }
    let fit = ((room + CHIP_SPACING) / (widest + CHIP_SPACING)).floor();
    f32_to_usize(fit).clamp(1, chips.len())
}

/// Whether a row shows its index list `list` as one text instead of chips in `font_size`: from
/// [`TEXT_FROM`] indices on, where the chips need more than `room` px, and for a tier without an
/// index (its printed text shows). A chip cut off at the edge reads as another index (40 as 4),
/// and a hidden one is missing without a sign; the text ends in "...".
fn shown_as_text(list: &str, room: f32, font_size: f32) -> bool {
    let chips = index_list::texts(list);
    let needed: f32 = chips
        .iter()
        .map(|chip| chip_width(chip, font_size) + CHIP_SPACING)
        .sum();
    chips.is_empty() || chips.len() >= TEXT_FROM || needed - CHIP_SPACING > room
}

#[cfg(test)]
mod tests {
    use super::{
        chip_columns, chip_width, setup_cutting_table_callbacks, shown_as_text,
        side_shown_in_mode, step_row_cursor, visible_positions, wheel_of,
    };
    use crate::{
        AngleItem, CuttingTableModel, EditorModel, EditorTierItem, MainWindow, MessageModel,
        gui::index_list::join,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{
        ComponentHandle, Model, ModelRc, VecModel,
        private_unstable_api::re_exports::PropertyTracker,
    };
    use std::rc::Rc;

    fn angle(order_idx: i32, side: i32) -> AngleItem {
        AngleItem {
            order_idx,
            side,
            facet: "P1".into(),
            code: "P1".into(),
            angle: "0.0".into(),
            index_val: "".into(),
            index_list: "".into(),
            notes: "".into(),
            second_line: "".into(),
            table_row: -1,
        }
    }

    #[test]
    fn an_empty_table_has_no_cursor_row() {
        assert_eq!(step_row_cursor(&[], -1, 1), -1);
        assert_eq!(step_row_cursor(&[], 3, -1), -1);
    }

    #[test]
    fn down_from_the_unset_cursor_lands_on_the_first_row_and_up_on_the_last() {
        let rows = [4, 5, 6];
        assert_eq!(step_row_cursor(&rows, -1, 1), 4);
        assert_eq!(step_row_cursor(&rows, -1, -1), 6);
    }

    #[test]
    fn a_step_moves_one_row_and_stops_at_both_ends() {
        let rows = [0, 1, 2];
        assert_eq!(step_row_cursor(&rows, 0, 1), 1);
        assert_eq!(step_row_cursor(&rows, 1, 1), 2);
        assert_eq!(step_row_cursor(&rows, 2, 1), 2);
        assert_eq!(step_row_cursor(&rows, 2, -1), 1);
        assert_eq!(step_row_cursor(&rows, 0, -1), 0);
    }

    #[test]
    fn home_and_end_reach_the_ends_from_anywhere() {
        let rows = [3, 5, 8, 9];
        assert_eq!(step_row_cursor(&rows, 5, 1_000_000), 9);
        assert_eq!(step_row_cursor(&rows, 8, -1_000_000), 3);
        // From the unset cursor too: Home is the first row, End the last.
        assert_eq!(step_row_cursor(&rows, -1, -1_000_000), 3);
        assert_eq!(step_row_cursor(&rows, -1, 1_000_000), 9);
        // The largest steps cannot overflow.
        assert_eq!(step_row_cursor(&rows, 3, i32::MAX), 9);
        assert_eq!(step_row_cursor(&rows, 9, i32::MIN), 3);
    }

    /// The cursor row was hidden by a filter change: the next press starts from the edge.
    #[test]
    fn a_cursor_on_a_hidden_row_restarts_from_the_edge() {
        let rows = [1, 2];
        assert_eq!(step_row_cursor(&rows, 7, 1), 1);
        assert_eq!(step_row_cursor(&rows, 7, -1), 2);
    }

    /// Up and Down count rows of the list, whatever number is printed on them.
    #[test]
    fn the_cursor_steps_over_positions_with_gaps_and_repeats() {
        let step = |orders: &[i32], current, step| {
            let rows: Vec<AngleItem> = orders.iter().map(|&order| angle(order, -1)).collect();
            step_row_cursor(&visible_positions(&rows, 0), current, step)
        };
        let gaps = [0, 1, 3, 4];
        assert_eq!(step(&gaps, 2, 1), 3);
        assert_eq!(step(&gaps, 3, 1), 3);
        for (current, expected) in [(-1, 0), (0, 1), (1, 2), (2, 2)] {
            assert_eq!(step(&[0, 0, 0], current, 1), expected, "from {current}");
        }
        assert_eq!(visible_positions(&[], 0), [] as [i32; 0]);
        assert_eq!(step(&[], -1, 1), -1);
    }

    /// Steps count visible rows, not printed numbers: a Crown filter skips the pavilion rows.
    #[test]
    fn steps_skip_the_rows_a_filter_hides() {
        // Sides pavilion, crown, pavilion, crown, crown; the first two print the same number.
        let angles = [
            angle(5, -1),
            angle(5, 1),
            angle(2, -1),
            angle(3, 1),
            angle(4, 1),
        ];
        let crown = visible_positions(&angles, 2);
        assert_eq!(crown, vec![1, 3, 4]);
        assert_eq!(step_row_cursor(&crown, 1, 1), 3);
        assert_eq!(step_row_cursor(&crown, 3, -1), 1);
        let pavilion = visible_positions(&angles, 1);
        assert_eq!(pavilion, vec![0, 2]);
        assert_eq!(step_row_cursor(&pavilion, 0, 1), 2);
        assert_eq!(visible_positions(&angles, 0), vec![0, 1, 2, 3, 4]);
    }

    /// Six chips of two digits in 11 px are 6 x (15.4 + 14) + 5 x 5 = 201.4 px wide.
    #[test]
    fn indices_are_chips_only_where_all_of_them_fit() {
        let six = join(["96", "08", "16", "24", "32", "40"]);
        assert!(!shown_as_text(&six, 202.0, 11.0));
        assert!(shown_as_text(&six, 201.0, 11.0));
        assert!(shown_as_text(&six, 202.0, 13.0));
        assert!(!shown_as_text(&join(["Table"]), 200.0, 11.0));
        assert!(shown_as_text(&join(["a long note of the sheet"]), 200.0, 11.0));
        assert!(shown_as_text("", 0.0, 11.0));
        assert!(shown_as_text("", 200.0, 11.0));
        for (text, width) in [("88", 39.2_f32), ("11.50", 82.4), ("", 14.0)] {
            assert!((chip_width(text, 18.0) - width).abs() < 1e-3, "{text}");
        }
    }

    #[test]
    fn sixteen_indices_are_text_in_any_room() {
        let list = |count: usize| join(std::iter::repeat_n("8", count));
        assert!(!shown_as_text(&list(15), 10_000.0, 11.0));
        assert!(shown_as_text(&list(16), 10_000.0, 11.0));
    }

    #[test]
    fn chips_stand_in_as_many_columns_as_fit() {
        let n = |count: usize| join(std::iter::repeat_n("88", count));
        for (list, room, columns) in [
            (n(40), 304.0, 6),
            (n(40), 304.5, 7),
            (n(3), 304.0, 3),
            (n(1), 39.3, 1),
            (n(1), 39.0, 0),
            (n(40), 0.0, 0),
            (join::<&str>([]), 304.0, 0),
            (join(["8", "11.50"]), 304.0, 2),
            (join(["a long note of the sheet"]), 304.0, 0),
        ] {
            assert_eq!(chip_columns(&list, room, 18.0), columns, "{list} in {room}");
        }
    }

    #[test]
    fn the_wheel_marks_what_can_be_read() {
        let of = |texts: &[&str], teeth: i32| wheel_of(&join(texts), teeth);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;

        let pair = of(&["24", "72"], 96);
        assert_eq!(pair.marks.row_count(), 2);
        let right = pair.marks.row_data(0).expect("a mark");
        let left = pair.marks.row_data(1).expect("a mark");
        assert_eq!((right.label.as_str(), left.label.as_str()), ("24", "72"));
        assert!(!right.ticked && !left.ticked);
        assert!(near(right.x, 0.88) && near(right.y, 0.5), "{right:?}");
        assert!(near(left.x, 0.12) && near(left.y, 0.5), "{left:?}");
        assert_eq!(pair.caption, "96-tooth index wheel, 2 indices marked");
        assert!(!pair.minor.is_empty());
        assert_eq!(pair.numbers.row_count(), 16);

        let halves = of(&["03.50", "11.50", "19.50"], 96);
        let labels: Vec<String> = halves
            .marks
            .iter()
            .map(|mark| mark.label.to_string())
            .collect();
        assert_eq!(labels, ["03.50", "11.50", "19.50"]);

        let top = of(&["96"], 96);
        assert_eq!(top.marks.row_count(), 1);
        let mark = top.marks.row_data(0).expect("a mark");
        assert!(near(mark.x, 0.5) && near(mark.y, 0.12), "{mark:?}");
        assert_eq!(mark.label, "96");

        let partly = of(&["12", "x"], 96);
        assert_eq!(partly.marks.row_count(), 1);
        assert_eq!(partly.marks.row_data(0).expect("a mark").label, "12");
        assert_eq!(partly.caption, "96-tooth index wheel, 1 index marked");

        let nothing: [(&[&str], i32); 6] = [
            (&["Table"], 96),
            (&["24"], 0),
            (&["24"], -96),
            (&[], 96),
            (&["inf"], 96),
            (&["3-9"], 96),
        ];
        for (texts, teeth) in nothing {
            let wheel = of(texts, teeth);
            assert_eq!(wheel.caption, "", "{texts:?} on {teeth}");
            assert_eq!(wheel.marks.row_count(), 0, "{texts:?} on {teeth}");
            assert_eq!(wheel.minor, "", "{texts:?} on {teeth}");
            assert_eq!(wheel.numbers.row_count(), 0, "{texts:?} on {teeth}");
        }
    }

    #[test]
    fn an_index_stands_where_its_own_gear_puts_it() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        for (teeth, x, y) in [(96, 0.88, 0.5), (80, 0.861_401, 0.617_426)] {
            let wheel = wheel_of(&join(["24"]), teeth);
            let mark = wheel.marks.row_data(0).expect("a mark");
            assert!(near(mark.x, x) && near(mark.y, y), "{teeth}: {mark:?}");
            assert!(
                wheel.caption.starts_with(&format!("{teeth}-tooth")),
                "{teeth}: {}",
                wheel.caption
            );
        }
    }

    /// A step opens the tier of its row, whatever the tiers are called; a row that names no
    /// tier says so and changes nothing.
    #[test]
    fn a_step_opens_the_tier_of_its_row() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_cutting_table_callbacks(&ui);
            let editor = ui.global::<EditorModel>();
            let tiers = [("Table", "T"), ("Star", "C1"), ("P1", "P2")].map(|(name, code)| {
                EditorTierItem {
                    name: name.into(),
                    code: code.into(),
                    ..EditorTierItem::default()
                }
            });
            editor.set_tiers(ModelRc::new(VecModel::from(Vec::from(tiers))));
            ui.set_active_tab(1);
            editor.set_selected_tier_index(-1);
            let model = ui.global::<CuttingTableModel>();

            model.invoke_open_tier(1);
            assert_eq!(editor.get_selected_tier_index(), 1);
            assert_eq!(ui.get_active_tab(), 0);
            assert_eq!(ui.get_toast_message(), "");

            for row in [3, -1] {
                ui.set_active_tab(1);
                model.invoke_open_tier(row);
                assert_eq!(editor.get_selected_tier_index(), 1, "{row}");
                assert_eq!(ui.get_active_tab(), 1, "{row}");
                assert_eq!(
                    ui.get_toast_message(),
                    "This step's tier is no longer in the open design.",
                    "{row}"
                );
                assert_eq!(ui.global::<MessageModel>().get_kind(), "info", "{row}");
            }
        });
    }

    /// The set-up answers the filter counts, the cursor, the chips and opening a tier. A pure
    /// callback without a handler would answer 0, "" or an empty list.
    #[test]
    fn the_questions_of_the_cutting_table_are_answered_after_the_set_up() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_cutting_table_callbacks(&ui);
            let model = ui.global::<CuttingTableModel>();
            let rows = ModelRc::new(VecModel::from(vec![
                angle(0, -1),
                angle(1, 0),
                angle(2, 1),
            ]));

            for (mode, expected) in [(0, 3), (1, 1), (2, 1)] {
                assert_eq!(model.invoke_count_rows(rows.clone(), mode), expected, "{mode}");
            }
            assert_eq!(model.invoke_step_row(rows, -1, 1, 2), 2);
            let list = join(["4", "56"]);
            let chips: Vec<String> = model
                .invoke_split_indices(list.clone())
                .iter()
                .map(|chip| chip.as_str().to_owned())
                .collect();
            assert_eq!(chips, ["4", "56"]);
            assert!(model.invoke_shown_as_text(list, 10.0, 13.0));
            model.invoke_open_tier(0);
            assert_eq!(
                ui.get_toast_message(),
                "This step's tier is no longer in the open design."
            );
        });
    }

    /// The page's callbacks are wired to the list of indices.
    #[test]
    fn the_page_asks_rust_for_chips_and_wheel() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_cutting_table_callbacks(&ui);
            let model = ui.global::<CuttingTableModel>();
            let list = join(["24", "72"]);

            let chips = model.invoke_split_indices(list.clone());
            let chips: Vec<String> = chips.iter().map(|chip| chip.as_str().to_owned()).collect();
            assert_eq!(chips, ["24", "72"]);
            assert!(!model.invoke_shown_as_text(list.clone(), 500.0, 13.0));
            assert!(model.invoke_shown_as_text("".into(), 500.0, 13.0));
            let wheel = model.invoke_wheel_of(list, 96);
            assert_eq!(wheel.caption, "96-tooth index wheel, 2 indices marked");
            assert_eq!(wheel.marks.row_count(), 2);
            let empty = model.invoke_wheel_of("".into(), 96);
            assert_eq!(empty.caption, "");
            assert_eq!(empty.marks.row_count(), 0);
        });
    }

    /// The tracker stands in for a binding: a row changed, added or removed in the same list
    /// marks it dirty.
    #[test]
    fn a_binding_that_counts_rows_hears_of_a_row_changed_in_place() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_cutting_table_callbacks(&ui);
            let rows = Rc::new(VecModel::from(vec![
                angle(0, -1),
                angle(1, -1),
                angle(2, -1),
                angle(3, 1),
            ]));
            let list = || ModelRc::from(Rc::clone(&rows));
            let tracker = Box::pin(<PropertyTracker>::default());
            let model = ui.global::<CuttingTableModel>();
            let pavilion = || tracker.as_ref().evaluate(|| model.invoke_count_rows(list(), 1));

            assert_eq!(pavilion(), 3);
            assert!(!tracker.is_dirty());
            rows.set_row_data(0, angle(0, 1));
            assert!(tracker.is_dirty(), "a changed row");
            assert_eq!(pavilion(), 2);

            rows.push(angle(4, -1));
            assert!(tracker.is_dirty(), "an added row");
            assert_eq!(pavilion(), 3);
            rows.remove(1);
            assert!(tracker.is_dirty(), "a removed row");
            assert_eq!(pavilion(), 2);

            tracker
                .as_ref()
                .evaluate(|| model.invoke_step_row(list(), 0, 1, 1));
            assert!(!tracker.is_dirty());
            rows.set_row_data(rows.row_count() - 1, angle(4, 1));
            assert!(tracker.is_dirty(), "a changed row under the cursor");

            assert_eq!(model.invoke_count_rows(list(), 0), 4);
        });
    }

    #[test]
    fn the_page_asks_the_rule_for_each_row() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_cutting_table_callbacks(&ui);
            let model = ui.global::<CuttingTableModel>();
            for (mode, expected) in [
                (0, [true, true, true]),
                (1, [true, false, false]),
                (2, [false, false, true]),
                (7, [true, true, true]),
            ] {
                for (side, shown) in [-1, 0, 1].into_iter().zip(expected) {
                    assert_eq!(model.invoke_row_shown(side, mode), shown, "{side} {mode}");
                    assert_eq!(side_shown_in_mode(side, mode), shown, "{side} {mode}");
                }
            }
        });
    }
}
