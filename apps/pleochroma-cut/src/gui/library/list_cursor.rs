//! The keyboard's cursor of the library list, held by the design's id.

use crate::{LibraryModel, MainWindow};
use slint::{ComponentHandle, Model};

/// Wires `LibraryModel.move_cursor`: the cursor moves by so many rows from the design it is on,
/// and the answer is the row it then stands on, or -1 for an empty list.
pub(super) fn setup_move_cursor_callback(ui: &MainWindow) {
    let weak = ui.as_weak();
    ui.global::<LibraryModel>().on_move_cursor(move |step| {
        let Some(ui) = weak.upgrade() else { return -1 };
        let model = ui.global::<LibraryModel>();
        let list = model.get_diagram_list();
        let held = model.get_cursor_id();
        let from = (held >= 0)
            .then(|| list.iter().position(|item| item.id == held))
            .flatten();
        let to = moved(from, step, list.row_count());
        let id = to.and_then(|row| list.row_data(row)).map_or(-1, |item| item.id);
        model.set_cursor_id(id);
        to.and_then(|row| i32::try_from(row).ok()).unwrap_or(-1)
    });
}

/// The design the cursor stands on after a refresh: `held` while it is listed among `ids`.
///
/// A design that left a list that was not `refilled` hands the cursor to the one that took
/// its row `old_row`, or to the last one. After a refill, for an empty list or without a
/// row there is none (-1).
pub(super) fn after_refresh(
    held: i32,
    old_row: Option<usize>,
    ids: &[i32],
    refilled: bool,
) -> i32 {
    if held < 0 {
        return -1;
    }
    if ids.contains(&held) {
        return held;
    }
    match old_row {
        Some(row) if !refilled => ids.get(row).or_else(|| ids.last()).copied().unwrap_or(-1),
        _ => -1,
    }
}

/// The row the cursor stands on after `step` rows from the row `held`.
///
/// From no row a single step goes to the first row and a longer one to the end it points to.
/// The ends hold; an empty list has no row.
fn moved(held: Option<usize>, step: i32, rows: usize) -> Option<usize> {
    let last = rows.checked_sub(1)?;
    let Some(held) = held else {
        return Some(if step > 1 { last } else { 0 });
    };
    let by = usize::try_from(step.unsigned_abs()).unwrap_or(usize::MAX);
    let to = if step < 0 {
        held.saturating_sub(by)
    } else {
        held.saturating_add(by)
    };
    Some(to.min(last))
}

#[cfg(test)]
mod tests {
    use super::{after_refresh, moved, setup_move_cursor_callback};
    use crate::{DiagramItem, LibraryModel, MainWindow, gui::window_local};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle, ModelRc, VecModel};

    #[test]
    fn the_cursor_goes_on_with_the_next_design() {
        for (held, step, rows, expected) in [
            (None, 1, 3, Some(0)),
            (None, -1, 3, Some(0)),
            (Some(0), 1, 3, Some(1)),
            (Some(2), 1, 3, Some(2)),
            (Some(0), -1, 3, Some(0)),
            (Some(1), 5, 3, Some(2)),
            (Some(1), 1, 0, None),
            (None, 1, 0, None),
        ] {
            assert_eq!(moved(held, step, rows), expected, "{held:?} {step} {rows}");
        }
        for (held, old_row, ids, refilled, expected) in [
            (2, Some(1), &[1, 2, 3][..], false, 2),
            (2, Some(1), &[1, 3][..], false, 3),
            (3, Some(2), &[1, 2][..], false, 2),
            (2, Some(1), &[1, 3][..], true, -1),
            (2, Some(1), &[3, 2][..], true, 2),
            (2, Some(1), &[][..], false, -1),
            (-1, None, &[1, 2][..], false, -1),
            (2, None, &[1, 3][..], false, -1),
            (2, Some(1), &[1, -1][..], false, -1),
        ] {
            assert_eq!(
                after_refresh(held, old_row, ids, refilled),
                expected,
                "{held} {old_row:?} {ids:?} {refilled}"
            );
        }
    }

    #[test]
    fn the_handler_moves_from_the_held_design() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_move_cursor_callback(&ui);
            let model = ui.global::<LibraryModel>();
            let rows = [11, 12, 13].map(|id| DiagramItem {
                id,
                ..DiagramItem::default()
            });
            model.set_diagram_list(ModelRc::new(VecModel::from(rows.to_vec())));

            model.set_cursor_id(12);
            assert_eq!(model.invoke_move_cursor(1), 2);
            assert_eq!(model.get_cursor_id(), 13);
            model.set_cursor_id(99);
            assert_eq!(model.invoke_move_cursor(1), 0);
            assert_eq!(model.get_cursor_id(), 11);
            model.set_diagram_list(ModelRc::new(VecModel::from(Vec::new())));
            assert_eq!(model.invoke_move_cursor(1), -1);
            assert_eq!(model.get_cursor_id(), -1);
            window_local::release_all();
        });
    }

    #[test]
    fn a_long_step_from_no_row_goes_to_the_end_it_points_to() {
        for (held, step, rows, expected) in [
            (None, 1_000_000, 5, Some(4)),
            (None, -1_000_000, 5, Some(0)),
            (None, 1, 5, Some(0)),
            (None, -1, 5, Some(0)),
            (None, 2, 5, Some(4)),
            (Some(2), 1, 5, Some(3)),
            (Some(4), 1, 5, Some(4)),
            (Some(0), -1, 5, Some(0)),
            (Some(2), i32::MAX, 5, Some(4)),
            (Some(2), i32::MIN, 5, Some(0)),
            (None, 1, 0, None),
            (Some(3), 1, 0, None),
        ] {
            assert_eq!(moved(held, step, rows), expected, "{held:?} {step} {rows}");
        }
    }
}
