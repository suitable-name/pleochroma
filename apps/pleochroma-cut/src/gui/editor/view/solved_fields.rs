//! The solve-dependent fields of the editor panel, built apart from pushing them so that a
//! worker can build them and the window only assigns.

use super::{super::state::cutting_instructions_rows, solve_results::facet_count_from_solved};
use crate::AngleItem;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::view_model::solved_readout::SolvedReadout;

/// Every field one solve of a design decides; [`super::panel::push_solved_fields`] shows them.
#[derive(Debug)]
pub struct SolvedFields {
    /// The effective refractive index the verdicts were judged at.
    pub n_d: f64,
    /// The texts and verdicts of the Preform tab.
    pub readout: SolvedReadout,
    /// The number of facets of the finished stone.
    pub facet_count: i32,
    /// The rows of the cutting instructions.
    pub cutting_rows: Vec<AngleItem>,
}

impl SolvedFields {
    /// The fields of `design` from its masts, at the refractive index `n_d`. It measures the
    /// stone, so call it on a worker where one has the design.
    #[must_use]
    pub(in crate::gui::editor) fn of(design: &Design, solved: &[SolvedTier], n_d: f64) -> Self {
        #[cfg(feature = "ui-harness")]
        crate::harness_support::note_stone_measured();
        #[cfg(test)]
        BUILT.set(BUILT.get() + 1);
        Self {
            n_d,
            readout: SolvedReadout::of(design, solved, n_d),
            facet_count: i32::try_from(facet_count_from_solved(design, solved))
                .unwrap_or(i32::MAX),
            cutting_rows: cutting_instructions_rows(design, solved),
        }
    }

    /// These fields with the cutting instructions of `design` made anew: what is measured is
    /// kept, and the rows, which hold the tiers' notes, are text and build no solid.
    #[must_use]
    pub fn with_rows_of(&self, design: &Design, solved: &[SolvedTier]) -> Self {
        Self {
            n_d: self.n_d,
            readout: self.readout.clone(),
            facet_count: self.facet_count,
            cutting_rows: cutting_instructions_rows(design, solved),
        }
    }
}

#[cfg(test)]
std::thread_local! {
    /// How often this thread measured the fields.
    static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How often this thread has measured the fields of a design.
#[cfg(test)]
pub(super) fn built_here() -> usize {
    BUILT.get()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use crate::{
        EditorModel,
        gui::editor::{
            auto_solve::{file_solved_fields, reset_for_new_design, solved_fields_of},
            callbacks::test_window::{TestWindow, round_brilliant},
            view::{panel::push_solved_fields, proportions_texts_from_solved},
        },
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle as _, Model as _};

    fn verdict_levels(model: &EditorModel<'_>) -> [(i32, String); 5] {
        [
            (
                model.get_proportion_verdict_table_level(),
                model.get_proportion_verdict_table_reason().to_string(),
            ),
            (
                model.get_proportion_verdict_crown_angle_level(),
                model.get_proportion_verdict_crown_angle_reason().to_string(),
            ),
            (
                model.get_proportion_verdict_pavilion_angle_level(),
                model.get_proportion_verdict_pavilion_angle_reason().to_string(),
            ),
            (
                model.get_proportion_verdict_total_depth_level(),
                model.get_proportion_verdict_total_depth_reason().to_string(),
            ),
            (
                model.get_proportion_verdict_girdle_level(),
                model.get_proportion_verdict_girdle_reason().to_string(),
            ),
        ]
    }

    /// The panel assigns what it is handed and works nothing out; the handed values are the
    /// ones of the single functions.
    #[test]
    fn the_panel_shows_the_fields_it_is_given() {
        on_ui_thread(|| {
            let mut design = round_brilliant();
            design.girdle_diameter_mm = Some(6.5);
            let solved = design.solve().expect("it solves");
            let mut fields = SolvedFields::of(&design, &solved, 1.54);
            assert_eq!(
                fields.readout.proportions,
                proportions_texts_from_solved(&design, &solved)
            );
            assert_eq!(
                fields.facet_count,
                i32::try_from(facet_count_from_solved(&design, &solved)).expect("few facets")
            );
            assert_eq!(fields.cutting_rows.len(), 8);

            let w = TestWindow::on(design.clone());
            let model = w.ui.global::<EditorModel>();
            push_solved_fields(&w.ui, &design, &solved, &fields);
            let expected = fields.readout.verdicts.as_ref().expect("the stone closes");
            assert_eq!(
                verdict_levels(&model)[0],
                (
                    expected.table_pct.level,
                    expected.table_pct.reason.clone()
                )
            );
            assert_eq!(
                verdict_levels(&model)[4],
                (
                    expected.girdle_pct.level,
                    expected.girdle_pct.reason.clone()
                )
            );

            fields.facet_count = 777;
            fields.readout.proportions.0 = "given".to_owned();
            fields.cutting_rows.truncate(1);
            fields.readout.verdicts = None;
            push_solved_fields(&w.ui, &design, &solved, &fields);
            assert_eq!(model.get_facet_count(), 777);
            assert_eq!(model.get_proportions_table_pct(), "given");
            assert_eq!(model.get_cutting_rows().row_count(), 1);
            assert_eq!(
                verdict_levels(&model),
                [(); 5].map(|()| (-1, String::new()))
            );
        });
    }

    /// Only the generation the fields were filed under gets them, until the design is
    /// replaced.
    #[test]
    fn a_frame_reuses_only_the_fields_of_its_solve() {
        on_ui_thread(|| {
            let design = round_brilliant();
            let solved = design.solve().expect("it solves");
            let held = Arc::new(SolvedFields::of(&design, &solved, 1.54));

            let w = TestWindow::on(design);
            file_solved_fields(5, Arc::clone(&held));
            assert!(solved_fields_of(5).is_some_and(|got| Arc::ptr_eq(&got, &held)));
            assert!(solved_fields_of(6).is_none());
            reset_for_new_design(&w.ui, 0);
            assert!(solved_fields_of(5).is_none());
        });
    }
}
