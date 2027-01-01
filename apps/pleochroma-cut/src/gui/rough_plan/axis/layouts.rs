//! Changing the layouts of the shown results: the locked stones listed with every layout, a stone
//! replaced by a re-fit or a hand turn, and the box poses the cutter chose applied for drawing.
//!
//! A locked stone is not part of a layout's saw plan (a plan that keeps the stone cuts the REST of
//! the rough). It is appended to the layout's stones after the saw plan's own, so everything that
//! reads a layout (the rows, the 3D view, the saved plan, whose checks stop at the saw plan's last
//! piece) keeps working, and the totals count it.
//!
//! Everything here is plain data in, plain data out. The plain edits themselves
//! (`pleochroma_cut_core::rough_plan::job::append_locked`, `replace_stone`) and the rules of
//! which stones are locked ([`locked_stones`], [`locked_reasons`], `locks_of`) live in
//! `pleochroma_cut_core::rough_plan::job`, shared with the browser.

use pleochroma_cut_core::rough_plan::RoughLayout;
pub(in crate::gui::rough_plan) use pleochroma_cut_core::rough_plan::job::{
    locked_reasons, locked_stones, rebuilt_exact_fit,
};
pub(in crate::gui::rough_plan) use pleochroma_editor::rough_planner::hand_off::effective_layout;
#[cfg(test)]
pub(in crate::gui::rough_plan) use pleochroma_editor::rough_planner::hand_off::posed_layout;
use pleochroma_editor::rough_planner::history::LayoutEdits;

