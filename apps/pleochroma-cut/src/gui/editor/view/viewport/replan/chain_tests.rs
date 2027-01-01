//! Tests of the basis a replan starts from ([`super::replan_basis_for_cache`]) and of the
//! tier click's replan ([`super::selection_replan_basis`]).

use super::{replan_basis_for_cache, selection_replan_basis};
use crate::gui::solid_preview::preview_state::LastSolved;
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_cut_core::{ConstraintTier, Design, DesignSolveError, PreformSpec, ScheduleMeta};
use pleochroma_solid::{
    live_update::{CutLimit, DirtySolver, plan_preview_limited},
    preview::view::ReplanBasis,
};
use std::{cell::Cell, collections::BTreeSet, sync::Arc};

/// A solver that counts the solves the planner asks for.
struct CountingSolver {
    full: Cell<u32>,
    dirty: Cell<u32>,
}

impl CountingSolver {
    fn new() -> Self {
        Self {
            full: Cell::new(0),
            dirty: Cell::new(0),
        }
    }

    fn solves(&self) -> u32 {
        self.full.get() + self.dirty.get()
    }
}

impl DirtySolver for CountingSolver {
    fn solve(&self, design: &Design) -> Result<Vec<SolvedTier>, DesignSolveError> {
        self.full.set(self.full.get() + 1);
        design.solve()
    }

    fn resolve_dirty(
        &self,
        design: &Design,
        previous: &[SolvedTier],
        dirty: &BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        self.dirty.set(self.dirty.get() + 1);
        design.resolve_dirty(previous, dirty)
    }
}

fn tier(name: &str, angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0],
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// One anchored tier and one free tier: planning it needs a real solve.
fn free_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: false,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![
            tier("C1", 30.0, MeetConstraint::ScaleReference(0.6)),
            tier("C2", 40.0, MeetConstraint::MeetExisting),
        ],
    )
}

/// The planner on `basis`, the way the plan worker calls it.
fn plan(design: &Design, basis: &ReplanBasis, solver: &CountingSolver) {
    let plan = plan_preview_limited(design, basis.as_plan_basis(), solver, CutLimit::Finished);
    assert!(plan.solved.is_some());
}

/// One auto-solve, then the redraw: the masts the auto-solve filed under its own generation
/// are the masts of that design, so the planner draws them with no further solve. A forced
/// full solve, or masts of an older generation, cost one.
#[test]
fn the_redraw_after_an_auto_solve_costs_zero_further_solves() {
    let design = free_design();
    let solver = CountingSolver::new();
    // The auto-solve's own solve.
    let masts = solver.solve(&design).expect("the design solves");
    assert_eq!(solver.solves(), 1);

    let cache = Some(LastSolved::for_design(7, masts, Arc::new(design.clone())));
    let basis = replan_basis_for_cache(cache.as_ref(), &design, 7, &BTreeSet::new(), false);
    assert!(
        matches!(basis, ReplanBasis::Current { .. }),
        "the auto-solve's masts are the current ones"
    );
    plan(&design, &basis, &solver);
    assert_eq!(solver.solves(), 1, "the redraw solved nothing more");

    // The control: masts of an older generation (of a design that is not this one), or a
    // forced full solve, solve.
    let mut other = design.clone();
    other.tiers[0].angle_deg += 0.5;
    let older = replan_basis_for_cache(cache.as_ref(), &other, 9, &BTreeSet::new(), false);
    assert!(matches!(older, ReplanBasis::FullSolve));
    let forced = replan_basis_for_cache(cache.as_ref(), &design, 7, &BTreeSet::new(), true);
    assert!(matches!(forced, ReplanBasis::FullSolve));
    plan(&design, &forced, &solver);
    assert_eq!(solver.solves(), 2);
}

/// An edit outside the tiers that no input of the solve reads (the
/// design's refractive index here, as a material edit changes it) leaves the masts as they
/// are. The cache holds the design the masts were solved for, `Design::solves_like` proves the
/// edited design has the same masts, and the replan one generation later draws them with no
/// solve at all.
///
/// Fails when the basis of that replan is a `Chain` or a full solve (the planner would solve
/// again for masts it already has), or when the planner is given masts and still solves.
#[test]
fn an_edit_outside_the_tiers_one_generation_later_costs_no_solve() {
    let design = free_design();
    let solver = CountingSolver::new();
    let masts = solver.solve(&design).expect("the design solves");
    assert_eq!(solver.solves(), 1, "the solve that made the cache");
    let cache = Some(LastSolved::for_design(4, masts, Arc::new(design.clone())));
    let mut edited = design.clone();
    edited.meta.refractive_index += 0.05;
    assert!(
        design.solves_like(&edited),
        "the premise: no input of the solve changed"
    );

    let basis = replan_basis_for_cache(cache.as_ref(), &edited, 5, &BTreeSet::new(), false);
    assert!(
        matches!(basis, ReplanBasis::Current { .. }),
        "the masts of the design before the edit are the edit's masts"
    );
    plan(&edited, &basis, &solver);
    assert_eq!(solver.solves(), 1, "the edit's plan solved nothing");
}

