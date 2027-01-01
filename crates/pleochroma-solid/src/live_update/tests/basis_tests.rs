//! The basis of a plan ([`PlanBasis`]): which masts are drawn as they are and which edit
//! solves, and how often the finished stone builds its flat arrangement.

use super::*;
use std::cell::Cell;

/// Counts the solves it is asked for and answers each with `answer`.
struct CountedSolver {
    calls: Cell<usize>,
    answer: Vec<SolvedTier>,
}

impl CountedSolver {
    fn answering(masts: &[SolvedTier]) -> Self {
        Self {
            calls: Cell::new(0),
            answer: masts.to_vec(),
        }
    }

    fn answer(&self) -> Vec<SolvedTier> {
        self.calls.set(self.calls.get() + 1);
        self.answer.clone()
    }
}

impl DirtySolver for CountedSolver {
    fn solve(&self, _design: &Design) -> Result<Vec<SolvedTier>, DesignSolveError> {
        Ok(self.answer())
    }

    fn resolve_dirty(
        &self,
        _design: &Design,
        _previous: &[SolvedTier],
        _dirty: &BTreeSet<usize>,
    ) -> Result<Vec<SolvedTier>, DesignSolveError> {
        Ok(self.answer())
    }
}

fn mast_bits(masts: &[SolvedTier]) -> Vec<u64> {
    masts.iter().map(|tier| tier.mast.to_bits()).collect()
}

/// Masts that are only the masts of an EARLIER design (a chain) always solve, also when
/// the edit touched no tier: a girdle width or a tier target moves the masts of tiers that
/// did not change. Masts of this very design (`Current`) are drawn without a solve.
///
/// Fails when a chain with an empty dirty set returns its masts as the solve of the edited
/// design (zero solver calls, the previous masts drawn).
#[test]
fn a_chain_with_nothing_dirty_still_solves_and_current_masts_do_not() {
    let base = free_design();
    let masts = base.solve().expect("the fixture solves");
    let mut edited = base;
    edited.girdle_diameter_mm = Some(6.5);
    let moved: Vec<SolvedTier> = masts
        .iter()
        .map(|tier| SolvedTier {
            mast: tier.mast * 1.25,
            ..tier.clone()
        })
        .collect();
    let nothing_dirty = BTreeSet::new();

    let solver = CountedSolver::answering(&moved);
    let chained = plan_preview_limited(
        &edited,
        PlanBasis::Chain {
            previous: &masts,
            dirty: &nothing_dirty,
        },
        &solver,
        CutLimit::Finished,
    );
    assert_eq!(solver.calls.get(), 1, "the chain solves");
    assert_eq!(
        chained.solved.as_deref().map(mast_bits),
        Some(mast_bits(&moved)),
        "the masts drawn are the solve of the edited design"
    );

    let solver = CountedSolver::answering(&moved);
    let current = plan_preview_limited(
        &edited,
        PlanBasis::Current(&masts),
        &solver,
        CutLimit::Finished,
    );
    assert_eq!(solver.calls.get(), 0, "current masts are not solved again");
    assert_eq!(
        current.solved.as_deref().map(mast_bits),
        Some(mast_bits(&masts))
    );
}

/// The finished stone of a concave design builds the flat arrangement once, for the
/// planes and for the tools measured against them.
///
/// Fails when the planes are built a second time for the tools (the count is two).
#[test]
fn the_finished_concave_stone_builds_its_planes_once() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture solves");
    let builds = Cell::new(0_usize);
    let counted = |design: &Design, solved: &[SolvedTier]| {
        builds.set(builds.get() + 1);
        design.planes_from_solved(solved)
    };
    let geometry = display_geometry_with(&design, &solved, CutLimit::Finished, &counted);
    assert_eq!(builds.get(), 1, "one arrangement for planes and tools");
    assert!(
        !geometry.tools.is_empty(),
        "the premise: the fixture has tools"
    );
    let plain = display_geometry(&design, &solved, CutLimit::Finished);
    assert_eq!(geometry.planes, plain.planes);
    assert_eq!(geometry.tools, plain.tools);
}
