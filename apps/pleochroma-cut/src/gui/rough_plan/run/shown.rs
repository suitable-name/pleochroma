//! Everything that is true of one result list, kept as one value.

use super::{ResultsSource, results::ListData, state::PoseSnapshot};
use crate::gui::{
    rough_colour::store::PoseChoices,
    rough_plan::{
        axis::PoseSignature,
        format::ResultRow,
        plan_color::PlanColor,
        saved::{convert::CandidateSource, dto::DesignShape, staleness::DesignStatus},
    },
};
use pleochroma_cut_core::rough_plan::{
    PlanSettings, RoughLayout, RoughModel, orientation::PlanSettingsOverrides,
    shape::hull::SourceFrame,
};
use pleochroma_editor::rough_planner::history::{LayoutEdits, ModelHistory};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Everything that is true of one result list.
#[derive(Clone, Default)]
pub(in crate::gui::rough_plan) struct ShownPlan {
    /// The shown top list, in rank order (the index is the result row index).
    pub layouts: Vec<RoughLayout>,
    /// The model the shown layouts were planned for.
    pub plan_model: Option<RoughModel>,
    /// The file-to-rough transform of an imported scan or mesh.
    pub source_frame: Option<SourceFrame>,
    /// The settings the shown layouts were planned with.
    pub plan_settings: Option<PlanSettings>,
    /// The material of the plan (for saving and labels).
    pub material_name: String,
    /// The weighed carat of the plan, if one was entered.
    pub weighed_ct: Option<f64>,
    /// Where the plan's candidate designs came from.
    pub candidate_source: CandidateSource,
    /// The design titles of every entry id in `layouts`.
    pub titles: BTreeMap<i64, String>,
    /// Staleness by design; empty for a fresh plan.
    pub statuses: BTreeMap<i64, DesignStatus>,
    /// The shape each design had when the shown layouts were planned (a loaded plan: what
    /// its file stored), by the entry id the layouts use. A save writes these shapes
    /// rather than measuring the designs again, so the file describes the stones as
    /// planned.
    pub shapes: BTreeMap<i64, DesignShape>,
    /// Where the shown results came from.
    pub source: ResultsSource,
    /// The Crystal Axis rules the shown results were planned with (the plan's rule and the
    /// rules of its designs; no stone choices, those belong to the session). A save stores
    /// these, not the rules edited since, and the window warns when the two differ.
    pub plan_overrides: PlanSettingsOverrides,
    /// What each result is when it is not one of the plan's own layouts (for example
    /// "Best Yield"): one text per result, empty for the plan's own.
    pub labels: Vec<String>,
    /// The layouts as the plan (or the saved plan) made them: what the layouts the cutter
    /// changed are laid over.
    pub base: Vec<RoughLayout>,
    /// What the rows were worked out with.
    pub basis: RowsBasis,
    /// The texts of the rows as the formatter made them, before the crystal axis lines.
    pub rows: Arc<Vec<ResultRow>>,
    /// What the rows are formatted from; `None` until the rows were formatted once.
    pub data: Option<Arc<ListData>>,
    /// Designs with a measurement that cannot be planned with; 0 for a saved plan.
    pub skipped: usize,
    /// The line above the layouts: what the plan says about itself.
    pub summary: String,
    /// The limit in seconds that ended the plan early; `None` for a complete plan and for a
    /// saved one.
    pub stopped_at_limit: Option<u32>,
    /// The rough color of the saved plan these layouts are, and the poses stored with it.
    pub color: PlanColor,
}

/// What the rows of a list were worked out with: the layouts the cutter changed and the poses.
#[derive(Clone, Default, PartialEq)]
pub(in crate::gui::rough_plan) struct RowsBasis {
    /// The changed layouts.
    pub edits: LayoutEdits,
    /// The poses of the stones.
    pub poses: PoseSignature,
}

