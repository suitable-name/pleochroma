//! Tests for [`super::parse_tier_form`]/[`super::parse_angle_only`].

use super::*;

/// Builds a [`TierFormFields`] for the tests below that only care about the
/// five text/enum fields -- `gear_teeth_abs` fixed at 96 (every test index
/// here is well within that range) and no imported meet/original notes to
/// carry through, keeping each call site down to the fields it actually
/// varies.
fn tier_form<'a>(
    angle: &'a str,
    constraint_kind: i32,
    constraint_text: &'a str,
    name: &'a str,
    indices: &'a str,
) -> TierFormFields<'a> {
    TierFormFields {
        angle,
        constraint_kind,
        constraint_text,
        name,
        indices,
        gear_teeth_abs: 96,
        imported_meet: None,
        original_notes: None,
        other_tier_names: Vec::new(),
    }
}

#[test]
fn a_form_error_carries_its_field() {
    use crate::loading::{ConcaveTierFormFields, parse_concave_tier_form};

    let angle = parse_tier_form(tier_form("abc", 2, "0.5", "T", "")).unwrap_err();
    assert_eq!(angle.field, FormField::Angle);
    assert_eq!(angle.message, "Angle 'abc' is not a number.");
    assert_eq!(angle.to_string(), "Angle 'abc' is not a number.");
    assert_eq!(String::from(angle), "Angle 'abc' is not a number.");
    let indices = parse_tier_form(tier_form("41", 2, "0.5", "T", "xyz")).unwrap_err();
    assert_eq!(indices.field, FormField::Indices);
    assert_eq!(indices.message, "Index 'xyz' is not a number.");
    let fields = ConcaveTierFormFields {
        angle_deg: "41".into(),
        tool: "CYL".into(),
        indices: "0".into(),
        diameter_ratio: "1".into(),
        y: "50".into(),
        ..ConcaveTierFormFields::default()
    };
    let displacement = parse_concave_tier_form(&fields, 96).unwrap_err();
    assert_eq!(displacement.field, FormField::Y);
    assert_eq!(
        displacement.message,
        "Position Y must be at most 10 in either direction."
    );
}

#[test]
fn parse_angle_only_accepts_a_well_formed_number() {
    assert_eq!(parse_angle_only(" -41.0 ").unwrap(), -41.0);
    assert_eq!(parse_angle_only("0").unwrap(), 0.0);
}

#[test]
fn parse_angle_only_rejects_non_numeric_and_non_finite_text() {
    assert!(parse_angle_only("not-a-number").is_err());
    assert!(parse_angle_only("NaN").is_err());
    assert!(parse_angle_only("inf").is_err());
    assert!(parse_angle_only("").is_err());
}

#[test]
fn parse_angle_only_accepts_exactly_90_either_sign() {
    assert_eq!(parse_angle_only("90").unwrap(), 90.0);
    assert_eq!(parse_angle_only("-90").unwrap(), -90.0);
}

#[test]
fn parse_angle_only_rejects_a_magnitude_over_90() {
    let err = parse_angle_only("90.01").unwrap_err();
    assert!(err.message.contains("90"));
    let err = parse_angle_only("-410").unwrap_err();
    assert!(err.message.contains("90"));
}

#[test]
fn parse_tier_form_accepts_a_well_formed_scale_reference_row() {
    let tier = parse_tier_form(TierFormFields {
        angle: "-41.0",
        constraint_kind: 2,
        constraint_text: "0.65",
        name: " P1 ",
        indices: "0, 24, 48, 72",
        gear_teeth_abs: 96,
        imported_meet: None,
        original_notes: None,
        other_tier_names: Vec::new(),
    })
    .unwrap();
    assert_eq!(tier.angle_deg, -41.0);
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.65));
    assert_eq!(tier.name, "P1");
    assert_eq!(tier.indices, vec![0.0, 24.0, 48.0, 72.0]);
}

