//! The marks the tier table shows on its rows, and the one push of those rows.
//!
//! Two things on a row are not part of a solve: whether it is ticked
//! (`EditorState::multi_selected`) and, while an Optimize result waits, the proposed angle
//! beside it (`EditorState::pending_optimize`). Every push of the rows goes through
//! [`push_marked_rows`], which writes both from the state of that moment.

use super::state::{EditorState, apply_multi_selection, push_multi_selected_count, push_tiers};
use crate::{EditorModel, EditorTierItem, MainWindow, gui::editor::auto_solve};
use pleochroma_cut_core::OptimizeOutcome;
use pleochroma_editor::view_model::row_format::format_angle_cell;
use slint::{ComponentHandle, Model, SharedString};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    sync::PoisonError,
};

/// What the tier table shows on its rows beside the numbers of a solve.
#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::gui::editor) struct RowMarks {
    /// The ticked rows, by tier index.
    selected: BTreeSet<usize>,
    /// The proposed angle of a waiting Optimize result, by the row's place in the list.
    proposed: BTreeMap<usize, SharedString>,
}

impl RowMarks {
    /// The marks of `state`: its ticks, and the proposed angles of the pending Optimize
    /// result while that describes the open design.
    #[must_use]
    pub(in crate::gui::editor) fn of(state: &EditorState) -> Self {
        let now = state.current_design_id();
        let pending = state
            .pending_optimize
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let outcome = pending
            .as_ref()
            .filter(|(_, basis)| basis.describes(&now))
            .map(|(outcome, _)| outcome);
        let marks = Self {
            selected: state.multi_selected.clone(),
            proposed: BTreeMap::new(),
        }
        .with_proposal(outcome);
        drop(pending);
        marks
    }

    /// The marks of the registered editor state; what the table shows now while there is no
    /// state or a callback holds it.
    #[must_use]
    pub(in crate::gui::editor) fn live(ui: &MainWindow) -> Self {
        let rows: Vec<EditorTierItem> = ui.global::<EditorModel>().get_tiers().iter().collect();
        live_or_shown(auto_solve::editor_state().as_deref(), &rows)
    }

    /// The same ticks with the proposed angles of `outcome`; none when it is `None`.
    #[must_use]
    pub(in crate::gui::editor) fn with_proposal(
        mut self,
        outcome: Option<&OptimizeOutcome>,
    ) -> Self {
        self.proposed = outcome
            .into_iter()
            .flat_map(|outcome| &outcome.changes)
            // Always the magnitude: the table shows positive angles and the block column
            // names the side.
            .map(|change| {
                (
                    change.index,
                    format_angle_cell(change.to_deg.abs()).into(),
                )
            })
            .collect();
        self
    }

    /// The marks `rows` carry now.
    fn shown(rows: &[EditorTierItem]) -> Self {
        Self {
            selected: rows
                .iter()
                .filter(|row| row.multi_selected)
                .filter_map(|row| usize::try_from(row.index).ok())
                .collect(),
            proposed: rows
                .iter()
                .enumerate()
                .filter(|(_, row)| !row.proposed_angle.is_empty())
                .map(|(place, row)| (place, row.proposed_angle.clone()))
                .collect(),
        }
    }

    /// Writes the tick and the proposed angle of every row, also where there is none.
    fn apply(&self, rows: &mut [EditorTierItem]) {
        apply_multi_selection(rows, &self.selected);
        for (place, row) in rows.iter_mut().enumerate() {
            row.proposed_angle = self.proposed.get(&place).cloned().unwrap_or_default();
        }
    }
}

/// The marks of `state` when it can be read, else the ones of the `shown` rows.
fn live_or_shown(state: Option<&RefCell<EditorState>>, shown: &[EditorTierItem]) -> RowMarks {
    state
        .and_then(|cell| cell.try_borrow().ok())
        .map_or_else(|| RowMarks::shown(shown), |state| RowMarks::of(&state))
}

/// Marks `rows` with `marks` and pushes them into the tier table, with the count of the ticks.
pub(in crate::gui::editor) fn push_marked_rows(
    ui: &MainWindow,
    marks: &RowMarks,
    mut rows: Vec<EditorTierItem>,
) {
    marks.apply(&mut rows);
    push_tiers(ui, rows);
    push_multi_selected_count(ui, marks.selected.len());
}

/// [`push_marked_rows`] for the rows the table shows now, where only a mark changed.
pub(in crate::gui::editor) fn refresh_row_marks(ui: &MainWindow, marks: &RowMarks) {
    let rows = ui.global::<EditorModel>().get_tiers().iter().collect();
    push_marked_rows(ui, marks, rows);
}

