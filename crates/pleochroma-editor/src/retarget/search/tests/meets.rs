//! An attempt whose meets were not kept keeps its meets warning in the Optimize search: on the
//! verdict of the start and on the option that stands for the start stone.

use super::{
    super::candidates::{Columns, start_candidate},
    *,
};

/// A valid attempt that is the design itself, whose meets were not kept.
fn attempt_without_meets(
    design: &Design,
    original: &crate::retarget::validity::StoneAnalysis,
) -> Attempt {
    Attempt {
        design: design.clone(),
        requested: design.clone(),
        anchors: Vec::new(),
        strategy: crate::retarget::validity::RetargetStrategy::AnglesOnly,
        analysis: Ok(original.clone()),
        reasons: Vec::new(),
        girdle_step: None,
        meets_kept: false,
    }
}

fn has_the_meets_warning(validity: &RetargetValidity) -> bool {
    validity
        .warnings
        .iter()
        .any(|warning| warning == crate::retarget::keep_meets::MEETS_NOT_KEPT)
}

#[test]
fn a_start_verdict_says_when_the_meets_were_not_kept() {
    let design = brilliant_at(1.72);
    let original = analyze(&design, true).expect("the design solves and closes");
    let attempt = attempt_without_meets(&design, &original);
    let validity = shift_verdict(&original, &attempt);
    assert_eq!(validity.status, ValidityStatus::Valid);
    assert!(has_the_meets_warning(&validity), "{:?}", validity.warnings);
}

#[test]
fn a_start_option_says_when_the_meets_were_not_kept() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let start = Start {
        attempt: attempt_without_meets(&design, &original),
        point: StartPoint::Shift,
        fraction: 1.0,
    };
    let columns = Columns::measure(&inputs, &live);
    let numbers = delivered_numbers(&inputs, &live, &live);
    let candidate = start_candidate(&inputs, &original, &start, &columns, numbers, &live)
        .expect("the Shift result is an option");
    assert_eq!(candidate.kind, CandidateKind::Shift);
    assert!(
        has_the_meets_warning(&candidate.validity),
        "{:?}",
        candidate.validity.warnings
    );
}
