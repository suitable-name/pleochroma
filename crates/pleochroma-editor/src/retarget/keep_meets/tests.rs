//! How many solves keeping the meets spends.

use super::*;
use crate::retarget::validity::{analyze, solve_runs};

/// The meet-point round brilliant template, a design of its own material.
fn round_brilliant_template() -> Design {
    let spec = &pleochroma_cut_core::templates::TEMPLATES[0];
    let mut design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    design.material = spec.default_material_selection();
    design
}

#[test]
fn a_momentary_stop_never_retries_the_meet_solve() {
    use std::cell::Cell;

    let design = round_brilliant_template();
    let original = analyze(&design, true).expect("the template closes");
    assert_ne!(original.meet_targets, [] as [MeetTarget; 0]);
    for at in [1, 2] {
        let reads = Cell::new(0);
        let once = || {
            reads.set(reads.get() + 1);
            reads.get() == at
        };
        let stopped = keep_meets(
            &design,
            &original,
            design.clone(),
            &SolveControl::with_stop(&once),
        );
        assert!(stopped.is_none(), "stop on read {at}");
        assert_eq!(reads.get(), at);
    }
    let complete = keep_meets(&design, &original, design.clone(), &SolveControl::default())
        .expect("without a stop the check completes");
    assert_eq!(complete.reasons, [] as [InvalidReason; 0]);
}

/// A change that needs no re-anchoring (the stone is left as it is) hands the solve it made to
/// the analysis of `changed`: the analysis does not solve the stone a second time.
#[test]
fn keeping_meets_that_need_no_move_solves_the_stone_once() {
    let design = round_brilliant_template();
    let original = analyze(&design, true).expect("the template solves and closes");
    assert!(
        !original.meet_targets.is_empty(),
        "the template is meet-point"
    );
    let changed = design.clone();
    solve_runs::reset();
    let settled = keep_meets(&design, &original, changed, &SolveControl::default())
        .expect("the repair completes");
    assert_eq!(
        solve_runs::runs(),
        0,
        "the analysis took the handed solve of the unchanged stone"
    );
    assert!(settled.analysis.is_ok());
    assert_eq!(settled.design, design);
    assert!(settled.kept);
    assert!(settled.reasons.is_empty(), "{:?}", settled.reasons);
}