#[cfg(test)]
mod tests {
    use super::super::solved_panel::{PanelLook, SolvedPanel, ToolCheck, push_solved_panel};
    use super::*;
    use std::sync::Arc;
    use pleochroma_cut_core::{
        AngleChange, ConstraintTier, Design, Edit, ObjectiveComponents, PreformSpec, ScheduleMeta,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::ResultBasis;
    use std::rc::Rc;

    fn outcome(changes: Vec<AngleChange>) -> OptimizeOutcome {
        let figures = ObjectiveComponents {
            windowing_pct: 10.0,
            extinction_pct: 10.0,
            tilt_brilliance_pct: 80.0,
        };
        OptimizeOutcome {
            provenance: None,
            before: figures,
            before_score: 10.0,
            before_yield_loss_pct: 5.0,
            after: figures,
            after_score: 9.0,
            after_yield_loss_pct: 5.0,
            evaluations: 30,
            changes,
            cancelled: false,
            polish_evaluations: 0,
            polish_improvement: 0.0,
        }
    }

    fn marked_state() -> EditorState {
        let mut state = EditorState::fresh();
        state.multi_selected = BTreeSet::from([0, 2]);
        let waiting = outcome(vec![AngleChange {
            index: 1,
            from_deg: -40.3,
            to_deg: -41.234,
        }]);
        *state
            .pending_optimize
            .lock()
            .unwrap_or_else(PoisonError::into_inner) =
            Some((waiting, ResultBasis::of(&state.session)));
        state
    }

    fn rows(count: i32) -> Vec<EditorTierItem> {
        (0..count)
            .map(|index| EditorTierItem {
                index,
                ..Default::default()
            })
            .collect()
    }

    fn ticks(table: &[EditorTierItem]) -> Vec<bool> {
        table.iter().map(|row| row.multi_selected).collect()
    }

    fn texts(table: &[EditorTierItem]) -> Vec<String> {
        table
            .iter()
            .map(|row| row.proposed_angle.to_string())
            .collect()
    }

    fn shown_by(marks: &RowMarks) -> (Vec<bool>, Vec<String>) {
        let mut table = rows(3);
        marks.apply(&mut table);
        (ticks(&table), texts(&table))
    }

    fn on_screen(ui: &MainWindow) -> (Vec<EditorTierItem>, i32) {
        let model = ui.global::<EditorModel>();
        (
            model.get_tiers().iter().collect(),
            model.get_multi_selected_count(),
        )
    }

    #[test]
    fn marks_come_from_the_state_and_an_empty_one_clears_a_row() {
        let mut state = marked_state();
        let mut table = rows(3);
        table[1].multi_selected = true;
        table[0].proposed_angle = "9.99".into();

        RowMarks::of(&state).apply(&mut table);
        assert_eq!(ticks(&table), [true, false, true]);
        assert_eq!(texts(&table), ["", "41.23", ""]);

        state
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(5.0),
            })
            .expect("the width is set");
        // The placeholder has no tiers, so the edit dropped the ticks: they are set again.
        state.multi_selected = BTreeSet::from([0, 2]);
        RowMarks::of(&state).apply(&mut table);
        assert_eq!(ticks(&table), [true, false, true]);
        assert_eq!(texts(&table), ["", "", ""]);