#[test]
fn parse_tier_form_carries_the_files_original_note_through_an_edit() {
    let tier = parse_tier_form(TierFormFields {
        angle: "-41.0",
        constraint_kind: 2,
        constraint_text: "0.65",
        name: "P1",
        indices: "0, 24",
        gear_teeth_abs: 96,
        imported_meet: None,
        original_notes: Some("Cut to TCP".to_string()),
        other_tier_names: Vec::new(),
    })
    .unwrap();
    assert_eq!(tier.original_notes.as_deref(), Some("Cut to TCP"));
}

#[test]
fn parse_tier_form_accepts_an_empty_index_list() {
    let tier = parse_tier_form(tier_form("0.0", 2, "0.32", "T", "")).unwrap();
    assert_eq!(tier.indices, [] as [f64; 0]);
}

#[test]
fn parse_tier_form_splits_on_comma_space_and_semicolon() {
    let tier = parse_tier_form(tier_form("10", 2, "0.5", "G", "1, 2 3;4")).unwrap();
    assert_eq!(tier.indices, vec![1.0, 2.0, 3.0, 4.0]);
}

#[test]
fn commas_still_separate_index_positions_and_meet_names() {
    assert_eq!(parse_index_list("1,2", 96), Ok(vec![1.0, 2.0]));
    let tier = parse_tier_form(tier_form("41", 1, "P1,2", "C", "1,2")).unwrap();
    assert_eq!(tier.indices, [1.0, 2.0]);
    assert_eq!(
        tier.constraint,
        MeetConstraint::MeetNamed(vec!["P1".into(), "2".into()])
    );
}

#[test]
fn a_decimal_correction_keeps_the_target_units() {
    let error = parse_tier_target(5, "50.0 + 2,5 %").unwrap_err();
    assert_eq!(error.field, FormField::Constraint);
    assert_eq!(
        error.message,
        "Table width '50.0 + 2,5 %' uses a comma as the decimal mark: type 50.0 + 2.5 %."
    );

    for (input, target) in [
        ("2,5", TierTarget::TableWidthMm(2.5)),
        ("2,5%", TierTarget::TableWidthRatio(0.025)),
        ("50 + 2,5 %", TierTarget::TableWidthRatio(0.525)),
    ] {
        assert_eq!(parse_tier_target(5, input), Ok(Some(target)));
    }
}

#[test]
fn the_index_list_reads_plain_numbers_only() {
    assert_eq!(
        parse_index_list("96/8", 96).unwrap_err(),
        "Index '96/8' is not a number."
    );
    assert_eq!(parse_index_list("12", 96), Ok(vec![12.0]));
    for text in ["1/2:1:3", "0:2/2:3", "0:1:6/2", "12/2 x8"] {
        assert!(parse_index_list(text, 96).is_err(), "{text}");
    }
}

// --- Shorthand index entry ---

#[test]
fn a_fold_count_above_the_tooth_count_is_refused_before_it_is_expanded() {
    for (base, suffix, message) in [
        (
            "0",
            "x99999999",
            "Index shorthand '0 x99999999' asks for 99999999 positions, but this gear has only 96 teeth.",
        ),
        (
            "12",
            "x4294967295",
            "Index shorthand '12 x4294967295' asks for 4294967295 positions, but this gear has only 96 teeth.",
        ),
    ] {
        // The helper is the gate to the expansion loop. It produces no count
        // for either token, even before the first position is requested.
        assert_eq!(
            indices::validated_fold_count(base, suffix, 96, MAX_INDEX_LIST_LEN).unwrap_err(),
            message
        );
        assert_eq!(
            parse_index_list(&format!("{base} {suffix}"), 96).unwrap_err(),
            message
        );
        let text = format!("{base} {suffix}");
        let error = parse_tier_form(tier_form("10", 2, "0.5", "G", &text)).unwrap_err();
        assert_eq!(error.field, FormField::Indices);
        assert_eq!(error.message, message);
    }
    assert_eq!(
        indices::validated_fold_count("0", "x96", 96, 96).unwrap(),
        Some(96)
    );
    assert!(indices::validated_fold_count("0", "x96", 96, 95).is_err());
    assert_eq!(parse_index_list("0 x96", 96).unwrap().len(), 96);
    assert_eq!(
        parse_index_list("0 x0", 96).unwrap_err(),
        "Index 'x0' is not a number."
    );
}

