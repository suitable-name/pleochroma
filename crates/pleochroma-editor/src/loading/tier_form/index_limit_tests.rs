//! Boundaries of the tier form's index shorthands.

use super::{
    FormField, MAX_INDEX_LIST_LEN, TierFormFields, indices, parse_index_list, parse_tier_form,
};

fn assert_indices_error(text: &str, gear_teeth_abs: u32, message: &str) {
    let error = parse_tier_form(TierFormFields {
        angle: "41",
        constraint_kind: 0,
        constraint_text: "",
        name: "T",
        indices: text,
        gear_teeth_abs,
        imported_meet: None,
        original_notes: None,
        other_tier_names: Vec::new(),
    })
    .unwrap_err();
    assert_eq!(error.field, FormField::Indices);
    assert_eq!(error.message, message);
}

#[test]
fn mixed_entries_share_one_limit_in_any_order() {
    let values = parse_index_list("0:1:717, 718.5, 719.25 x2", 720).unwrap();
    assert_eq!(values.len(), 720);
    assert_eq!(&values[717..], &[718.5, 719.25, 359.25]);
    for (text, label) in [
        ("0:1:718, 718.5, 719.25 x2", "719.25 x2"),
        ("718.5, 719.25 x2, 0:1:718", "0:1:718"),
        ("719.25 x2, 0:1:718, 718.5", "718.5"),
    ] {
        assert_eq!(
            parse_index_list(text, 720).unwrap_err(),
            format!("Index list '{label}' is longer than 720 positions; a tier takes at most 720.")
        );
    }
}

#[test]
fn a_missing_or_huge_gear_cannot_bypass_the_orbit_limit() {
    for gear in [0, u32::MAX] {
        for suffix in ["x721", "x4294967295"] {
            let error =
                indices::validated_fold_count("0", suffix, gear, MAX_INDEX_LIST_LEN).unwrap_err();
            assert!(error.contains("longer than 720"));
            assert_eq!(
                parse_index_list(&format!("0 {suffix}"), gear).unwrap_err(),
                error
            );
        }
    }
    assert_eq!(parse_index_list("0 x2", 0).unwrap(), [0.0]);
    assert!(
        parse_index_list("1 x2", 0)
            .unwrap_err()
            .contains("off the gear")
    );
    assert_eq!(parse_index_list("0 x720", u32::MAX).unwrap().len(), 720);
}

#[test]
fn the_721st_term_is_checked_before_any_sequence_duplicates() {
    assert_eq!(parse_index_list("720:-1:0", 720).unwrap().len(), 720);
    assert_eq!(parse_index_list("0:0.1:72", 96).unwrap().len(), 720);
    for token in [
        "0:1:721",
        "720:-1:-1",
        "0:0.1:72.00000000000001",
        "1:5e-324:2",
        "0:-1e-200:-1",
    ] {
        assert_eq!(
            parse_index_list(token, 720).unwrap_err(),
            format!(
                "Index sequence '{token}' gives more than 720 positions; a tier takes at most 720."
            )
        );
    }
}

#[test]
fn a_malformed_sequence_keeps_the_ordinary_token_error() {
    for token in [
        "1:2", "1:2:3:4", "0:0:1", "0:-0:1", "0:inf:1", "NaN:1:2", "1:2:-inf",
    ] {
        assert_eq!(
            parse_index_list(token, 96).unwrap_err(),
            format!("Index '{token}' is not a number.")
        );
    }
}

#[test]
fn digit_only_orbits_are_checked_even_when_the_count_overflows() {
    for (digits, shown) in [
        ("4294967296", "0 x0004294967296"),
        (
            "9999999999999999999999999999999999999999",
            "0 x0009999999999999999999999999999999999...",
        ),
    ] {
        let suffix = format!("x000{digits}");
        for gear in [96, u32::MAX] {
            let error = parse_index_list(&format!("0 0 {suffix}"), gear).unwrap_err();
            assert_eq!(
                error,
                format!(
                    "Index shorthand '{shown}' asks for {digits} positions, \
                     but this gear has only {gear} teeth."
                )
            );
            assert_indices_error(&format!("0 0 {suffix}"), gear, &error);
        }
        let error = parse_index_list(&format!("0 0 {suffix}"), 0).unwrap_err();
        assert_eq!(
            error,
            format!("Index list '{shown}' is longer than 720 positions; a tier takes at most 720.")
        );
    }
    assert_eq!(
        parse_index_list("0 x00000000000000000000000000000000000004", 96).unwrap(),
        [0.0, 24.0, 48.0, 72.0]
    );
    assert!(
        parse_index_list("0 x0000", 96)
            .unwrap_err()
            .contains("not a number")
    );
}

#[test]
fn nonzero_decimals_that_round_to_zero_still_govern_the_sequence_length() {
    for text in [
        "0:1:1e-999",
        "0:-1:-1e-999",
        "-1e-999:1:0",
        "1e-999:-1:0",
        "0:1e-999:1e-999",
        "0:-1e-999:-1e-999",
        "0:1:1e-999999999",
        "0e999999999:-1:-5e-324",
    ] {
        assert_eq!(parse_index_list(text, 96).unwrap(), [0.0], "{text}");
    }
    for text in ["0:1e-999:1", "0:-1e-999:-1"] {
        let error = parse_index_list(text, 96).unwrap_err();
        assert!(error.contains("more than 720 positions"), "{error}");
    }
    let error = parse_index_list("0:1:1e-999999999999999999999999", 96).unwrap_err();
    assert!(error.contains("exponent"), "{error}");
    assert_indices_error("0:1:1e-999999999999999999999999", 96, &error);
}

#[test]
fn long_index_echoes_are_bounded_without_changing_the_numbers_read() {
    let forty = "界".repeat(40);
    assert_indices_error(
        &format!(" {forty} "),
        96,
        &format!("Index '{forty}' is not a number."),
    );
    assert_indices_error(
        &format!("{forty}é"),
        96,
        &format!("Index '{forty}...' is not a number."),
    );

    let zeros = "0".repeat(40);
    assert_eq!(parse_index_list(&format!("{zeros}42"), 96).unwrap(), [42.0]);
    assert_indices_error(
        &format!("{zeros}97"),
        96,
        &format!("Index '{zeros}...' is off the gear. Indices run from 0 to 96 on this gear."),
    );
    assert_indices_error(
        &format!("{zeros}:1:721"),
        96,
        &format!(
            "Index sequence '{zeros}...' gives more than 720 positions; a tier takes at most 720."
        ),
    );
    for text in [format!("0 {zeros}:1:12"), format!("0 {zeros} x4")] {
        assert_indices_error(
            &text,
            96,
            &format!("Index '0 (from '{zeros}...')' is listed more than once."),
        );
    }
    assert_indices_error(
        &format!("0 x{}", "9".repeat(1000)),
        96,
        &format!(
            "Index shorthand '0 x{}...' asks for more positions than the 96 teeth on this gear.",
            "9".repeat(37)
        ),
    );
}
