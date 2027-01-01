//! Tiers that follow a relation in the search: every option keeps the relation, and the
//! figures an option carries are those of the stone it delivers.

use super::*;

#[test]
fn a_search_keeps_the_relation_in_every_option() {
    let (design, main, lower) = brilliant_with_a_follower();
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert_ne!(report.candidates, Vec::new());
    for candidate in &report.candidates {
        let main_angle = candidate.design.tiers[main].angle_deg;
        let lower_angle = candidate.design.tiers[lower].angle_deg;
        assert!(
            (lower_angle.abs() - (main_angle.abs() + 1.5)).abs() < 1e-9,
            "{lower_angle} against {main_angle}"
        );
        assert!(
            candidate.angles.iter().all(|&(index, _)| index != lower),
            "the follower never travels in the proposal"
        );
        assert_eq!(candidate.validity.status, ValidityStatus::Valid);
    }
}

// The figures of every option are those of the design in the option: scoring that design again
// the way the optimizer scores its end points gives them back bit for bit. With a relation in
// the design this also covers the follower, which the optimizer moves with its main before
// scoring.
#[test]
fn every_option_carries_the_numbers_of_the_stone_that_is_delivered() {
    use crate::retarget::metrics::{RetargetMetrics, reference::canonical_column};

    let (design, _, _) = brilliant_with_a_follower();
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let current = resolved(&design.material);
    let target = plan.target.material().expect("optical target");
    let inputs = SearchInputs {
        current_gem: Some(&current),
        ..inputs(&design, &plan, &settings)
    };
    let report = run_search(&inputs, &AtomicBool::new(false), &|_, _| {}).expect("the search runs");
    assert_ne!(report.candidates, Vec::new());
    let original = analyze(&design, true).expect("the design solves and closes");
    let live = RatedStone::new(&design, &original, &inputs).expect("live stone");
    let current_in_current = Some(canonical_column(&design, &reference_gem(&design, &current)));
    let current_in_target = Some(canonical_column(&design, &reference_gem(&design, target)));
    for candidate in &report.candidates {
        assert_eq!(
            candidate.metrics,
            RetargetMetrics {
                current_in_current,
                current_in_target,
                retargeted_in_target: Some(canonical_column(
                    &candidate.design,
                    &reference_gem(&candidate.design, target),
                )),
            }
        );
        let stone = analyze(&candidate.design, false).expect("an option closes");
        let finished = RatedStone::new(&candidate.design, &stone, &inputs).expect("finished stone");
        let again = delivered_numbers(&inputs, &live, &finished);
        assert_eq!(
            candidate.numbers, again,
            "{:?}: the option's figures are not those of its own design",
            candidate.kind
        );
    }
    assert!(
        listed_in_order(&report),
        "the options that keep the look first, each group best first by the delivered stone's score"
    );
}
