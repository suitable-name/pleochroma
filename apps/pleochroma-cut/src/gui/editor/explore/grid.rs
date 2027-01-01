//! The Paths gallery's row model.
//!
//! The gallery is a `ListView`, so only the rows in view exist. The gallery tells Rust how many
//! cards fit in a row (`PathsModel.grid_shape_changed`, fired when the column count or anything
//! that decides the rows changes); Rust builds the rows: rows of up to that many cards, then one
//! trailing row with the "Show dismissed" link and the "What Was Tried" card. The card rows
//! have one height; the last row has its own.

use super::view::{self, Side};
use crate::{MainWindow, PathsGridRow, PathsModel, PathsRowKind, gui::model_sync::push_rows};
use slint::{ComponentHandle, Model, ModelRc, VecModel, Weak};

/// What decides the rows of the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GridShape {
    /// The grid's items: the "Your design now" tile when there is one, and the path cards.
    pub items: usize,
    /// The cards that fit in one row.
    pub cols: usize,
    /// "Show dismissed" shows.
    pub dismissed_link: bool,
    /// The "What Was Tried" card shows.
    pub tried_card: bool,
}

/// The index of an item or a count as the Slint int.
fn slint_int(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// The rows of the gallery for `shape`: card rows of up to `cols` items in order, then the
/// trailing row when it has something to show.
#[must_use]
pub(super) fn grid_rows(shape: GridShape) -> Vec<PathsGridRow> {
    let cols = shape.cols.max(1);
    let mut rows = Vec::with_capacity(shape.items / cols + 2);
    let mut first = 0;
    while first < shape.items {
        let count = cols.min(shape.items - first);
        rows.push(PathsGridRow {
            kind: PathsRowKind::Cards,
            first: slint_int(first),
            count: slint_int(count),
            dismissed: false,
            tried: false,
        });
        first += count;
    }
    if shape.dismissed_link || shape.tried_card {
        rows.push(PathsGridRow {
            kind: PathsRowKind::Tail,
            first: slint_int(shape.items),
            count: 0,
            dismissed: shape.dismissed_link,
            tried: shape.tried_card,
        });
    }
    rows
}

/// What the instance's own state asks of the grid, for `cols` cards to a row.
fn shape_of(model: &PathsModel<'_>, cols: i32) -> GridShape {
    let has_result = model.get_has_result();
    GridShape {
        items: model.get_cards().row_count() + usize::from(model.get_has_base()),
        cols: usize::try_from(cols).unwrap_or(1),
        dismissed_link: has_result && model.get_dismissed_count() > 0,
        tried_card: has_result && !model.get_tried_line().is_empty(),
    }
}

/// Builds the rows of one instance for `cols` cards to a row.
pub(super) fn rebuild(model: &PathsModel<'_>, cols: i32) {
    // With another column count the model is new: the gallery scrolls to the selected card from
    // the heights of the rows that exist.
    let same_cols = model.get_grid_cols() == cols.max(1);
    model.set_grid_cols(cols.max(1));
    let rows = grid_rows(shape_of(model, cols));
    if same_cols {
        push_rows(&model.get_grid_rows(), rows, |new| model.set_grid_rows(new));
    } else {
        model.set_grid_rows(ModelRc::new(VecModel::from(rows)));
    }
}

/// Builds the rows of one instance with the column count it last reported, for the UI harness and
/// the screens that fill the model without the gallery's own callback.
#[cfg(feature = "ui-harness")]
pub(super) fn rebuild_with_reported_columns(model: &PathsModel<'_>) {
    rebuild(model, model.get_grid_cols());
}

/// Answers `grid_shape_changed` of one instance.
pub(super) fn wire(model: &PathsModel<'_>, side: Side, weak: &Weak<MainWindow>) {
    let weak = weak.clone();
    model.on_grid_shape_changed(move |cols| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        match side {
            Side::Main => rebuild(&ui.global::<PathsModel>(), cols),
            Side::Window => {
                if let Some(window) = view::window() {
                    rebuild(&window.global::<PathsModel>(), cols);
                }
            }
        }
    });
}
