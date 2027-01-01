//! The verdict and Meet Point rows read the caller's stone walk. The standard round
//! brilliant supplies a standing pick, a miss after a mast change and a lost corner
//! after a tier reference breaks.

use super::{
    fixtures::{LOWER_GIRDLE, design_with_a_lost_pick, design_with_a_standing_pick},
    meets::{PENTALUME_N_D, pentalume, position},
};
use crate::{
    solve_policy::SolvedWalk,
    verdict::{SolveFacts, gather, gather_with},
    view_model::meet_pick_row::{
        MeetPickRowState, meet_pick_row, meet_pick_row_from_states, meet_pick_row_in,
        meet_pick_rows_in,
    },
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Edit, MeetPickState, TierId};

/// The meets and the lost pick of the verdict come from the walk it is handed: with the
/// walk the inputs are those `gather` builds, without one there are no meet facts at all (so the
/// facts are not read through a walk of the verdict's own).
#[test]
fn the_refresh_reads_meets_and_pick_states_from_one_walk() {
    let design = design_with_a_lost_pick();
    let solved = design.solve().expect("the design solves");
    let walk = SolvedWalk::new(&design, &solved).expect("the stone closes");

    let with_walk = gather_with(&design, Some(&solved), 1.54, None, Some(&walk));
    assert_eq!(with_walk, gather(&design, Some(&solved), 1.54, None));
    let facts = with_walk.meets.as_ref().expect("the walk gives meets");
    assert_eq!(facts.pick_troubles.len(), 1, "{:?}", facts.pick_troubles);
    assert_eq!(facts.pick_troubles[0].tier, LOWER_GIRDLE);
    assert!(
        facts.pick_troubles[0]
            .sentence
            .ends_with("until you pick again."),
        "{}",
        facts.pick_troubles[0].sentence
    );
    assert_eq!(facts.size.to_bits(), walk.walk().size().to_bits());

    let direct_meets = design
        .cut_meets(&solved)
        .expect("the same solve encloses a stone");
    let floating: Vec<_> = facts
        .floating
        .iter()
        .map(|tier| (tier.tier, tier.miss))
        .collect();
    assert_eq!(floating, direct_meets.floating(&design));
    assert_eq!(facts.size.to_bits(), direct_meets.size.to_bits());

    let without = gather_with(&design, Some(&solved), 1.54, None, None);
    assert_eq!(without.meets, None, "no walk, no meet facts");
    let mut supplied_without_meets = with_walk;
    supplied_without_meets.meets = None;
    assert_eq!(without, supplied_without_meets);
}

#[test]
fn the_shared_walk_reports_pentalumes_floating_tiers() {
    let design = pentalume();
    let solved = design.solve().expect("the fixture solves");
    let walk = SolvedWalk::new(&design, &solved).expect("the fixture closes");
    let shared = gather_with(&design, Some(&solved), PENTALUME_N_D, None, Some(&walk));
    assert_eq!(shared.solve, SolveFacts::Closed);
    let facts = shared.meets.expect("the shared walk supplies meet facts");
    let direct = design
        .cut_meets(&solved)
        .expect("the direct solve supplies meet facts");

    let floating: Vec<_> = facts
        .floating
        .iter()
        .map(|tier| (tier.tier, tier.miss))
        .collect();
    assert_eq!(floating, direct.floating(&design));
    assert_eq!(floating[0].0, position(&design, "P2"));
    assert_eq!(facts.size.to_bits(), direct.size.to_bits());
    assert!(facts.floating[0].snappable);
}

/// Compare every bulk and shared row with its independent build. A change of mast
/// separates a confirmed meet from a miss without changing any stored references.
#[test]
fn the_row_model_reads_the_pick_states_once_and_looks_them_up_per_row() {
    let design = design_with_a_standing_pick();
    let mut solved = design.solve().expect("the design solves");
    for expected in [MeetPickRowState::Met, MeetPickRowState::OffStone] {
        if expected == MeetPickRowState::OffStone {
            solved[LOWER_GIRDLE].mast += 0.02;
        }
        let walk = SolvedWalk::new(&design, &solved).expect("the stone closes");
        let rows = meet_pick_rows_in(&design, Some(&walk));
        assert_eq!(rows.len(), design.tiers.len());
        assert_eq!(rows[LOWER_GIRDLE].state, expected);
        let given = walk.walk().meet_pick_states();
        assert_eq!(given.len(), 1);
        assert_eq!(given[0].0, LOWER_GIRDLE);
        for (index, row) in rows.iter().enumerate() {
            let fresh = meet_pick_row(&design, &solved, index);
            assert_eq!(row, &fresh, "bulk row {index}");
            assert_eq!(meet_pick_row_in(&design, Some(&walk), index), fresh);
            assert_eq!(
                meet_pick_row_from_states(&design, Some(&given), index),
                fresh
            );
            if index != LOWER_GIRDLE {
                assert_eq!(fresh.state, MeetPickRowState::None);
            }
        }
    }
}