#[test]
fn the_index_list_is_capped_at_the_largest_gear() {
    use pleochroma_formats::asc::AscParseError;

    assert_eq!(
        MAX_INDEX_LIST_LEN,
        usize::try_from(AscParseError::MAX_GEAR_TEETH).unwrap()
    );
    assert_eq!(crate::loading::MAX_INDEX_LIST_LEN, 720);
    assert_eq!(parse_index_list("0:1:720", 720).unwrap().len(), 720);
    let error = parse_index_list("0:1:720, 0.5", 720).unwrap_err();
    assert_eq!(
        error,
        "Index list '0.5' is longer than 720 positions; a tier takes at most 720."
    );
    let form = tier_form("10", 2, "0.5", "G", "0:1:720, 0.5");
    let refusal = parse_tier_form(TierFormFields {
        gear_teeth_abs: 720,
        ..form
    })
    .unwrap_err();
    assert_eq!(refusal.field, FormField::Indices);
    assert_eq!(refusal.message, error);

    let plain = (0..720)
        .map(|k| k.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(parse_index_list(&plain, 720).unwrap().len(), 720);
    assert_eq!(
        parse_index_list(&format!("{plain} 0.5"), 720).unwrap_err(),
        error
    );
}

#[test]
fn a_repeat_across_the_wrap_is_found_by_the_sorted_check() {
    for text in [
        "0.0004, 95.9997",
        "48, 0.0004, 95.9997",
        "48, 95.9997, 0.0004",
        "96, 0",
        "0, 96",
    ] {
        assert!(
            parse_index_list(text, 96)
                .unwrap_err()
                .contains("listed more than once")
        );
    }
}

fn assert_positions(text: &str, expected: &[f64]) {
    let actual = parse_index_list(text, 96).unwrap();
    assert_eq!(actual.len(), expected.len(), "{text}: {actual:?}");
    for (value, wanted) in actual.iter().zip(expected) {
        assert!(
            (value - wanted).abs() < 1e-12,
            "{text}: {value} differs from {wanted}"
        );
    }
}

#[test]
fn a_fractional_step_gives_exactly_the_values_before_stop() {
    assert_positions(
        "0:0.1:1",
        &[0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9],
    );
    let tenths = parse_index_list("0:0.1:1", 96).unwrap();
    // Even with a correct length, repeated additions lose a bit here.
    assert_eq!(tenths[9].to_bits(), 0.9_f64.to_bits());
    let orbit = parse_index_list("0:9.6:96", 96).unwrap();
    assert_eq!(orbit.len(), 10);
    assert!(orbit.iter().all(|v| (v - 96.0).abs() > INDEX_TOLERANCE));
    assert_positions("12 x5", &[12.0, 31.2, 50.4, 69.6, 88.8]);
}

#[test]
fn the_exclusive_decimal_stop_distinguishes_adjacent_values_in_both_directions() {
    assert_positions("0.1:0.7:2.2", &[0.1, 0.8, 1.5]);
    assert_positions("0.1:0.7:2.2000000000000006", &[0.1, 0.8, 1.5, 2.2]);
    assert_positions("2.2:-0.7:0.1", &[2.2, 1.5, 0.8]);
    assert_positions("2.2:-0.7:0.09999999999999999", &[2.2, 1.5, 0.8, 0.1]);
    assert_positions("1e-1:+7E-1:22e-1", &[0.1, 0.8, 1.5]);
    assert_positions(
        ".1:.7:2.2000000000000000000000000000000000000001",
        &[0.1, 0.8, 1.5, 2.2],
    );
    assert_positions("1:1:0, 1:-1:2, 1:1:1", &[]);
}

#[test]
fn sequences_stop_before_wrapping_and_preserve_fractional_positions() {
    assert_positions("95.5:0.75:97.75", &[95.5, 0.25, 1.0]);
    assert_positions("0.4:-0.7:-1.7", &[0.4, 95.7, 95.0]);
    assert_positions("0.3:-0.1:-0.1", &[0.3, 0.2, 0.1, 0.0]);
    assert_positions("0:5e-324:5e-324", &[0.0]);
    assert_positions("0e999999999:1e308:1e308", &[0.0]);
}

#[test]
fn a_sequence_value_just_below_the_gear_count_repeats_zero() {
    assert!(
        parse_index_list("0, 95.9999", 96)
            .unwrap_err()
            .contains("more than once")
    );
    assert!(
        parse_index_list("0, 95.9999:1:96", 96)
            .unwrap_err()
            .contains("more than once")
    );
}

#[test]
fn a_sequence_longer_than_the_cap_is_refused_not_cut() {
    let message =
        "Index sequence '0:0.001:96' gives more than 720 positions; a tier takes at most 720.";
    assert_eq!(parse_index_list("0:0.001:96", 96).unwrap_err(), message);
    let error = parse_tier_form(tier_form("10", 2, "0.5", "G", "0:0.001:96")).unwrap_err();
    assert_eq!(error.message, message);
    assert_eq!(error.field, FormField::Indices);
}

#[test]
fn positions_within_the_orbit_tolerance_are_one_tooth() {
    for text in [
        "12, 12.0000001",
        "0, 0.001",
        "40, 12, 30, 12.0005",
        "40, 12, 30, 29.9995",
    ] {
        assert!(
            parse_index_list(text, 96)
                .unwrap_err()
                .contains("listed more than once")
        );
    }
    let outside = 0.001_f64.next_up();
    assert_eq!(
        parse_index_list(&format!("0, {outside}"), 96).unwrap(),
        [0.0, outside]
    );
    assert_eq!(
        parse_index_list(&format!("96, 7, {outside}"), 96).unwrap(),
        [96.0, 7.0, outside]
    );
    assert!(non_integral_index_warning(&[12.0005, 0.001]).is_none());
    assert!(non_integral_index_warning(&[outside]).is_some());
    assert!(non_integral_index_warning(&[12.5]).is_some());
}

#[test]
fn ring_gap_takes_the_shorter_way_round() {
    use indices::ring_gap;

    assert_eq!(ring_gap(1.0, 95.0, 96.0), 2.0);
    assert_eq!(ring_gap(0.0, 96.0, 96.0), 0.0);
    assert!((ring_gap(95.9997, 0.0004, 96.0) - 0.0007).abs() < 1e-12);
    assert_eq!(ring_gap(1.0, 95.0, 0.0), 94.0);
    assert_eq!(ring_gap(1.0, 95.0, -96.0), 94.0);
}

#[test]
fn parse_tier_form_expands_a_colon_sequence() {
    let tier = parse_tier_form(tier_form("10", 2, "0.5", "G", "0:12:96")).unwrap();
    assert_eq!(
        tier.indices,
        vec![0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0]
    );
}

#[test]
fn parse_tier_form_colon_sequence_can_be_combined_with_other_tokens() {
    let tier = parse_tier_form(tier_form("10", 2, "0.5", "G", "0:24:96, 6")).unwrap();
    assert_eq!(tier.indices, vec![0.0, 24.0, 48.0, 72.0, 6.0]);
}

#[test]
fn a_colon_sequence_that_runs_past_the_gear_wraps_onto_real_teeth() {
    let tier = parse_tier_form(tier_form("10", 2, "0.5", "G", "0:200:500")).unwrap();
    assert_eq!(tier.indices, [0.0, 8.0, 16.0]);
}

#[test]
fn a_colon_sequence_value_that_repeats_is_reported() {
    let err = parse_tier_form(tier_form("10", 2, "0.5", "G", "0:48:192")).unwrap_err();
    assert!(err.message.contains("0 (from '0:48:192')"), "{err}");
    assert!(err.message.contains("more than once"), "{err}");
}

#[test]
fn parse_tier_form_expands_the_orbit_shorthand() {
    let tier = parse_tier_form(tier_form("10", 2, "0.5", "G", "12 x8")).unwrap();
    assert_eq!(
        tier.indices,
        vec![12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0, 0.0]
    );
}

#[test]
fn parse_tier_form_orbit_shorthand_accepts_uppercase_x() {
    let tier = parse_tier_form(tier_form("10", 2, "0.5", "G", "0 X4")).unwrap();
    assert_eq!(tier.indices, vec![0.0, 24.0, 48.0, 72.0]);
}

#[test]
fn parse_tier_form_orbit_shorthand_can_be_combined_with_other_tokens() {
    let tier = parse_tier_form(tier_form("10", 2, "0.5", "G", "6, 0 x4")).unwrap();
    assert_eq!(tier.indices, vec![6.0, 0.0, 24.0, 48.0, 72.0]);
}

#[test]
fn parse_tier_form_orbit_shorthand_duplicate_with_a_prior_token_is_rejected() {
    let err = parse_tier_form(tier_form("10", 2, "0.5", "G", "0, 0 x4")).unwrap_err();
    assert!(err.message.contains("more than once"));
}

#[test]
fn parse_tier_form_a_lone_x_token_is_not_mistaken_for_shorthand() {
    // No preceding numeric token -- "x8" alone must fall through to the
    // ordinary "not a number" error, not panic or silently vanish.
    let err = parse_tier_form(tier_form("10", 2, "0.5", "G", "x8")).unwrap_err();
    assert!(err.message.contains("Index 'x8' is not a number."));
}

#[test]
fn a_token_with_one_colon_is_not_a_sequence() {
    let err = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "12:24")).unwrap_err();
    assert_eq!(err.message, "Index '12:24' is not a number.");
}

