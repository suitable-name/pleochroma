//! What the results say about each stone's crystal orientation: the stone rows of the selected
//! result.
//!
//! A row shows the angle between the stone's Crystal Axis and its table normal, whether the stone
//! follows the plan's rule (a check mark), is off it ("15° off") or was overridden by the cutter
//! ("overridden (reason)"), and for a biaxial material the angle of the color direction to the
//! table. The orientation is the TRUE one, from the pose the stone really has (the cutter's
//! choice, the one Best Color stored, or the planner's), never the rule's target
//! (`stone_orientation_row`).
//!
//! The pure half builds the rows from plain data and is tested here; the window half reads the
//! session and pushes them into `RoughPlanModel.stone_rows`. The placement of a design comes
//! from the view state, which the scene thread fills (`ViewState::known_placement`); the window
//! never reads a design for a row.

use super::material;
use crate::{
    RoughPlanModel, RoughStoneRow,
    gui::{
        model_sync,
        rough_plan::{format::to_i32, host::Host},
    },
};
use pleochroma_editor::rough_planner::axis::{
    notes::{StoneKey, StoneNote},
    rows::{RowInputs, StoneRowData, decorate_cut_plan, rows_note, stone_rows},
};
use slint::{ComponentHandle, Model, ModelRc};
use std::rc::Rc;

/// Shows the cut plan texts: the selected result's with the lines about its stones, every other
/// result's as the formatter made it.
fn push_cut_plans(host: &Rc<Host>, rows: &[StoneRowData], note: &str) {
    let model = host.window.global::<RoughPlanModel>();
    let selected = usize::try_from(model.get_selected_result()).ok();
    let results = model.get_results();
    // Only the texts that differ from the window's are copied, and only after the session
    // borrow ended (no text of a result is cloned at a push).
    let changed: Vec<(usize, String)> = {
        let session = host.session.borrow();
        session
            .run
            .shown
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, formatted)| {
                let base = &formatted.cut_plan;
                let text = if Some(index) == selected {
                    std::borrow::Cow::Owned(decorate_cut_plan(base, rows, note))
                } else {
                    std::borrow::Cow::Borrowed(base.as_str())
                };
                let row = results.row_data(index)?;
                (row.cut_plan.as_str() != text).then(|| (index, text.into_owned()))
            })
            .collect()
    };
    for (index, text) in changed {
        if let Some(mut row) = results.row_data(index) {
            row.cut_plan = text.into();
            results.set_row_data(index, row);
        }
    }
}

/// The rows of the selected result, or none while no result is selected, the plan has no rough
/// orientation, or the material is not known yet.
fn compute(host: &Rc<Host>) -> (Vec<StoneRowData>, &'static str) {
    let no_rows = (Vec::new(), "");
    let model = host.window.global::<RoughPlanModel>();
    let Ok(result) = usize::try_from(model.get_selected_result()) else {
        return no_rows;
    };
    let name = host.session.borrow().run.shown.material_name.clone();
    let Some(material) = material::known_material(host, &name) else {
        return no_rows;
    };
    let session = host.session.borrow();
    let (Some(layout), Some(plan_model)) = (
        session.run.shown.layouts.get(result),
        session.run.shown.plan_model.as_ref(),
    ) else {
        return no_rows;
    };
    let Some(rough) = plan_model.orientation else {
        return no_rows;
    };
    let Ok(result_index) = u32::try_from(result) else {
        return no_rows;
    };
    let placement_of = |entry_id: i64| session.view.known_placement(entry_id);
    let rows = stone_rows(&RowInputs {
        layout,
        result: result_index,
        rough: &rough,
        material: &material,
        rules: &session.run.shown.plan_overrides,
        choices: &session.history.overrides,
        wizard: session.run.shown.color.poses(),
        titles: &session.run.shown.titles,
        placement_of: &placement_of,
        presets: &host.color_presets,
    });
    let note = rows_note(&rows);
    (rows, note)
}

