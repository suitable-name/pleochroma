//! A typed limit of the angle range table: stored for the run and kept in the row of its field.

use super::{simple_mode, state::with_panel};
use crate::{MainWindow, OptimizeModel, OptimizeRangeRow, gui::model_sync::change_row};
use slint::{ComponentHandle, Model, ModelRc, Weak};

/// Stores the typed limits of one tier of the range table and keeps them in its row.
pub(super) fn on_range_edited(
    ui: &Weak<MainWindow>,
    tier_index: i32,
    min_text: &str,
    max_text: &str,
) {
    let Ok(tier) = usize::try_from(tier_index) else {
        return;
    };
    let customised = with_panel(|panel| {
        let table = panel.ranges.as_mut()?;
        table.set(tier, min_text.to_owned(), max_text.to_owned());
        Some(simple_mode::ranges_customised(&table.listed_inputs()))
    });
    let Some(ui) = ui.upgrade() else {
        return;
    };
    let model = ui.global::<OptimizeModel>();
    // The Simple interface hides the table; this is what lets it say a range is set.
    if let Some(customised) = customised {
        model.set_ranges_customised(customised);
    }
    keep_range_text(&model.get_range_rows(), tier_index, min_text, max_text);
}

/// Writes the typed limits into the row of `tier`, unchanged: the fields of the range table
/// follow their row, so a later reset to the old value is seen. A tier without a row changes
/// nothing.
pub(super) fn keep_range_text(rows: &ModelRc<OptimizeRangeRow>, tier: i32, min: &str, max: &str) {
    let Some(row) = rows.iter().position(|row| row.tier_index == tier) else {
        return;
    };
    change_row(rows, row, |shown| {
        shown.min_text = min.into();
        shown.max_text = max.into();
    });
}
