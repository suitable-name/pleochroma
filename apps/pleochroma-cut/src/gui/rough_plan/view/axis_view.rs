//! What the Crystal Axis asks of the planner's 3D view besides its own gizmo (`axis_gizmo`).
//!
//! That is drawing the layouts with the cutter's box poses, showing the rough for a pick, and
//! building a scene again while a stone is turned by hand.
//!
//! A child of the view, so it reaches the view's own scene and selection functions.

use super::{show_fit_with, showing_result, zoning_view::ColourJob};
use crate::gui::{
    rough_colour::store::PoseChoices,
    rough_plan::{axis, host::Host, run::ShownPlan},
};
use pleochroma_cut_core::rough_plan::{RoughLayout, orientation::PlanSettingsOverrides};
use std::rc::Rc;

/// The color job of a result of the list `shown` (see `zoning_hooks::colour_job`).
///
/// `None` for a plan without a rough color. The job carries no pose: the layout it colors is the
/// effective one ([`drawn_layout`]), so no stone is turned twice.
#[must_use]
pub(super) fn colour_job_for(shown: &ShownPlan) -> Option<ColourJob> {
    let mut job = crate::gui::rough_plan::zoning_hooks::colour_job(shown)?;
    job.designs.clone_from(&shown.statuses);
    Some(job)
}

/// The layout of result `index` as the view, the thumbnails and the colors see it: the
/// effective layout ([`axis::layouts::effective_layout`], the one rule for drawing, scoring,
/// adoption and metrics). `turning` is the stone being turned by hand, if any: it is drawn as
/// the layout holds it (the turn is baked in), the other stones keep their poses.
#[must_use]
pub(super) fn drawn_layout(
    choices: &PlanSettingsOverrides,
    wizard: &PoseChoices,
    index: usize,
    layout: &RoughLayout,
    turning: Option<usize>,
) -> RoughLayout {
    let mut drawn = axis::layouts::effective_layout(layout, index, choices, wizard);
    if let Some(stone) = turning
        && let (Some(held), Some(slot)) = (layout.stones.get(stone), drawn.stones.get_mut(stone))
    {
        slot.clone_from(held);
    }
    drawn
}

/// The rough is shown in place of a result (a pick on the rough needs it).
pub(in crate::gui::rough_plan) fn show_rough(host: &Rc<Host>) {
    if showing_result(host) {
        super::deselect_result(host);
    }
}

/// The layout of result `index` changed while a stone is turned by hand: its scene is built again,
/// from the layout as it is.
pub(in crate::gui::rough_plan) fn redraw_result(host: &Rc<Host>, index: usize) {
    show_fit_with(host, index, false);
}

#[cfg(test)]
mod tests {
    use super::super::edited_since_plan;
    use pleochroma_cut_core::{
        crystal_axis::CrystalOrientation,
        rough_plan::{
            Axis, CutOrder, CutPlan, PlacedStone, RoughBase, RoughModel, StonePose,
            orientation::StoneChoice,
        },
    };

    use super::*;

    #[test]
    fn setting_the_crystal_axis_does_not_leave_the_planned_results() {
        let planned = RoughModel::new(
            RoughBase::Block {
                x_mm: 10.0,
                y_mm: 8.0,
                z_mm: 6.0,
            },
            Vec::new(),
        );
        let mut with_axis = planned.clone();
        with_axis.orientation = Some(CrystalOrientation::from_angles(20.0, 30.0, None));
        assert!(!edited_since_plan(Some(&planned), &with_axis));
    }

    fn layout() -> RoughLayout {
        let stone = PlacedStone {
            entry_id: 1,
            piece_origin_mm: [0.0; 3],
            piece_size_mm: [1.0; 3],
            stone_size_mm: [1.0; 3],
            table_axis: Axis::Y,
            carat: 0.1,
            volume_mm3: 1.0,
            pose: StonePose {
                center_mm: [0.5; 3],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 1.0,
            },
        };
        RoughLayout {
            cut_order: CutOrder::Xyz,
            stones: vec![stone],
            cut_plan: CutPlan { slabs: Vec::new() },
            total_carat: 0.1,
            total_volume_mm3: 1.0,
            yield_fraction: 0.1,
            exact_fit: false,
        }
    }

    /// The planner's box poses are drawn, except the pose of the stone the wizard is turning.
    #[test]
    fn the_box_poses_are_drawn_except_for_the_stone_being_turned() {
        let mut choices = PlanSettingsOverrides::default();
        choices.set_stone_choice(
            0,
            0,
            StoneChoice {
                pose: 1,
                ..StoneChoice::default()
            },
        );
        let planned = layout();
        let wizard = PoseChoices::new();
        assert_eq!(drawn_layout(&choices, &wizard, 0, &planned, Some(0)), planned);
        assert_ne!(drawn_layout(&choices, &wizard, 0, &planned, None), planned);
        assert_eq!(
            drawn_layout(&PlanSettingsOverrides::default(), &wizard, 0, &planned, None),
            planned
        );
    }

    /// What the view draws is the layout of `effective_layout`, with and without a rough
    /// color: the wizard's pose stands on a stone only it chose, the planner's pose wins, and a
    /// stone turned by hand (`posed` false) is drawn as it is.
    #[test]
    fn the_drawn_layout_is_the_effective_layout_with_the_wizards_poses() {
        let planned = layout();
        let wizard = PoseChoices::from([((0, 0), 1)]);
        let none = PlanSettingsOverrides::default();
        let by_wizard = drawn_layout(&none, &wizard, 0, &planned, None);
        assert_ne!(by_wizard, planned, "the wizard's pose 1 turns the stone");
        assert_eq!(
            by_wizard,
            axis::layouts::effective_layout(&planned, 0, &none, &wizard)
        );
        assert_eq!(
            drawn_layout(&none, &wizard, 0, &planned, Some(0)),
            planned,
            "the stone being turned is drawn as the layout holds it"
        );
        // The other stones keep the wizard's poses while one is turned by hand.
        let mut two = planned.clone();
        two.stones.push(planned.stones[0]);
        let wizard_two = PoseChoices::from([((0, 0), 1), ((0, 1), 1)]);
        let mid_turn = drawn_layout(&none, &wizard_two, 0, &two, Some(0));
        assert_eq!(mid_turn.stones[0], two.stones[0]);
        assert_eq!(mid_turn.stones[1], by_wizard.stones[0]);
        // The planner's own pose wins on the stone both chose.
        let mut own = PlanSettingsOverrides::default();
        own.set_stone_choice(
            0,
            0,
            StoneChoice {
                pose: 2,
                ..StoneChoice::default()
            },
        );
        assert_eq!(
            drawn_layout(&own, &wizard, 0, &planned, None),
            axis::layouts::posed_layout(&planned, 0, &own)
        );
    }
}
