//! Tests of the foundations of `explore`: the types, the base analysis, the gate and the helpers.
//!
//! The fixture is the standard round brilliant with every tier pinned, the design the pick tests of
//! `design::cut_meets` use. Tests of later packages (the moves, the sensing, the search) add their
//! own files beside these and use the fixtures below.

mod deep;
mod further;
mod gate;
mod golden;
mod helpers;
mod model_keys;
mod move_break_facets;
mod move_crown;
mod move_culet;
mod move_girdle;
mod move_merge;
mod move_pair;
mod move_pavilion;
mod move_remove;
mod move_split;
mod move_star;
mod move_table;
mod move_turn;
mod plan;
mod realized;
mod refine;
mod score;
mod search;
mod select;
mod sense;
mod sense_measure;
mod serde;
mod types;
mod utility;
mod weight;

use super::{BaseAnalysis, ExploreResult, GateRules, GatedStone, MoveFamily, check_stone};
use crate::{
    design::{ConstraintTier, Design, ScheduleMeta},
    preform::PreformSpec,
};
use pleochroma::optics::materials::GemMaterial;

/// The tried summary of `result` adds up: every seed of a tried family is a gate failure, too
/// sensitive, the same as an earlier stone, shown or worse, and what is shown is what the paths
/// hold.
fn assert_adds_up(result: &ExploreResult) {
    assert_eq!(result.tried.families.len(), MoveFamily::ALL.len());
    for (entry, family) in result.tried.families.iter().zip(MoveFamily::ALL) {
        assert_eq!(entry.family, family);
        if entry.not_tried.is_some() {
            assert_eq!(entry.seeds, 0, "{family:?} was not tried");
            continue;
        }
        assert_eq!(
            entry.seeds,
            entry.gate_failure_count()
                + entry.too_sensitive
                + entry.same_as_earlier
                + entry.worse
                + entry.shown,
            "{family:?}"
        );
        let held = result
            .paths
            .iter()
            .filter(|path| path.family == family)
            .count();
        assert_eq!(entry.shown, held, "{family:?}");
    }
}

/// The girdle tier of [`brilliant`].
const GIRDLE: usize = 4;
/// The pavilion mains.
const PAVILION_MAIN: usize = 5;
/// The lower girdle (pavilion breaks).
const LOWER_GIRDLE: usize = 6;

/// The standard round brilliant, every tier pinned to a depth.
fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The material every fixture is analysed in.
fn diamond() -> GemMaterial {
    GemMaterial::diamond()
}

/// The base analysis of [`brilliant`] in [`diamond`].
fn brilliant_base() -> BaseAnalysis {
    BaseAnalysis::build(&brilliant(), &diamond(), None)
        .expect("the pinned brilliant solves and closes")
}

/// [`brilliant`] passed through the gate against itself.
pub(in crate::explore) fn gated_brilliant() -> GatedStone {
    check_stone(
        &brilliant_base(),
        &brilliant(),
        MoveFamily::Pavilion,
        GateRules::default(),
    )
    .expect("a design passes the gate against itself")
}

/// A new pavilion tier on the mains' index set, at `angle_deg`, named `name`.
fn new_pavilion_tier(name: &str, angle_deg: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0],
        constraint: pleochroma::geometry::meet_solver::MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}
