//! A change of the model that is an undo step of its own.

use super::ModelHistory;
use pleochroma_cut_core::rough_plan::RoughModel;

impl ModelHistory {
    /// Changes the model through `edit` as one undo step. A live edit that is not committed yet
    /// becomes a step of its own first.
    pub fn edit_model<R>(&mut self, edit: impl FnOnce(&mut RoughModel) -> R) -> R {
        self.commit();
        let answer = edit(&mut self.model);
        self.commit();
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::rough_plan::{RoughBase, RoughCut};

    fn block(x: f64) -> RoughModel {
        RoughModel::new(
            RoughBase::Block {
                x_mm: x,
                y_mm: 8.0,
                z_mm: 6.0,
            },
            Vec::new(),
        )
    }

    fn edit(history: &mut ModelHistory, x: f64) {
        history.model = block(x);
        history.commit();
    }

    fn face(depth_mm: f64) -> RoughCut {
        RoughCut::Face {
            normal: [0.0, 1.0, 0.0],
            depth_mm,
        }
    }

    #[test]
    fn a_live_edit_before_a_model_change_is_a_step_of_its_own() {
        let mut history = ModelHistory::default();
        edit(&mut history, 10.0);
        history.model.cuts.push(face(1.0));
        history.commit();
        // A live edit that is not committed yet.
        history.model.cuts[0] = face(2.0);

        let count = history.edit_model(|model| {
            model.cuts.push(face(3.0));
            model.cuts.len()
        });
        assert_eq!(count, 2);
        assert!(history.undo_step());
        assert_eq!(history.model.cuts, [face(2.0)]);
        assert!(history.undo_step());
        assert_eq!(history.model.cuts, [face(1.0)]);

        // Without a pending edit a change is exactly one step.
        history.edit_model(|model| model.cuts.push(face(3.0)));
        assert!(history.undo_step());
        assert_eq!(history.model.cuts, [face(1.0)]);

        // A change that changes nothing is no step and keeps what can be redone.
        let can_redo = history.can_redo();
        let steps = history.undo.len();
        history.edit_model(|_| ());
        assert_eq!(history.undo.len(), steps);
        assert_eq!(history.can_redo(), can_redo);
    }
}