/// A tier edit one generation later chains: the masts are those of the design before the edit,
/// `dirty` names the tier, and the planner solves once.
///
/// Fails when a changed tier is read as the same solve (`Current`) or the chain is dropped.
#[test]
fn a_tier_edit_one_generation_later_chains_and_solves() {
    let design = free_design();
    let solver = CountingSolver::new();
    let masts = solver.solve(&design).expect("the design solves");
    let cache = Some(LastSolved::for_design(4, masts, Arc::new(design.clone())));
    let mut edited = design.clone();
    edited.tiers[1].angle_deg += 0.5;
    assert!(!design.solves_like(&edited), "the premise: a tier moved");

    let basis = replan_basis_for_cache(cache.as_ref(), &edited, 5, &BTreeSet::from([1]), false);
    assert!(
        matches!(&basis, ReplanBasis::Chain { dirty, .. } if dirty.contains(&1)),
        "the masts are those of the design before the edit"
    );
    plan(&edited, &basis, &solver);
    assert_eq!(solver.solves(), 2, "the edit's plan solved");
}

/// An input of the solve outside the tiers (the girdle width) leaves every tier clean but moves
/// masts: the cache of the generation before is a chain, and a chain solves even with nothing
/// dirty. An empty set must not return the masts of another design as its solve.
///
/// Fails when a one-generation-old cache and an empty dirty set give `Current`.
#[test]
fn a_solve_input_outside_the_tiers_one_generation_later_still_solves() {
    let design = free_design();
    let solver = CountingSolver::new();
    let masts = solver.solve(&design).expect("the design solves");
    let cache = Some(LastSolved::for_design(4, masts, Arc::new(design.clone())));
    let mut edited = design.clone();
    edited.girdle_diameter_mm = Some(6.5);
    assert!(!design.solves_like(&edited), "the premise: a solve input");

    let basis = replan_basis_for_cache(cache.as_ref(), &edited, 5, &BTreeSet::new(), false);
    assert!(matches!(basis, ReplanBasis::Chain { .. }));
    plan(&edited, &basis, &solver);
    assert_eq!(solver.solves(), 2, "the edit's plan solved");
}

/// A cache that does not know its design cannot prove an edit alike: the replan chains and
/// solves, correct and slower. Alike masts of any generation gap are current when the design is
/// known.
///
/// Fails when a design-less cache is trusted, or the known design's gap is not.
#[test]
fn only_a_cache_that_knows_its_design_proves_an_edit_alike() {
    let design = free_design();
    let solver = CountingSolver::new();
    let masts = solver.solve(&design).expect("the design solves");
    let mut edited = design.clone();
    edited.meta.refractive_index += 0.05;

    let unknown = Some(LastSolved::without_design(4, masts.clone()));
    let basis = replan_basis_for_cache(unknown.as_ref(), &edited, 5, &BTreeSet::new(), false);
    assert!(matches!(basis, ReplanBasis::Chain { .. }));

    let known = Some(LastSolved::for_design(2, masts, Arc::new(design)));
    let basis = replan_basis_for_cache(known.as_ref(), &edited, 9, &BTreeSet::new(), false);
    assert!(
        matches!(basis, ReplanBasis::Current { .. }),
        "the same solve, however many edits ago"
    );
}

/// A tier click replans through `apply_selected_tier_change` with no tier dirty and
/// `SELECTION_FORCES_FULL_SOLVE`: the cached masts of the same generation are current, so the
/// planner adds no solve to the one that made them.
#[test]
fn a_tier_click_costs_no_solve() {
    let design = free_design();
    let solver = CountingSolver::new();
    let masts = solver.solve(&design).expect("the design solves");
    assert_eq!(solver.solves(), 1, "the edit's own solve");

    let generation = 4_u64;
    let cache = Some(LastSolved::for_design(
        generation,
        masts,
        Arc::new(design.clone()),
    ));
    // The click does not change the generation.
    let basis = selection_replan_basis(cache.as_ref(), &design, generation);
    assert!(matches!(basis, ReplanBasis::Current { .. }));
    plan(&design, &basis, &solver);
    assert_eq!(solver.solves(), 1, "the click's plan solved nothing");
}