/// Mirrors the stone rows of the selected result into the window.
pub(super) fn push(host: &Rc<Host>) {
    let (mut rows, note) = compute(host);
    push_cut_plans(host, &rows, note);
    let selected = host.window.global::<RoughPlanModel>().get_selected_result();
    // A Reason that is being typed stands in its row until it is applied.
    if let Ok(result) = u32::try_from(selected) {
        let session = host.session.borrow();
        for row in &mut rows {
            let Ok(stone) = u32::try_from(row.stone) else {
                continue;
            };
            let key = StoneKey { result, stone };
            let shown = session.texts.reasons.shown(key, &row.reason).to_owned();
            row.reason = shown;
        }
    }
    let notes: Vec<Option<StoneNote>> = {
        let session = host.session.borrow();
        let result = u32::try_from(selected).ok();
        rows.iter()
            .map(|row| {
                let (result, stone) = result.zip(u32::try_from(row.stone).ok())?;
                session
                    .axis
                    .stone_notes
                    .of(StoneKey { result, stone })
                    .cloned()
            })
            .collect()
    };
    let slint_rows: Vec<RoughStoneRow> = rows
        .into_iter()
        .zip(notes)
        .map(|(row, stone_note)| RoughStoneRow {
            note: stone_note
                .as_ref()
                .map_or_else(Default::default, |note| note.text.as_str().into()),
            note_level: stone_note.as_ref().map_or(0, |note| note.level),
            working: stone_note.as_ref().is_some_and(|note| note.working),
            stone: to_i32(row.stone),
            group: to_i32(row.group),
            title: row.title.into(),
            angle_text: row.angle_text.into(),
            status: row.status.into(),
            status_level: row.status_level,
            color_text: row.color_text.into(),
            locked: row.locked,
            reason: row.reason.into(),
            pose: i32::from(row.pose),
            can_pose: row.offers.pose,
            can_refit: row.offers.refit,
            can_free: row.offers.free,
        })
        .collect();
    model_sync::sync_rows(
        &ModelRc::from(Rc::clone(&host.stone_rows)),
        slint_rows,
        |row| row.stone,
        |_| {},
    );
    host.window
        .global::<RoughPlanModel>()
        .set_stone_rows_note(note.into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::model_sync::{RowSync, sync_rows};
    use slint::VecModel;

    fn row(stone: i32, reason: &str, locked: bool) -> RoughStoneRow {
        RoughStoneRow {
            stone,
            group: 0,
            title: format!("Stone {}", stone + 1).into(),
            angle_text: "Axis 20\u{b0} from the table normal".into(),
            status: String::new().into(),
            status_level: 0,
            color_text: String::new().into(),
            locked,
            reason: reason.into(),
            pose: 0,
            can_pose: true,
            can_refit: true,
            can_free: false,
            note: String::new().into(),
            note_level: 0,
            working: false,
        }
    }

    #[test]
    fn a_sync_keeps_the_model_and_leaves_unchanged_rows_alone() {
        let rows = Rc::new(VecModel::from(vec![row(0, "", false), row(1, "crack", false)]));
        let wanted = vec![row(0, "", false), row(1, "crack", true), row(2, "", false)];
        let answer = sync_rows(
            &ModelRc::from(Rc::clone(&rows)),
            wanted.clone(),
            |row| row.stone,
            |_| panic!("the model stays"),
        );
        assert_eq!(
            answer,
            RowSync { written: 1, inserted: 1, removed: 0, refilled: false },
        );
        assert_eq!(rows.row_count(), 3);
        for (index, want) in wanted.iter().enumerate() {
            assert_eq!(rows.row_data(index), Some(want.clone()));
        }
    }

    #[test]
    fn a_sync_shrinks_to_the_row_that_stays() {
        let rows = Rc::new(VecModel::from(vec![
            row(0, "", false),
            row(1, "", false),
            row(2, "", false),
        ]));
        let wanted = vec![row(2, "", false)];
        let answer = sync_rows(
            &ModelRc::from(Rc::clone(&rows)),
            wanted.clone(),
            |row| row.stone,
            |_| panic!("the model stays"),
        );
        assert_eq!(
            answer,
            RowSync { written: 0, inserted: 0, removed: 2, refilled: false },
        );
        assert_eq!(rows.row_count(), 1);
        assert_eq!(rows.row_data(0), wanted.into_iter().next());
    }

    /// The stone locked and listed first moves to the top; the other rows are not touched.
    #[test]
    fn the_planner_stone_rows_keep_a_typed_reason_while_the_results_refresh() {
        let rows = Rc::new(VecModel::from(vec![
            row(0, "", false),
            row(1, "crack", false),
            row(2, "", false),
        ]));
        let wanted = vec![row(2, "", true), row(0, "", false), row(1, "crack", false)];
        let answer = sync_rows(
            &ModelRc::from(Rc::clone(&rows)),
            wanted.clone(),
            |row| row.stone,
            |_| panic!("the model stays"),
        );
        assert_eq!(
            answer,
            RowSync { written: 0, inserted: 1, removed: 1, refilled: false },
        );
        assert_eq!(rows.row_count(), 3);
        for (index, want) in wanted.iter().enumerate() {
            assert_eq!(rows.row_data(index), Some(want.clone()));
        }
    }

    /// A change of one row and the number of rows it makes the sync write.
    struct RowChange {
        change: fn(&mut RoughStoneRow),
        written: usize,
    }

    #[test]
    fn a_row_that_differs_only_in_its_note_is_written() {
        let mut wanted = vec![row(0, "", false), row(1, "crack", false)];
        let rows = Rc::new(VecModel::from(wanted.clone()));
        let changes = [
            RowChange {
                change: |row| row.note = "Fitting the piece again...".into(),
                written: 1,
            },
            RowChange {
                change: |row| row.note_level = 3,
                written: 1,
            },
            RowChange {
                change: |row| row.working = true,
                written: 1,
            },
            RowChange {
                change: |row| row.pose = 2,
                written: 1,
            },
            RowChange {
                change: |_| {},
                written: 0,
            },
        ];
        for (step, RowChange { change, written }) in changes.into_iter().enumerate() {
            change(&mut wanted[1]);
            let answer = model_sync::sync_rows(
                &ModelRc::from(Rc::clone(&rows)),
                wanted.clone(),
                |row| row.stone,
                |_| panic!("replaced"),
            );
            assert_eq!(
                answer,
                RowSync { written, inserted: 0, removed: 0, refilled: false },
                "change {step}",
            );
            assert_eq!(rows.row_data(0), Some(wanted[0].clone()), "change {step}");
            assert_eq!(rows.row_data(1), Some(wanted[1].clone()), "change {step}");
        }
    }
}
