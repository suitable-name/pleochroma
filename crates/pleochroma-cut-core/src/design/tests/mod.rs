//! Tests for [`super`], split by topic: shared real-fixture data, basic
//! solve/close sanity, `.asc` import classification, the discard-and-resolve
//! corpus-fidelity gate, the `resolve_dirty`-vs-full-`solve` equivalence gate,
//! `solve_with`/cancellation, large-fixture speed, `TierTarget` resolution, and
//! `FreshDesignSpec`/effective-refractive-index behavior.

pub mod fixtures;

mod aligned_forms;
mod asc_import;
mod basic;
mod core_costs;
mod culet_round_trip;
mod discard_resolve_gate;
mod documented_behaviour;
mod fresh_and_refractive;
mod large_fixture_speed;
mod position_eq;
mod resolve_dirty_equivalence;
mod anchor_blocks;
mod plane_ranges;
mod solve_with_cancellation;
mod targets;
mod targets_centers;
mod turned_dedup;