/// The shown layouts: the planned ones `base` with every layout the cutter changed laid over its
/// result.
#[must_use]
pub(in crate::gui::rough_plan) fn with_edits(
    base: &[RoughLayout],
    edits: &LayoutEdits,
) -> Vec<RoughLayout> {
    base.iter()
        .enumerate()
        .map(|(index, layout)| {
            u32::try_from(index)
                .ok()
                .and_then(|result| edits.get(&result))
                .unwrap_or(layout)
                .clone()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::store::PoseChoices;
    use pleochroma_cut_core::rough_plan::{
        Axis, BarCut, CutOrder, CutPlan, PlacedStone, SlabCut,
        fit::StonePose,
        orientation::{PlanSettingsOverrides, StoneChoice},
        zoned_plan::pose_variant,
    };

    fn stone(carat: f64) -> PlacedStone {
        PlacedStone {
            entry_id: 1,
            piece_origin_mm: [0.0; 3],
            piece_size_mm: [2.0; 3],
            stone_size_mm: [2.0; 3],
            table_axis: Axis::Y,
            carat,
            volume_mm3: carat * 10.0,
            pose: StonePose {
                center_mm: [1.0; 3],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 1.0,
            },
        }
    }

    /// Two pieces in one slab and one bar, two stones, a rough of 100 mm^3.
    fn sawn() -> RoughLayout {
        RoughLayout {
            cut_order: CutOrder::Xyz,
            stones: vec![stone(1.0), stone(2.0)],
            cut_plan: CutPlan {
                slabs: vec![SlabCut {
                    thickness_mm: 2.0,
                    bars: vec![BarCut {
                        width_mm: 2.0,
                        pieces_mm: vec![2.0, 2.0],
                    }],
                }],
            },
            total_carat: 3.0,
            total_volume_mm3: 30.0,
            yield_fraction: 0.3,
            exact_fit: false,
        }
    }

    #[test]
    fn the_changed_layouts_are_laid_over_the_planned_ones() {
        let planned = vec![sawn(), sawn()];
        let mut changed = sawn();
        changed.total_carat = 9.0;
        let edits = LayoutEdits::from([(1, changed.clone())]);
        let shown = with_edits(&planned, &edits);
        assert_eq!(shown[0], planned[0]);
        assert_eq!(shown[1], changed);
        assert_eq!(with_edits(&planned, &LayoutEdits::new()), planned);
    }

    #[test]
    fn an_exact_fit_is_drawn_as_it_is() {
        let mut exact = sawn();
        exact.exact_fit = true;
        let mut choices = PlanSettingsOverrides::default();
        choices.set_stone_choice(
            0,
            0,
            StoneChoice {
                pose: 1,
                ..StoneChoice::default()
            },
        );
        assert_eq!(posed_layout(&exact, 0, &choices), exact);
    }

    #[test]
    fn the_chosen_poses_are_applied_for_drawing_and_nothing_else_changes() {
        let layout = sawn();
        let mut choices = PlanSettingsOverrides::default();
        assert_eq!(posed_layout(&layout, 0, &choices), layout);
        choices.set_stone_choice(
            0,
            1,
            StoneChoice {
                pose: 1,
                ..StoneChoice::default()
            },
        );
        let posed = posed_layout(&layout, 0, &choices);
        assert_eq!(posed.stones[0], layout.stones[0], "stone 0 was not chosen");
        assert_ne!(posed.stones[1].pose, layout.stones[1].pose);
        assert_eq!(posed.stones[1].carat, layout.stones[1].carat);
        // Another result has no such choice.
        assert_eq!(posed_layout(&layout, 1, &choices), layout);
    }

    /// The rows' figures are worked out from the same layouts the view draws, and the rows
    /// are formatted again for a pose (a box pose, the wizard's orientation) but not for a lock.
    #[test]
    fn the_rows_use_the_effective_layouts_and_a_pose_refreshes_them() {
        use crate::gui::rough_plan::{axis::PoseSignature, run::PoseSnapshot};
        let layout = sawn();
        let wizard = PoseChoices::from([((0, 1), 2)]);
        let mut planner = PlanSettingsOverrides::default();
        let snapshot = PoseSnapshot {
            planner: planner.clone(),
            wizard: wizard.clone(),
        };
        assert_eq!(
            snapshot.effective(std::slice::from_ref(&layout)),
            [effective_layout(&layout, 0, &planner, &wizard)]
        );
        let before = PoseSignature::of(&planner, &wizard);
        planner.set_stone_choice(
            0,
            0,
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
        );
        assert!(
            PoseSignature::of(&planner, &wizard) == before,
            "a lock is no pose"
        );
        planner.set_stone_choice(
            0,
            0,
            StoneChoice {
                pose: 1,
                ..StoneChoice::default()
            },
        );
        assert!(
            PoseSignature::of(&planner, &wizard) != before,
            "a box pose is"
        );
        assert!(
            PoseSignature::of(&planner, &PoseChoices::new())
                != PoseSignature::of(&planner, &wizard),
            "so is the wizard's orientation"
        );
    }

    /// The planner's pose wins over the wizard's on a stone both chose, the wizard's pose
    /// stands on a stone only it chose, a free pose is honoured, and no stone is turned twice.
    #[test]
    fn the_effective_layout_has_one_pose_per_stone_planner_over_wizard() {
        let layout = sawn();
        let wizard = PoseChoices::from([((0, 0), 2), ((0, 1), 3), ((1, 0), 1)]);
        let none = PlanSettingsOverrides::default();
        // Nothing of the planner: the wizard's poses alone, as the color wizard draws them.
        let by_wizard = effective_layout(&layout, 0, &none, &wizard);
        for (index, pose) in [(0_u32, 2_u8), (1, 3)] {
            let stone = &layout.stones[index as usize];
            assert_eq!(
                Some(by_wizard.stones[index as usize].pose),
                pose_variant(&stone.pose, pose),
                "stone {index} takes wizard pose {pose}"
            );
        }
        // The planner chose pose 1 for stone 1: its pose wins there, stone 0 keeps the wizard's.
        let mut planner = PlanSettingsOverrides::default();
        planner.set_stone_choice(
            0,
            1,
            StoneChoice {
                pose: 1,
                ..StoneChoice::default()
            },
        );
        let both = effective_layout(&layout, 0, &planner, &wizard);
        assert_eq!(both.stones[0].pose, by_wizard.stones[0].pose);
        assert_eq!(
            both.stones[1].pose,
            posed_layout(&layout, 0, &planner).stones[1].pose
        );
        assert_ne!(
            both.stones[1].pose, layout.stones[1].pose,
            "the planner's pose 1 turns the stone"
        );
        // A lock alone does not stop the wizard's pose.
        let mut locked = PlanSettingsOverrides::default();
        locked.set_stone_choice(
            0,
            0,
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
        );
        assert_eq!(
            effective_layout(&layout, 0, &locked, &wizard).stones[0].pose,
            by_wizard.stones[0].pose
        );
        // Another result is not touched by result 0's choices.
        assert_eq!(
            effective_layout(&layout, 2, &planner, &wizard),
            layout,
            "no choice of either kind names result 2"
        );
    }
}
