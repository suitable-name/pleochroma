//! Tests of the generator's check of a planned lesson for a tier the solver could not place.

use super::{
    PlannedTier, TierRecipe,
    meets::{ExactReason, Meets},
    step_builders::meets_reason,
    verify::{Deviation, deviations},
};
use crate::guide::build_text::{IndicesText, Role};
use pleochroma::geometry::meet_solver::{Block, SolveStrategy, SolvedTier};
use std::collections::VecDeque;

/// A plan of one pavilion tier that meets its neighbors and is planned to depth 0.67.
fn plan_of_one() -> [PlannedTier; 1] {
    [PlannedTier {
        code: "P1".to_owned(),
        own_name: "P1".to_owned(),
        block: Block::Pavilion,
        role: Role::PavilionMain,
        angle_deg: -41.0,
        indices: vec![0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0],
        indices_text: IndicesText {
            typed: "0 x8".to_owned(),
            blank: false,
        },
        mast: 0.67,
        cheater_offset_deg: None,
        meets: Meets::Named(vec!["Girdle".to_owned()]),
        fallbacks: VecDeque::new(),
        recipe: TierRecipe {
            name: "P1".to_owned(),
            angle: "-41.0".to_owned(),
            indices: "0 x8".to_owned(),
            constraint_kind: 1,
            constraint_text: "Girdle".to_owned(),
        },
    }]
}

#[test]
fn a_tier_the_solver_could_not_place_is_not_given_a_percentage() {
    let plan = plan_of_one();
    // A failed tier carries a placeholder mast that is not a measurement of the tier.
    let failed = SolvedTier {
        mast: 0.0,
        strategy: SolveStrategy::Failed,
        detail: String::new(),
    };
    assert_eq!(deviations(&[failed], &plan), vec![(0, Deviation::Unplaced)]);
    let mut pinned = plan;
    pinned[0].pin(ExactReason::Unplaced);
    let text = meets_reason(&pinned[0]).as_str().to_owned();
    assert!(text.contains("could not cut this tier to a meet"), "{text}");
    assert!(!text.contains("percent"), "{text}");
}
