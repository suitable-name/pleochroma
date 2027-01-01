//! Yield/weight and proportion view-model text, the proportion verdicts, and the editor's
//! cut-order schedule rows.
//!
//! The logic lives in `pleochroma_editor::view_model::yield_report` (shared with the web app); this
//! file re-exports it and maps the plain cut-order rows to the Slint `AngleItem`.

use crate::AngleItem;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;

#[cfg(test)]
pub(in crate::gui::editor) use pleochroma_editor::view_model::yield_report::{
    girdle_and_ratio_texts, preform_mm_texts, proportion_verdicts, proportions_texts,
};
pub(in crate::gui::editor) use pleochroma_editor::view_model::yield_report::{
    design_label_text, preform_girdle_label, preform_size_label, preform_y_offset_mm_text,
    yield_report_texts, yield_report_texts_from_solved,
};

/// [`pleochroma_editor::view_model::yield_report::cutting_instructions_rows`], mapped
/// to the Slint `AngleItem`s the editor's schedule shows.
pub(in crate::gui::editor) fn cutting_instructions_rows(
    design: &Design,
    solved: &[SolvedTier],
) -> Vec<AngleItem> {
    pleochroma_editor::view_model::yield_report::cutting_instructions_rows(design, solved)
        .into_iter()
        .map(|row| AngleItem {
            order_idx: row.order_idx,
            side: row.side,
            // A design's own rows already carry the label the tier table shows.
            code: row.facet.clone().into(),
            facet: row.facet.into(),
            angle: row.angle.into(),
            index_val: row.index_val.into(),
            index_list: crate::gui::index_list::join(&row.index_texts),
            notes: row.notes.into(),
            table_row: i32::try_from(row.table_row).unwrap_or(-1),
            // The tool columns joined the way the cutting sheet's text prints them.
            second_line: row
                .second_line
                .map_or_else(String::new, |fields| fields.join("  "))
                .into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::cutting_instructions_rows;
    use crate::gui::index_list;
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
    use pleochroma_editor::view_model::yield_report as shared;

    /// The desktop's rows carry the list of the shared rows; a tier without an index has none.
    #[test]
    fn the_open_designs_rows_carry_the_list() {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let solved = design.solve().expect("every tier is pinned");
        let rows = cutting_instructions_rows(&design, &solved);
        let plain = shared::cutting_instructions_rows(&design, &solved);
        assert_eq!(rows.len(), 8);
        assert_eq!(plain.len(), rows.len());
        for (row, source) in rows.iter().zip(&plain) {
            assert_eq!(row.index_list, index_list::join(&source.index_texts));
            assert_eq!(row.index_val.as_str(), source.index_val);
        }
        let table = rows.iter().find(|row| row.code == "T").expect("the table row");
        assert_eq!(table.index_list.as_str(), "");
    }
}
