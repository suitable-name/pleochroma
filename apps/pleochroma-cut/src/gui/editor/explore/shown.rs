//! The finished rows of what the panel shows, and how a shown list takes new ones.
//!
//! A list model is another object for Slint even when its rows are equal, and every element of
//! the list is then built again. So the rows of a result are built once, and the lists inside a
//! row are brought up to date in place.

use super::{
    rows::{base_tile, card, tried_row, weakness_row},
    state::{Level, StoredRun},
    view::look_rows,
};
use crate::{
    PathsBaseTile, PathsCard, PathsTriedRow, PathsWeaknessRow, gui::model_sync::push_rows,
};
use pleochroma_cut_core::explore::SenseResult;
use pleochroma_editor::explore_view::{
    ResultView, base_only_result, result_view, text::BASE_TILE_TITLE,
};
use slint::{Model, ModelRc};
use std::sync::Arc;

/// The finished rows of the shown run, built once, so that a second push finds them equal.
pub(super) struct RunRows {
    run: Arc<StoredRun>,
    title: String,
    /// The view the rows were made from.
    pub view: ResultView,
    /// One card per path of the result, in the result's order.
    pub cards: Vec<PathsCard>,
    /// The weakness rows of the level.
    pub weaknesses: Vec<PathsWeaknessRow>,
    /// The rows of "What Was Tried".
    pub tried: Vec<PathsTriedRow>,
    /// The tile of the base design.
    pub tile: PathsBaseTile,
}

impl RunRows {
    /// `held` while it is of the run of `level` under `title`, else new rows.
    #[must_use]
    pub(super) fn of(held: Option<Self>, level: &Level, title: &str) -> Self {
        if let Some(held) = held
            && Arc::ptr_eq(&held.run, &level.run)
            && held.title == title
        {
            return held;
        }
        let view = result_view(&level.run.result, level.run.size_label, title);
        Self {
            run: Arc::clone(&level.run),
            title: title.to_owned(),
            cards: view.cards.iter().map(card).collect(),
            weaknesses: view.weaknesses.iter().map(weakness_row).collect(),
            tried: view.tried_rows.iter().map(tried_row).collect(),
            tile: base_tile(&view.base_tile),
            view,
        }
    }
}

/// The rows of a look without a result.
pub(super) struct SenseRows {
    sense: Arc<SenseResult>,
    /// The weakness rows of the look.
    pub weaknesses: Vec<PathsWeaknessRow>,
    /// The line that stands for no weakness, else empty.
    pub no_weakness_text: String,
    /// The tile of the base design.
    pub tile: PathsBaseTile,
}

impl SenseRows {
    /// `held` while it is of `sense`, else new rows.
    #[must_use]
    pub(super) fn of(held: Option<Self>, sense: &Arc<SenseResult>) -> Self {
        if let Some(held) = held
            && Arc::ptr_eq(&held.sense, sense)
        {
            return held;
        }
        let (rows, no_weakness_text) = look_rows(sense);
        // The tile reads the figures alone, so it does not depend on the form.
        let shell = base_only_result(sense);
        Self {
            sense: Arc::clone(sense),
            weaknesses: rows.iter().map(weakness_row).collect(),
            no_weakness_text,
            tile: base_tile(&pleochroma_editor::explore_view::base_tile(
                &shell,
                BASE_TILE_TITLE,
            )),
        }
    }
}

/// Brings the inner list of every shown row up to date and puts it into the new row, so that an
/// unchanged row compares equal.
pub(super) fn keep_inner<T: Clone + 'static, U: Clone + PartialEq + 'static>(
    shown: &ModelRc<T>,
    rows: &mut [T],
    inner: fn(&mut T) -> &mut ModelRc<U>,
) {
    for (index, row) in rows.iter_mut().enumerate() {
        let Some(mut old) = shown.row_data(index) else {
            continue;
        };
        let mut kept = inner(&mut old).clone();
        let items: Vec<U> = inner(row).iter().collect();
        let mut replaced = None;
        push_rows(&kept, items, |new| replaced = Some(new));
        if let Some(new) = replaced {
            kept = new;
        }
        *inner(row) = kept;
    }
}