#[test]
fn parse_tier_form_rejects_a_non_numeric_angle() {
    let err = parse_tier_form(tier_form("not-a-number", 2, "0.5", "T", "")).unwrap_err();
    assert!(err.message.contains("Angle"));
}

#[test]
fn parse_tier_form_rejects_a_magnitude_over_90() {
    let err = parse_tier_form(tier_form("95.0", 2, "0.5", "T", "")).unwrap_err();
    assert!(err.message.contains("exceeds 90"));
}

#[test]
fn the_over_90_message_reads_a_signed_entry_as_a_positive_angle() {
    let pavilion = parse_tier_form(tier_form("-95.5", 2, "0.5", "T", "")).unwrap_err();
    let crown = parse_tier_form(tier_form("95.5", 2, "0.5", "T", "")).unwrap_err();
    assert!(
        pavilion
            .message
            .starts_with("Angle 95.50\u{b0} exceeds 90\u{b0}"),
        "{pavilion}"
    );
    assert_eq!(pavilion, crown);
}

#[test]
fn parse_tier_form_accepts_exactly_90() {
    assert!(parse_tier_form(tier_form("90.0", 2, "0.5", "T", "")).is_ok());
    assert!(parse_tier_form(tier_form("-90.0", 2, "0.5", "T", "")).is_ok());
}

