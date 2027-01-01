//! Tests of the gallery's row model.

use super::grid::{GridShape, grid_rows};
use crate::PathsRowKind;

fn shape(items: usize, cols: usize, dismissed_link: bool, tried_card: bool) -> GridShape {
    GridShape {
        items,
        cols,
        dismissed_link,
        tried_card,
    }
}

fn card_rows(rows: &[crate::PathsGridRow]) -> Vec<(i32, i32)> {
    rows.iter()
        .filter(|row| row.kind == PathsRowKind::Cards)
        .map(|row| (row.first, row.count))
        .collect()
}

/// The grid is rows of up to `cols` cards, every item in exactly one row and in
/// order, the last row short.
#[test]
fn the_grid_is_rows_of_as_many_cards_as_fit() {
    let rows = grid_rows(shape(7, 3, false, false));
    assert_eq!(card_rows(&rows), [(0, 3), (3, 3), (6, 1)]);
    assert_eq!(rows.len(), 3, "no trailing row without a link or a card");
    let single = grid_rows(shape(2, 1, false, false));
    assert_eq!(card_rows(&single), [(0, 1), (1, 1)]);
}

/// A column count below one still builds one card per row, and no items
/// builds no card row.
#[test]
fn a_zero_column_count_reads_as_one_and_an_empty_grid_has_no_card_rows() {
    assert_eq!(
        card_rows(&grid_rows(shape(2, 0, false, false))),
        [(0, 1), (1, 1)]
    );
    assert_eq!(grid_rows(shape(0, 4, false, false)).len(), 0);
}

/// "Show dismissed" and "What Was Tried" are one trailing row after the cards,
/// carrying exactly the parts that show.
#[test]
fn the_dismissed_link_and_the_tried_card_are_a_trailing_row() {
    let rows = grid_rows(shape(4, 2, true, true));
    let tail = rows.last().expect("a trailing row");
    assert_eq!(tail.kind, PathsRowKind::Tail);
    assert!(tail.dismissed && tail.tried);
    assert_eq!(rows.len(), 3);
    let only_link = grid_rows(shape(0, 2, true, false));
    assert_eq!(only_link.len(), 1);
    assert!(only_link[0].dismissed && !only_link[0].tried);
}
