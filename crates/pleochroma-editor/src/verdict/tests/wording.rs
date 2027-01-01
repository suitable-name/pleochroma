//! The exact wording of the verdict's sentences: singular and plural forms, the whole rule
//! for an unsafe meet name and a tier that lists itself as a facet to meet.

use super::{closed, design_with, out_of_order, tier, vanishing};
use crate::verdict::{
    FixAction, ReasonKind, evaluate, fix::removal_message, gather::escaping_text, plan_fix,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ManufacturabilityWarning, TierId};
use std::collections::BTreeSet;

#[test]
fn one_cut_away_facet_of_four_reads_singular() {
    let mut inputs = closed();
    inputs.warnings = vec![vanishing(3, "Deep", 1, 4)];
    let verdict = evaluate(&inputs);
    assert_eq!(verdict.reasons.len(), 1);
    assert_eq!(
        verdict.reasons[0].text,
        "Deep: 1 of 4 facets does not reach the stone's surface."
    );
}

#[test]
fn the_last_remaining_facet_stays_in_the_singular() {
    let mut inputs = closed();
    inputs.warnings = vec![vanishing(3, "Deep", 3, 4)];
    inputs.partial_vanish_fixable = BTreeSet::from([3]);
    let verdict = evaluate(&inputs);
    assert_eq!(verdict.reasons[0].kind, ReasonKind::Vanished);
    assert_eq!(
        verdict.reasons[0].fix,
        Some(FixAction::RemoveVanished { tier: 3 })
    );
    assert_eq!(
        verdict.reasons[0].confirm.as_deref(),
        Some("Remove the 3 cut-away facets of Deep? The other one stays.")
    );
    assert_eq!(
        removal_message("Deep", 3, 4, false),
        "Removed 3 cut-away facets of Deep; the other one stays."
    );
    // Several facets left read plural, as before.
    assert_eq!(
        removal_message("Deep", 1, 4, false),
        "Removed 1 cut-away facet of Deep; the other 3 stay."
    );
}

#[test]
fn a_one_facet_tier_removed_says_its_facet() {
    assert_eq!(
        removal_message("Deep", 1, 1, true),
        "Removed Deep: its facet did not reach the stone's surface."
    );
    // A single-facet tier whose plane lies wholly outside the finished stone: the table cuts
    // the facet away entirely, and removing the tier says what was removed.
    let design = design_with(vec![
        tier("Deep", 30.0, MeetConstraint::ScaleReference(0.95), &[0.0]),
        tier("T", 0.0, MeetConstraint::ScaleReference(0.2), &[]),
    ]);
    let plan = plan_fix(&design, &FixAction::RemoveVanished { tier: 0 }, 1.62)
        .expect("the single cut-away facet is removed with its tier");
    assert_eq!(
        plan.message,
        "Removed Deep: its facet did not reach the stone's surface."
    );
}

#[test]
fn one_escaping_facet_reads_singular() {
    assert_eq!(
        escaping_text(1),
        "1 of the facets runs off without closing the stone."
    );
    assert_eq!(
        escaping_text(3),
        "3 of the facets run off without closing the stone."
    );
}

#[test]
fn an_unsafe_meet_name_gets_the_whole_rule() {
    let unsafe_name = |unsafe_names: &[&str]| ManufacturabilityWarning::MeetNameNotAscSafe {
        tier_index: 0,
        tier_id: TierId(0),
        tier_name: "P1".to_string(),
        unsafe_names: unsafe_names.iter().map(ToString::to_string).collect(),
    };
    let mut inputs = closed();
    inputs.warnings = vec![unsafe_name(&["Main'"])];
    let verdict = evaluate(&inputs);
    assert_eq!(verdict.reasons[0].kind, ReasonKind::NameNotSafe);
    assert_eq!(
        verdict.reasons[0].text,
        "P1: the meet name \"Main'\" would not survive saving as plain .asc text. \
         Rename it with a letter or digit at the start and the end, and without spaces, \
         commas or semicolons."
    );
    inputs.warnings = vec![unsafe_name(&["Crown Main", ""])];
    let verdict = evaluate(&inputs);
    assert_eq!(
        verdict.reasons[0].text,
        "P1: the meet names \"Crown Main\" and an empty name would not survive saving as plain \
         .asc text. Rename them with a letter or digit at the start and the end, and without \
         spaces, commas or semicolons."
    );
}

#[test]
fn a_tier_that_names_itself_is_told_to_remove_its_own_name() {
    let mut inputs = closed();
    inputs.warnings = vec![out_of_order(2, 2)];
    let verdict = evaluate(&inputs);
    assert_eq!(verdict.reasons.len(), 1);
    let reason = &verdict.reasons[0];
    assert_eq!(reason.kind, ReasonKind::OutOfOrder);
    assert_eq!(
        reason.text,
        "T2 lists itself as a facet to meet. Remove its own name from its Meets list."
    );
    // There is no later tier to move T2 behind.
    assert_eq!(reason.fix, None);
    assert_eq!(reason.tier, Some(2));

    // With a later tier too, only the later tier counts and the self sentence follows.
    inputs.warnings = vec![out_of_order(2, 2), out_of_order(2, 4)];
    let verdict = evaluate(&inputs);
    let reason = &verdict.reasons[0];
    assert!(reason.text.starts_with("T2 meets T4, which is cut later."));
    assert_eq!(
        reason.text,
        "T2 meets T4, which is cut later. It also lists itself as a facet to meet; remove its \
         own name from its Meets list."
    );
    assert_eq!(reason.fix, Some(FixAction::MoveAfter { tier: 2, after: 4 }));

    // Two later tiers and the self name: the count leaves the tier itself out.
    inputs.warnings = vec![out_of_order(2, 5), out_of_order(2, 2), out_of_order(2, 4)];
    let verdict = evaluate(&inputs);
    assert_eq!(
        verdict.reasons[0].text,
        "T2 meets 2 tiers that are cut later (the last is T5). It also lists itself as a facet \
         to meet; remove its own name from its Meets list."
    );
    assert_eq!(
        verdict.reasons[0].fix,
        Some(FixAction::MoveAfter { tier: 2, after: 5 })
    );
}

/// Unsafe meet names and concave tools come out in the order the checks report them, not
/// grouped by kind.
#[test]
fn meet_name_and_concave_reasons_keep_the_order_of_the_checks() {
    let mut inputs = closed();
    inputs.warnings = vec![
        ManufacturabilityWarning::ToolMissesStone {
            tier: 0,
            placement: 0,
        },
        ManufacturabilityWarning::MeetNameNotAscSafe {
            tier_index: 0,
            tier_id: TierId(0),
            tier_name: "P1".to_string(),
            unsafe_names: vec!["Main'".to_string()],
        },
    ];
    let verdict = evaluate(&inputs);
    let kinds: Vec<ReasonKind> = verdict.reasons.iter().map(|reason| reason.kind).collect();
    assert_eq!(kinds, [ReasonKind::Concave, ReasonKind::NameNotSafe]);
}