#[test]
fn the_verdict_lists_a_removed_pick_even_after_switching_to_solver_meets() {
    let mut design = design_with_a_standing_pick();
    design
        .apply_edit(Edit::SetConstraint {
            index: LOWER_GIRDLE,
            constraint: MeetConstraint::MeetExisting,
        })
        .unwrap();
    let solved = design.solve().unwrap();
    let facts = gather(&design, Some(&solved), 1.54, None).meets.unwrap();
    assert_eq!(facts.pick_troubles, [] as [crate::verdict::PickTrouble; 0]);
    assert_eq!(
        design.meet_pick_states(&solved),
        [(LOWER_GIRDLE, MeetPickState::Dormant)]
    );

    let mut pick = *design.tier_meet_pick(LOWER_GIRDLE).unwrap();
    pick.facets[0].tier = TierId(9_999);
    design
        .apply_edit(Edit::SetTierMeetPick {
            index: LOWER_GIRDLE,
            pick: Some(pick),
        })
        .unwrap();
    let solved = design.solve().unwrap();
    let facts = gather(&design, Some(&solved), 1.54, None).meets.unwrap();
    assert_eq!(facts.pick_troubles.len(), 1);
    let trouble = &facts.pick_troubles[0];
    assert_eq!(trouble.tier, LOWER_GIRDLE);
    assert!(trouble.sentence.contains("one of its tiers was removed."));
    assert!(
        trouble
            .sentence
            .contains("the shallowest vertex the solver finds")
    );
    assert_eq!(
        trouble.sentence,
        meet_pick_row(&design, &[], LOWER_GIRDLE).note
    );
}

/// The Meet Point row is judged by the walk it is handed, and the row that builds its own
/// walk agrees with it.
#[test]
fn the_pick_row_reads_its_state_from_the_walk_it_is_handed() {
    let design = design_with_a_lost_pick();
    let solved = design.solve().expect("the design solves");
    let walk = SolvedWalk::new(&design, &solved).expect("the stone closes");

    let row = meet_pick_row_in(&design, Some(&walk), LOWER_GIRDLE);
    assert_eq!(row.state, MeetPickRowState::Lost);
    assert_eq!(row, meet_pick_row(&design, &solved, LOWER_GIRDLE));
    // A reference to a removed tier proves the loss even without a walk.
    assert_eq!(meet_pick_row_in(&design, None, LOWER_GIRDLE), row);
}

#[test]
fn an_unusable_solve_cannot_borrow_a_successful_walk_or_supply_measurements() {
    let mut design = design_with_a_lost_pick();
    design.girdle_diameter_mm = Some(8.0);
    let solved = design.solve().unwrap();
    let walk = SolvedWalk::new(&design, &solved).unwrap();
    let valid = gather_with(&design, Some(&solved), 1.54, None, Some(&walk));
    assert_eq!(valid.solve, SolveFacts::Closed);
    assert!(valid.mm_per_unit.is_some());
    assert!(valid.meets.is_some());
    let mut other = solved.clone();
    let unrelated = gather_with(&design, Some(&other), 1.54, None, Some(&walk));
    assert_eq!(unrelated.meets, None);

    other[0].strategy = pleochroma::geometry::meet_solver::SolveStrategy::Failed;
    other[0].detail = "The target could not be resolved.".to_string();
    assert!(SolvedWalk::new(&design, &other).is_none());
    for inputs in [
        gather(&design, Some(&other), 1.54, None),
        gather_with(&design, Some(&other), 1.54, None, Some(&walk)),
    ] {
        assert_eq!(
            inputs.solve,
            SolveFacts::DoesNotSolve("The target could not be resolved.".to_string())
        );
        assert_eq!(inputs.meets, None);
        assert_eq!(inputs.mm_per_unit, None);
        assert_eq!(inputs.girdle_level, None);
        assert_eq!(
            inputs.proportions,
            [] as [crate::verdict::ProportionFact; 0]
        );
    }
    let no_solve = gather_with(&design, None, 1.54, Some("Check the depth."), Some(&walk));
    assert_eq!(no_solve.meets, None);
    assert_eq!(
        no_solve.solve,
        SolveFacts::DoesNotSolve("Check the depth.".to_string())
    );
}