#[test]
fn parse_tier_form_rejects_a_name_another_tier_already_holds() {
    let mut form = tier_form("30.0", 2, "0.5", "P1", "");
    form.other_tier_names = vec!["P1".to_string()];
    let err = parse_tier_form(form).unwrap_err();
    assert_eq!(err.field, FormField::Name);
    assert_eq!(
        err.message,
        "Another tier is already named 'P1' -- facet names must be unique so \
         meet constraints resolve to the right tier."
    );
}

#[test]
fn parse_tier_form_name_collision_check_is_case_insensitive() {
    let mut form = tier_form("30.0", 2, "0.5", "p1", "");
    form.other_tier_names = vec!["P1".to_string()];
    assert!(parse_tier_form(form).is_err());
}

#[test]
fn a_padded_token_still_collides() {
    let mut form = tier_form("30", 2, "0.5", "P1 / P2", "");
    form.other_tier_names = vec!["P2".to_owned()];
    let err = parse_tier_form(form).unwrap_err();
    assert!(err.message.contains("'P2'"), "{err}");
}

#[test]
fn the_tier_name_is_stored_with_trimmed_tokens() {
    let tier = parse_tier_form(tier_form("30", 2, "0.5", " P1 / P2 ", "")).unwrap();
    assert_eq!(tier.name, "P1/P2");
    assert_eq!(tier.names(), ["P1", "P2"]);

    for (input, expected) in [
        ("P1/", "P1"),
        ("/  Main  Cut /// p2 /", "Main  Cut/p2"),
        (" \t ", ""),
        ("/ /", ""),
    ] {
        let tier = parse_tier_form(tier_form("30", 2, "0.5", input, "")).unwrap();
        assert_eq!(tier.name, expected, "input: {input:?}");
    }
}

