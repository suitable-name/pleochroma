//! The chart's geometry: where an index and a figure fall in the plot, the chart lines, the
//! built-in materials and how their labels and chips are laid out. Slint-free, so it is tested
//! directly.

use pleochroma_cut_core::{MaterialCatalogue, MaterialKind};
use pleochroma_editor::ri_range::{RiGridRow, RiRange};
use std::{fmt::Write as _, sync::LazyLock};

/// The ends of the axis are the ends of the traced grid.
pub(super) use pleochroma_editor::ri_range::{GRID_FIRST_N as RI_MIN, GRID_LAST_N as RI_MAX};

/// Two labels in one row start at least this far apart, in pixels. A name closer than that to
/// the one before it in every row is left to the chips.
pub(super) const MIN_LABEL_START_GAP_PX: f64 = 24.0;

/// The free space between two labels of one row, in pixels.
const LABEL_GAP_PX: f64 = 6.0;

/// The room a label needs right of its tick before its text starts, in pixels.
const LABEL_INDENT_PX: f64 = 3.0;

/// The width of one character of a tick label (9 px text), in pixels.
const LABEL_CHAR_PX: f64 = 5.0;

/// The width of one character of a chip (11 px bold text), in pixels.
const CHIP_CHAR_PX: f64 = 6.6;

/// The room a chip needs besides its text, in pixels.
const CHIP_PAD_PX: f64 = 20.0;

/// The gap between two chips of a row, in pixels.
pub(super) const CHIP_SPACING_PX: f64 = 6.0;

/// A built-in material on the axis.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct BuiltIn {
    /// The material's name.
    pub(super) name: String,
    /// Its refractive index at the sodium D line.
    pub(super) n: f64,
}

/// The built-in materials whose index is on the axis, by rising index. A custom material is not
/// among them: the chart draws no tick for it. The list is constant and built once.
pub(super) fn built_in_materials() -> &'static [BuiltIn] {
    static BUILT_IN: LazyLock<Vec<BuiltIn>> = LazyLock::new(list_built_ins);
    &BUILT_IN
}

fn list_built_ins() -> Vec<BuiltIn> {
    let mut materials: Vec<BuiltIn> = MaterialCatalogue::build(&[])
        .entries()
        .iter()
        .filter(|entry| entry.kind == MaterialKind::BuiltIn)
        .filter(|entry| (RI_MIN..=RI_MAX).contains(&entry.ri_d))
        .map(|entry| BuiltIn {
            name: entry.name.clone(),
            n: entry.ri_d,
        })
        .collect();
    materials.sort_by(|a, b| a.n.total_cmp(&b.n));
    materials
}

/// An index as a percentage of the axis (0 at [`RI_MIN`], 100 at [`RI_MAX`]).
pub(super) const fn x_percent(n: f64) -> f64 {
    ((n - RI_MIN) / (RI_MAX - RI_MIN) * 100.0).clamp(0.0, 100.0)
}

/// A figure in percent as a height from the top of the plot (0 at the top, 100 at the bottom).
pub(super) const fn y_percent(figure_pct: f64) -> f64 {
    100.0 - figure_pct.clamp(0.0, 100.0)
}

