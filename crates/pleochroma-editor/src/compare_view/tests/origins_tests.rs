use super::*;
use crate::compare_view::origins::{
    NO_OPTIMIZE_RESULT, OPTIMIZE_RESULT_STALE, Reference, baseline_label,
    optimize_candidate_label, pick_before, reference_options,
};

#[test]
fn the_optimize_refusals_read_as_sentences() {
    assert_eq!(NO_OPTIMIZE_RESULT, "No Optimize result to compare yet.");
    assert_eq!(
        OPTIMIZE_RESULT_STALE,
        "The design changed since Optimize ran. Run Optimize again first."
    );
    for sentence in [NO_OPTIMIZE_RESULT, OPTIMIZE_RESULT_STALE] {
        assert!(!sentence.contains("--"), "{sentence}");
    }
}

#[test]
fn the_side_words_name_the_candidate_and_the_baseline() {
    assert_eq!(optimize_candidate_label(None), "Optimize Candidate");
    assert_eq!(
        optimize_candidate_label(Some("Look held")),
        "Optimize Candidate \u{b7} Look held"
    );
    assert_eq!(baseline_label("v1"), "Baseline \"v1\"");
}

#[test]
fn the_reference_index_round_trips_and_defaults_to_the_current_design() {
    assert_eq!(Reference::default(), Reference::Current);
    assert_eq!(
        Reference::from_index(Reference::Current.index()),
        Reference::Current
    );
    assert_eq!(
        Reference::from_index(Reference::Original.index()),
        Reference::Original
    );
    assert_eq!(Reference::from_index(7), Reference::Current);
}

#[test]
fn the_before_side_is_the_original_when_picked_and_the_live_design_otherwise() {
    let current = round_brilliant();
    let original = round_brilliant_steeper_crown();
    let held = || Some((original.clone(), "Before retarget to Sapphire".to_string()));

    let (design, label, offer) = pick_before(&current, held(), Reference::Current);
    assert_eq!(design, current);
    assert_eq!(label, "Current Design");
    assert_eq!(
        offer.original_label.as_deref(),
        Some("Before retarget to Sapphire")
    );
    assert_eq!(
        reference_options(&offer),
        vec![
            "Current Design".to_string(),
            "Original (Before retarget to Sapphire)".to_string()
        ]
    );

    let (design, label, offer) = pick_before(&current, held(), Reference::Original);
    assert_eq!(design, original);
    assert!(label.starts_with("Original"));
    assert_eq!(offer.selected, Reference::Original);
}

#[test]
fn the_picker_is_hidden_and_falls_back_to_current_when_no_original_is_held() {
    let current = round_brilliant();
    let (design, label, offer) = pick_before(&current, None, Reference::Original);
    assert_eq!(design, current);
    assert_eq!(label, "Current Design");
    assert!(offer.original_label.is_none());
    assert_eq!(
        reference_options(&offer),
        vec!["Current Design".to_string()]
    );
}