#[test]
fn a_stored_legacy_tier_reserves_its_trimmed_aliases() {
    let legacy = "  Main Cut // p2 / ";
    let mut session = crate::test_support::brilliant_session();
    session.design.tiers[0].name = legacy.to_owned();
    session.design.tiers[1].name = "/".to_owned();
    let mut form = tier_form("30", 2, "0.5", "Other/P2", "");
    form.other_tier_names = session
        .design
        .tiers
        .iter()
        .map(|tier| tier.name.clone())
        .collect();

    let err = parse_tier_form(form).unwrap_err();
    assert!(err.message.contains("'p2'"), "{err}");
    assert_eq!(session.design.tiers[0].name, legacy);
    assert_eq!(session.design.tiers[1].name, "/");
}

#[test]
fn an_adopted_meet_resolves_a_saved_form_alias() {
    use crate::{
        test_support::{LOWER_GIRDLE, PAVILION_MAIN, brilliant_session, named},
        tier_save::{other_tier_names_excluding, tier_save_edit},
    };

    let mut session = brilliant_session();
    let mut form = tier_form("-41", 2, "0.67", " Pavilion Main / Main Alias / ", "0 x8");
    let index = i32::try_from(PAVILION_MAIN).unwrap();
    form.other_tier_names = other_tier_names_excluding(&session.design, index);
    let parsed = parse_tier_form(form).unwrap();
    let (_, edit) = tier_save_edit(&session.design, index, parsed, None).unwrap();
    session.apply(edit).unwrap();

    let meet = named(&["Main Alias"]);
    session.design.tiers[LOWER_GIRDLE].imported_meet = Some(meet.clone());
    assert_eq!(
        session.design.tiers[PAVILION_MAIN].name,
        "Pavilion Main/Main Alias"
    );
    assert!(session.adopt_imported_meet(LOWER_GIRDLE).unwrap());
    let adopted = &session.design.tiers[LOWER_GIRDLE];
    assert_eq!(adopted.constraint, meet);
    assert_eq!(
        adopted.meet_target_indices(&session.design.tiers),
        [PAVILION_MAIN]
    );
}

#[test]
fn parse_tier_form_allows_a_name_no_other_tier_holds() {
    let mut form = tier_form("30.0", 2, "0.5", "P1", "");
    form.other_tier_names = vec!["G1".to_string(), "C1".to_string()];
    assert!(parse_tier_form(form).is_ok());
}