        *state
            .pending_optimize
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        state.multi_selected.clear();
        RowMarks::of(&state).apply(&mut table);
        assert_eq!(ticks(&table), [false, false, false]);
        assert_eq!(texts(&table), ["", "", ""]);
    }

    #[test]
    fn a_held_state_keeps_the_marks_on_the_table() {
        let cell = RefCell::new(marked_state());
        let mut shown = rows(3);
        shown[1].multi_selected = true;
        shown[2].proposed_angle = "12.00".into();

        let free = live_or_shown(Some(&cell), &shown);
        assert_eq!(free, RowMarks::of(&cell.borrow()));
        assert_eq!(
            shown_by(&free),
            (
                vec![true, false, true],
                vec![String::new(), "41.23".to_owned(), String::new()]
            )
        );

        let kept = (
            vec![false, true, false],
            vec![String::new(), String::new(), "12.00".to_owned()],
        );
        let held = cell.borrow_mut();
        let while_held = live_or_shown(Some(&cell), &shown);
        drop(held);
        assert_eq!(while_held, RowMarks::shown(&shown));
        assert_eq!(shown_by(&while_held), kept);
        let without = live_or_shown(None, &shown);
        assert_eq!(without, RowMarks::shown(&shown));
        assert_eq!(shown_by(&without), kept);
    }

    #[test]
    fn marks_read_from_the_shown_rows_are_the_marks_that_were_applied() {
        let marks = RowMarks::of(&marked_state());
        let mut table = rows(4);
        marks.apply(&mut table);
        assert_eq!(RowMarks::shown(&table), marks);

        RowMarks::default().apply(&mut table);
        assert_eq!(RowMarks::shown(&table), RowMarks::default());

        let mut table = rows(4);
        table[3].index = 7;
        table[3].multi_selected = true;
        table[3].proposed_angle = "30.00".into();
        let read = RowMarks::shown(&table);
        let mut again = table.clone();
        again[3].multi_selected = false;
        again[3].proposed_angle = "".into();
        read.apply(&mut again);
        assert_eq!(again, table);
    }

    #[test]
    fn a_proposed_pavilion_angle_reads_as_a_positive_number() {
        let mut tiers = rows(2);
        let changes = [
            AngleChange {
                index: 1,
                from_deg: -40.3,
                to_deg: -41.234,
            },
            AngleChange {
                index: 7,
                from_deg: 10.0,
                to_deg: 11.0,
            },
        ];
        RowMarks::default()
            .with_proposal(Some(&outcome(changes.to_vec())))
            .apply(&mut tiers);
        assert_eq!(tiers[1].proposed_angle.as_str(), "41.23");
        assert_eq!(
            tiers[0].proposed_angle.as_str(),
            "",
            "a row no change names stays without one"
        );
    }

    #[test]
    fn a_proposed_crown_angle_is_unchanged_by_the_magnitude_rule() {
        let mut tiers = rows(1);
        let changes = [AngleChange {
            index: 0,
            from_deg: 34.0,
            to_deg: 34.5,
        }];
        RowMarks::default()
            .with_proposal(Some(&outcome(changes.to_vec())))
            .apply(&mut tiers);
        assert_eq!(tiers[0].proposed_angle.as_str(), "34.50");
    }

    #[test]
    fn a_new_outcome_replaces_the_proposed_angles_and_keeps_the_ticks() {
        let mut shown = rows(3);
        shown[0].multi_selected = true;
        shown[2].proposed_angle = "12.00".into();
        let base = RowMarks::shown(&shown);

        let replaced = base
            .clone()
            .with_proposal(Some(&outcome(vec![AngleChange {
                index: 1,
                from_deg: 40.0,
                to_deg: 41.5,
            }])));
        assert_eq!(
            shown_by(&replaced),
            (
                vec![true, false, false],
                vec![String::new(), "41.50".to_owned(), String::new()]
            )
        );
        assert_eq!(
            shown_by(&base.with_proposal(None)),
            (vec![true, false, false], vec![String::new(); 3])
        );
    }

    #[test]
    fn one_push_writes_the_rows_the_ticks_and_the_count() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let mut table = rows(4);
            for (place, row) in table.iter_mut().enumerate() {
                row.name = format!("T{place}").into();
            }
            push_marked_rows(&ui, &RowMarks::of(&marked_state()), table);
            let (shown, count) = on_screen(&ui);
            assert_eq!(shown.len(), 4);
            assert_eq!(ticks(&shown), [true, false, true, false]);
            assert_eq!(texts(&shown), ["", "41.23", "", ""]);
            assert_eq!(count, 2);

            assert_eq!(RowMarks::live(&ui), RowMarks::of(&marked_state()));

            refresh_row_marks(&ui, &RowMarks::default());
            let (shown, count) = on_screen(&ui);
            let names: Vec<String> = shown.iter().map(|row| row.name.to_string()).collect();
            assert_eq!(names, ["T0", "T1", "T2", "T3"]);
            assert_eq!(ticks(&shown), [false; 4]);
            assert_eq!(texts(&shown), ["", "", "", ""]);
            assert_eq!(count, 0);
        });
    }

    #[test]
    fn a_landing_frame_and_its_late_findings_keep_the_proposed_angles() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let state = Rc::new(RefCell::new(marked_state()));
            auto_solve::stash_editor_state(&state);
            let design = Design::new(
                PreformSpec::block(2.0, 1.0, 2.0),
                ScheduleMeta::standard_round_brilliant(),
                ConstraintTier::standard_round_brilliant(),
            );
            let solved = design.solve().expect("the template solves");
            let marked = |ui: &MainWindow| {
                let (shown, count) = on_screen(ui);
                assert_eq!(shown.len(), design.tiers.len());
                let mut wanted_texts = vec![String::new(); shown.len()];
                wanted_texts[1] = "41.23".to_owned();
                assert_eq!(texts(&shown), wanted_texts);
                let wanted_ticks: Vec<bool> =
                    (0..shown.len()).map(|row| row == 0 || row == 2).collect();
                assert_eq!(ticks(&shown), wanted_ticks);
                assert_eq!(count, 2);
            };

            let look = PanelLook {
                custom: Arc::new(Vec::new()),
                custom_sg: Arc::new(Vec::new()),
            };
            let panel = SolvedPanel::of(&design, &solved, &look, ToolCheck::Now, &|| false)
                .expect("nothing stops it");
            push_solved_panel(&ui, &design, &solved, panel, 0);
            marked(&ui);

            refresh_row_marks(&ui, &RowMarks::default());
            super::super::push_late_findings(&ui, &design, &solved, &[], &[]);
            marked(&ui);

            let held = state.borrow_mut();
            refresh_row_marks(&ui, &RowMarks::default());
            super::super::push_late_findings(&ui, &design, &solved, &[], &[]);
            drop(held);
            let (shown, count) = on_screen(&ui);
            assert_eq!(ticks(&shown), vec![false; design.tiers.len()]);
            assert_eq!(texts(&shown), vec![String::new(); design.tiers.len()]);
            assert_eq!(count, 0);
        });
    }
}
