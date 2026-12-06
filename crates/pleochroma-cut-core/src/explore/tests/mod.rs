//! Tests of the foundations of `explore`: the types, the base analysis, the gate and the helpers.
//!
//! The fixture is the standard round brilliant with every tier pinned, the design the pick tests of
//! `design::cut_meets` use. Tests of later packages (the moves, the sensing, the search) add their
//! own files beside these and use the fixtures below.

mod deep;
mod gate;
mod golden;
mod helpers;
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
mod refine;
mod score;
mod search;
mod select;
mod sense;
mod types;
mod utility;

use super::base::BaseAnalysis;
use crate::{
    design::{ConstraintTier, Design, ScheduleMeta},
    preform::PreformSpec,
};
use pleochroma::optics::materials::GemMaterial;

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
    BaseAnalysis::build(&brilliant(), &diamond()).expect("the pinned brilliant solves and closes")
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