#[test]
fn parse_tier_form_rejects_a_non_numeric_index() {
    let err = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "1, x, 3")).unwrap_err();
    assert!(err.message.contains("Index"));
}

#[test]
fn parse_tier_form_rejects_non_finite_values() {
    assert!(parse_tier_form(tier_form("NaN", 2, "0.5", "T", "")).is_err());
    assert!(parse_tier_form(tier_form("0.0", 2, "inf", "T", "")).is_err());
}

#[test]
fn parse_tier_form_rejects_a_non_finite_index() {
    let err = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "1, NaN, 3")).unwrap_err();
    assert!(err.message.contains("Index"));
    assert!(err.message.contains("finite"));
}

#[test]
fn parse_tier_form_accepts_the_gears_tooth_count_as_a_valid_index() {
    // 96 on a 96-tooth gear is the same position as 0: valid, and kept as typed.
    let tier = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "96, 16, 32")).unwrap();
    assert_eq!(tier.indices, vec![96.0, 16.0, 32.0]);
    let tier = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "1, 96")).unwrap();
    assert_eq!(tier.indices, vec![1.0, 96.0]);
}

#[test]
fn parse_tier_form_rejects_an_index_past_the_gears_tooth_count() {
    let err = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "1, 97")).unwrap_err();
    assert!(err.message.contains("'97'"));
    assert!(
        err.message
            .contains("Indices run from 0 to 96 on this gear.")
    );
    assert_eq!(err.field, FormField::Indices);
    // Just past the closing value is off the gear as well.
    assert!(parse_tier_form(tier_form("0.0", 2, "0.5", "T", "96.5")).is_err());
}

#[test]
fn parse_tier_form_treats_zero_and_the_tooth_count_as_the_same_position() {
    let err = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "0, 96")).unwrap_err();
    assert!(err.message.contains("'96'"));
    assert!(err.message.contains("more than once"));
    let err = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "96, 0")).unwrap_err();
    assert!(err.message.contains("'0'"));
    assert!(err.message.contains("more than once"));
}

#[test]
fn parse_tier_form_shorthand_that_wraps_onto_zero_collides_with_a_typed_tooth_count() {
    // "96 x4" expands to 96 (stored as 0 after the wrap), 24, 48, 72, so a later "0" repeats it.
    let tier = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "96 x4")).unwrap();
    assert_eq!(tier.indices, vec![0.0, 24.0, 48.0, 72.0]);
    let err = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "96 x4, 0")).unwrap_err();
    assert!(err.message.contains("more than once"));
}

#[test]
fn parse_tier_form_rejects_a_negative_index() {
    let err = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "-1")).unwrap_err();
    assert!(err.message.contains("-1"));
    assert!(
        err.message
            .contains("Indices run from 0 to 96 on this gear.")
    );
}

#[test]
fn parse_tier_form_shorthand_that_runs_past_the_gear_wraps_onto_real_teeth() {
    // 96 lands on the closing tooth and wraps to 0; the rest keep counting on from there.
    let tier = parse_tier_form(tier_form("10", 2, "0.5", "G", "84:6:120")).unwrap();
    assert_eq!(tier.indices, vec![84.0, 90.0, 0.0, 6.0, 12.0, 18.0]);
}

#[test]
fn parse_index_list_accepts_the_tooth_count_on_any_gear() {
    assert_eq!(parse_index_list("64, 8", 64).unwrap(), vec![64.0, 8.0]);
    assert!(parse_index_list("65", 64).is_err());
    // A gear of zero teeth has only position 0.
    assert_eq!(parse_index_list("0", 0).unwrap(), vec![0.0]);
    assert!(parse_index_list("1", 0).is_err());
}