impl RowsBasis {
    /// What rows worked out now, with the history's edits and poses and the color wizard's
    /// stored poses `wizard`, are made with.
    #[must_use]
    pub(in crate::gui::rough_plan) fn of(history: &ModelHistory, wizard: &PoseChoices) -> Self {
        Self {
            edits: history.edits.clone(),
            poses: PoseSignature::of(&history.overrides, wizard),
        }
    }

    /// What the rows of a saved plan are made with: nothing changed by hand yet, the poses of
    /// `poses`.
    #[must_use]
    pub(in crate::gui::rough_plan) fn opened(poses: &PoseSnapshot) -> Self {
        Self {
            edits: LayoutEdits::new(),
            poses: PoseSignature::of(&poses.planner, &poses.wizard),
        }
    }

    /// The results whose changed layout differs from the one of `other` (missing on one side
    /// counts), and those whose stones have other poses.
    #[must_use]
    pub(in crate::gui::rough_plan) fn changed_layouts(&self, other: &Self) -> BTreeSet<usize> {
        self.edits
            .keys()
            .chain(other.edits.keys())
            .copied()
            .filter(|key| self.edits.get(key) != other.edits.get(key))
            .chain(self.poses.layouts_that_differ(&other.poses))
            .filter_map(|index| usize::try_from(index).ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_plan::saved::fixtures::sample_layout;
    use pleochroma_cut_core::rough_plan::orientation::StoneChoice;

    /// The layouts to format again are those with another stone or another pose.
    #[test]
    fn the_changed_layouts_are_those_with_another_stone_or_pose() {
        let before = RowsBasis::default();
        let mut history = ModelHistory::default();
        history.edits.insert(0, sample_layout());
        history.overrides.set_stone_choice(
            1,
            0,
            StoneChoice {
                pose: 1,
                ..StoneChoice::default()
            },
        );
        history.overrides.set_stone_choice(
            3,
            0,
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
        );
        let after = RowsBasis::of(&history, &PoseChoices::from([((2, 1), 2)]));
        let all = BTreeSet::from([0, 1, 2]);
        assert_eq!(after.changed_layouts(&before), all);
        assert_eq!(before.changed_layouts(&after), all);
        assert_eq!(after.changed_layouts(&after), BTreeSet::new());

        let mut other = sample_layout();
        other.total_carat += 1.0;
        let mut first = ModelHistory::default();
        first.edits.insert(0, sample_layout());
        let mut second = ModelHistory::default();
        second.edits.insert(0, other);
        let none = PoseChoices::new();
        assert_eq!(
            RowsBasis::of(&first, &none).changed_layouts(&RowsBasis::of(&second, &none)),
            BTreeSet::from([0])
        );
    }

    /// The basis tells apart what the rows show: an edit or a pose, not a lock.
    #[test]
    fn the_basis_of_the_rows_changes_with_an_edit_or_a_pose_and_not_with_a_lock() {
        let none = PoseChoices::new();
        let mut history = ModelHistory::default();
        let before = RowsBasis::of(&history, &none);
        assert!(before == RowsBasis::default());
        assert!(RowsBasis::of(&history, &none) == before);

        let locked = StoneChoice {
            locked: true,
            reason: "crack".into(),
            ..StoneChoice::default()
        };
        history.overrides.set_stone_choice(0, 0, locked.clone());
        assert!(RowsBasis::of(&history, &none) == before, "a lock");

        history.overrides.set_stone_choice(0, 0, locked);
        let wizard = PoseChoices::from([((0, 1), 3)]);
        assert!(RowsBasis::of(&history, &wizard) != before, "a wizard pose");

        history.overrides.set_stone_choice(
            0,
            0,
            StoneChoice {
                pose: 1,
                ..StoneChoice::default()
            },
        );
        assert!(RowsBasis::of(&history, &none) != before, "a planner pose");

        let mut edited = ModelHistory::default();
        edited.edits.insert(0, sample_layout());
        assert!(RowsBasis::of(&edited, &none) != before, "an edit");
    }
}