/// The refractive index as the chart prints it: three decimals with the trailing zeros dropped
/// (`1.654`, `1.79`, `2`).
pub(super) fn ri_text(n: f64) -> String {
    let text = format!("{n:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// One chart line as SVG path data in the 0..100 viewbox: the figure of each grid row over the
/// index. Empty for fewer than two rows.
pub(super) fn line_commands(rows: &[RiGridRow], figure: impl Fn(&RiGridRow) -> f32) -> String {
    if rows.len() < 2 {
        return String::new();
    }
    let mut out = String::new();
    for (index, row) in rows.iter().enumerate() {
        let command = if index == 0 { 'M' } else { 'L' };
        if index > 0 {
            out.push(' ');
        }
        let _ = write!(
            out,
            "{command} {:.2} {:.2}",
            x_percent(row.n),
            y_percent(f64::from(figure(row)))
        );
    }
    out
}

/// The traced row nearest to `n`, the design's own row included; the own row wins a tie.
pub(super) fn nearest_row(range: &RiRange, n: f64) -> &RiGridRow {
    range.rows.iter().fold(&range.own, |best, row| {
        if (row.n - n).abs() < (best.n - n).abs() {
            row
        } else {
            best
        }
    })
}

/// The width of a tick label while the drawn one is not known, in pixels.
pub(super) fn estimated_label_px(name: &str) -> f64 {
    count_f64(name.chars().count()) * LABEL_CHAR_PX
}

/// Stores the drawn width of name `index` in `widths`, one entry for each of the `names` (a list
/// of another length starts anew).
///
/// `true` when every width is there and this one is new or has changed. An index outside the
/// list stores nothing.
pub(super) fn note_width(
    widths: &mut Vec<Option<f64>>,
    names: usize,
    index: i32,
    width: f64,
) -> bool {
    if widths.len() != names {
        widths.clear();
        widths.resize(names, None);
    }
    let Some(slot) = usize::try_from(index)
        .ok()
        .and_then(|index| widths.get_mut(index))
    else {
        return false;
    };
    if slot.is_some_and(|old| old.to_bits() == width.to_bits()) {
        return false;
    }
    *slot = Some(width);
    widths.iter().all(Option::is_some)
}

/// The label row of each tick, or `None` for a name folded into the chips.
///
/// `ticks` are `(x in pixels, text width in pixels)` by rising x, `strip_px` the width of the
/// strip the names stand in, `rows` the number of label rows under the plot. A name starts where
/// the plot draws it: right of its tick, but pulled left so that it ends inside the strip (the
/// `x` of the name in `ri_chart_plot.slint`, the partner of this function). It goes to the first
/// row where it clears the previous name by [`LABEL_GAP_PX`] and starts at least
/// [`MIN_LABEL_START_GAP_PX`] after it; when no row has room it is folded.
pub(super) fn label_rows(
    ticks: &[(f64, f64)],
    strip_px: f64,
    rows: usize,
) -> Vec<Option<usize>> {
    // Per row: where the last label starts and where it ends.
    let mut last: Vec<Option<(f64, f64)>> = vec![None; rows];
    ticks
        .iter()
        .map(|&(x, width)| {
            let start = (x + LABEL_INDENT_PX).min(strip_px - width);
            let end = start + width;
            let row = last.iter().position(|slot| {
                slot.is_none_or(|(prev_start, prev_end)| {
                    start >= prev_end + LABEL_GAP_PX && start >= prev_start + MIN_LABEL_START_GAP_PX
                })
            })?;
            last[row] = Some((start, end));
            Some(row)
        })
        .collect()
}

/// The width of a chip with `text`, in pixels (an estimate: the layout wraps by it).
pub(super) fn chip_width_px(text: &str) -> f64 {
    count_f64(text.chars().count()).mul_add(CHIP_CHAR_PX, CHIP_PAD_PX)
}

/// A small count as a float (character counts are far below 2^52).
const fn count_f64(count: usize) -> f64 {
    count as f64
}

/// Wraps items of the given widths into rows of at most `available_px` (every row holds at
/// least one item). Returns each row's item indices.
pub(super) fn wrap_rows(widths: &[f64], available_px: f64) -> Vec<Vec<usize>> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut used = 0.0;
    for (index, &width) in widths.iter().enumerate() {
        let fits = used > 0.0 && used + CHIP_SPACING_PX + width <= available_px;
        if fits && let Some(row) = rows.last_mut() {
            row.push(index);
            used += CHIP_SPACING_PX + width;
        } else {
            rows.push(vec![index]);
            used = width;
        }
    }
    rows
}

/// "A", "A and B", "A, B and C"; with more than `cap` names the first `cap - 1` and "and N more".
pub(super) fn join_names(names: &[String], cap: usize) -> String {
    let cap = cap.max(2);
    if names.len() > cap {
        let shown = &names[..cap - 1];
        return format!(
            "{} and {} more",
            shown.join(", "),
            names.len() - shown.len()
        );
    }
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::ri_range::{
        GRID_FIRST_N, GRID_LAST_N, GRID_STEPS, THRESHOLD_VERSION,
    };

    /// A trace with the own index `own` and grid rows at `rows`, without bounds.
    fn traced(own: f64, rows: &[f64]) -> RiRange {
        RiRange {
            n0: own,
            own: row(own, 0.0),
            rows: rows.iter().map(|&n| row(n, 0.0)).collect(),
            n_low: None,
            n_high: None,
            threshold_version: THRESHOLD_VERSION,
        }
    }

    fn row(n: f64, windowing_tilt: f32) -> RiGridRow {
        RiGridRow {
            n,
            windowing_table_up: 1.0,
            windowing_tilt,
            brilliance_tilt: 50.0,
            extinction_tilt: 10.0,
        }
    }

    #[test]
    fn every_grid_index_has_its_own_place_on_the_axis() {
        let last = f64::from(GRID_STEPS - 1);
        let places: Vec<f64> = (0..GRID_STEPS)
            .map(|i| x_percent((GRID_LAST_N - GRID_FIRST_N).mul_add(f64::from(i) / last, GRID_FIRST_N)))
            .collect();
        assert!(places[0].abs() < 1e-9);
        assert!((places[places.len() - 1] - 100.0).abs() < 1e-9);
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{places:?}");
        assert!((x_percent(2.05) - 50.0).abs() < 1e-9);
        // Off the axis clamps.
        assert!(x_percent(1.0).abs() < 1e-9 && (x_percent(3.0) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn names_use_as_many_rows_as_the_plot_has() {
        let crowded: Vec<(f64, f64)> = (0..5).map(|i| (f64::from(i) * 10.0, 40.0)).collect();
        for (rows, expected) in [
            (4, [Some(0), Some(1), Some(2), Some(3), None]),
            (2, [Some(0), Some(1), None, None, None]),
            (1, [Some(0), None, None, None, None]),
            (0, [None; 5]),
        ] {
            assert_eq!(label_rows(&crowded, 2000.0, rows), expected, "{rows} rows");
        }
        assert_eq!(label_rows(&[], 2000.0, 4), [] as [Option<usize>; 0]);
    }

    #[test]
    fn a_figure_is_a_height_from_the_top() {
        assert!((y_percent(0.0) - 100.0).abs() < 1e-9);
        assert!((y_percent(15.0) - 85.0).abs() < 1e-9);
        assert!(y_percent(140.0).abs() < 1e-9);
    }

    #[test]
    fn an_index_prints_without_trailing_zeros() {
        assert_eq!(ri_text(1.654), "1.654");
        assert_eq!(ri_text(1.79), "1.79");
        assert_eq!(ri_text(2.0), "2");
        assert_eq!(ri_text(1.768), "1.768");
    }

    #[test]
    fn a_line_has_a_point_per_row_on_one_percent_scale() {
        let rows = [row(1.40, 60.0), row(2.05, 10.0), row(2.70, 0.0)];
        let commands = line_commands(&rows, |row| row.windowing_tilt);
        assert_eq!(commands, "M 0.00 40.00 L 50.00 90.00 L 100.00 100.00");
        assert_eq!(line_commands(&rows[..1], |row| row.windowing_tilt), "");
    }

    #[test]
    fn the_nearest_row_is_found() {
        let grid: &[f64] = &[1.40, 1.63, 1.70];
        let cases: [(f64, &[f64], f64, f64); 4] = [
            (1.768, grid, 1.64, 1.63),
            (1.768, grid, 1.77, 1.768),
            (1.5, &[1.75], 1.625, 1.5),
            (1.768, &[], 1.5, 1.768),
        ];
        for (own, rows, n, found) in cases {
            let range = traced(own, rows);
            assert!((nearest_row(&range, n).n - found).abs() < 1e-9, "{own} {n}");
        }
    }

    #[test]
    fn the_built_in_materials_are_listed_once() {
        assert!(std::ptr::eq(built_in_materials(), built_in_materials()));
    }

    #[test]
    fn the_built_ins_are_sorted_named_and_inside_the_axis() {
        let materials = built_in_materials();
        assert!(materials.len() > 20, "the table has dozens of species");
        assert!(materials.windows(2).all(|pair| pair[0].n <= pair[1].n));
        assert!(
            materials
                .iter()
                .all(|material| (RI_MIN..=RI_MAX).contains(&material.n))
        );
        let sapphire = materials
            .iter()
            .find(|material| material.name == "Sapphire")
            .expect("sapphire");
        assert!((sapphire.n - 1.768).abs() < 0.01);
    }

    #[test]
    fn labels_use_the_first_free_row_and_fold_when_every_row_is_taken() {
        // Five eight-character names (40 px wide) 10 px apart: the first ends at 43 px, so the
        // fifth, starting at 43 px, needs 49 px in row 0 and is behind every row: it is folded.
        let crowded: Vec<(f64, f64)> = (0..5).map(|i| (f64::from(i) * 10.0, 40.0)).collect();
        assert_eq!(
            label_rows(&crowded, 2000.0, 4),
            vec![Some(0), Some(1), Some(2), Some(3), None]
        );
        // Far apart, they all share the first row.
        let spread: Vec<(f64, f64)> = (0..4).map(|i| (f64::from(i) * 200.0, 30.0)).collect();
        assert_eq!(label_rows(&spread, 2000.0, 4), vec![Some(0); 4]);
    }

    #[test]
    fn a_short_name_still_starts_24_px_after_the_one_before_it() {
        // "Jet" is 15 px wide: at 21 px its label would clear the name before it by 6 px, but
        // the 24 px start gap sends it to the second row.
        let ticks = [(0.0, 15.0), (21.0, 15.0)];
        assert_eq!(label_rows(&ticks, 2000.0, 4), vec![Some(0), Some(1)]);
        let ticks = [(0.0, 15.0), (30.0, 15.0)];
        assert_eq!(label_rows(&ticks, 2000.0, 4), vec![Some(0), Some(0)]);
    }

    #[test]
    fn a_name_at_the_right_edge_does_not_cover_the_one_before_it() {
        // The second name is pulled left to 200 px, over the first one, which ends at 283 px.
        let pulled = [(240.0, 40.0), (290.0, 100.0)];
        assert_eq!(label_rows(&pulled, 300.0, 4), vec![Some(0), Some(1)]);
        let inside = [(100.0, 40.0), (150.0, 40.0)];
        assert_eq!(label_rows(&inside, 300.0, 4), vec![Some(0), Some(0)]);
        assert_eq!(label_rows(&[(290.0, 400.0)], 300.0, 4), vec![Some(0)]);
    }

    #[test]
    fn the_names_are_placed_again_when_every_width_is_known() {
        let mut widths = Vec::new();
        for (index, width, complete) in [
            (0, 30.0, false),
            (2, 20.0, false),
            (1, 25.0, true),
            (1, 25.0, false),
            (1, 26.0, true),
            (-1, 5.0, false),
            (3, 5.0, false),
        ] {
            assert_eq!(
                note_width(&mut widths, 3, index, width),
                complete,
                "{index} {width}"
            );
        }
        assert_eq!(widths, [Some(30.0), Some(26.0), Some(20.0)]);
        assert!(!note_width(&mut widths, 2, 0, 30.0));
        assert_eq!(widths, [Some(30.0), None]);
    }

    #[test]
    fn chips_wrap_to_the_available_width() {
        let widths = [100.0, 100.0, 100.0, 100.0];
        // Two per row: 100 + 6 + 100 = 206 <= 210.
        assert_eq!(wrap_rows(&widths, 210.0), vec![vec![0, 1], vec![2, 3]]);
        // A chip wider than the row still gets a row.
        assert_eq!(wrap_rows(&[300.0], 100.0), vec![vec![0]]);
        assert_eq!(wrap_rows(&[], 100.0), [] as [Vec<usize>; 0]);
    }

    #[test]
    fn names_join_in_plain_words() {
        let names = |list: &[&str]| list.iter().map(|&name| name.to_owned()).collect::<Vec<_>>();
        assert_eq!(join_names(&[], 6), "");
        assert_eq!(join_names(&names(&["Quartz"]), 6), "Quartz");
        assert_eq!(
            join_names(&names(&["Quartz", "Topaz"]), 6),
            "Quartz and Topaz"
        );
        assert_eq!(
            join_names(&names(&["Quartz", "Aquamarine", "Tourmaline"]), 6),
            "Quartz, Aquamarine and Tourmaline"
        );
        let seven = names(&["A", "B", "C", "D", "E", "F", "G"]);
        assert_eq!(join_names(&seven, 6), "A, B, C, D, E and 2 more");
    }
}