#[test]
fn parse_tier_form_rejects_a_duplicate_index() {
    let err = parse_tier_form(tier_form("0.0", 2, "0.5", "T", "24, 48, 24")).unwrap_err();
    assert!(err.message.contains("24"));
    assert!(err.message.contains("more than once"));
}

#[test]
fn parse_tier_form_kind_zero_is_meet_existing_and_ignores_the_text_field() {
    let tier = parse_tier_form(tier_form("30.0", 0, "this text is ignored", "C1", "")).unwrap();
    assert_eq!(tier.constraint, MeetConstraint::MeetExisting);
}

#[test]
fn parse_tier_form_kind_one_splits_named_facets_on_comma() {
    let tier = parse_tier_form(tier_form("30.0", 1, "P1, P2 , G1", "C1", "")).unwrap();
    assert_eq!(
        tier.constraint,
        MeetConstraint::MeetNamed(vec!["P1".to_string(), "P2".to_string(), "G1".to_string()])
    );
}

#[test]
fn parse_tier_form_kind_one_rejects_an_empty_name_list() {
    let err = parse_tier_form(tier_form("30.0", 1, "  , ", "C1", "")).unwrap_err();
    assert_eq!(err.field, FormField::Constraint);
    assert_eq!(err.message, "\"Meet named\" needs at least one facet name.");
}

#[test]
fn parse_tier_form_rejects_an_unknown_constraint_kind() {
    // `3` to `6` are the target kinds (see
    // `parse_tier_form_kinds_three_to_six_use_a_scale_reference_placeholder` below), so `8`
    // is an unrecognized kind (`7` is pinned by the identity pins and stays unknown too).
    let err = parse_tier_form(tier_form("30.0", 8, "", "C1", "")).unwrap_err();
    assert!(err.message.contains('8'));
    let err = parse_tier_form(tier_form("30.0", 7, "", "C1", "")).unwrap_err();
    assert_eq!(err.field, FormField::Constraint);
    assert_eq!(err.message, "Unknown constraint kind 7.");
}

#[test]
fn a_scale_reference_must_be_positive_on_a_sloped_tier() {
    for angle in ["41", "-41", "0.00000000001", "-0.00000000001", "0.0", "-0"] {
        let horizontal = matches!(angle, "0.0" | "-0");
        for text in ["-0.65", "-0.3", "0", "-0", "1 - 1", "1 - 2"] {
            let result = parse_tier_form(tier_form(angle, 2, text, "T", ""));
            if horizontal && matches!(text, "0" | "-0" | "1 - 1") {
                assert_eq!(
                    result.unwrap().constraint,
                    MeetConstraint::ScaleReference(0.0)
                );
            } else {
                let error = result.unwrap_err();
                assert_eq!(error.field, FormField::Constraint);
                assert_eq!(error.message, "Scale reference must be a positive number.");
            }
        }
        let tier = parse_tier_form(tier_form(angle, 2, "1 / 4", "T", "")).unwrap();
        assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.25));
        for text in ["inf", "-inf", "NaN"] {
            let error = parse_tier_form(tier_form(angle, 2, text, "T", "")).unwrap_err();
            assert_eq!(error.field, FormField::Constraint);
            assert_eq!(error.message, "Scale reference must be a finite number.");
        }
    }
}

#[test]
fn parse_tier_form_kinds_three_to_six_use_a_scale_reference_placeholder() {
    // The real value lives in the `TierTarget` `parse_tier_target`
    // returns, never in the `ConstraintTier` itself -- see both functions' own
    // doc comments for why `Design::resolved_meet_tier_inputs` always
    // overwrites this placeholder before solving.
    for angle in ["30.0", "-30.0"] {
        for kind in 3..=6 {
            for text in ["3.2", "0", "-1"] {
                let tier = parse_tier_form(tier_form(angle, kind, text, "T", "")).unwrap();
                assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.0));
            }
        }
    }
    let tier = parse_tier_form(tier_form("30.0", 6, "", "T", "")).unwrap();
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.0));
}
