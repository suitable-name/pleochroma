//! Header-field validation: rejecting a zero gear-tooth count, an invalid
//! mirror flag, missing/non-numeric required fields, and accepting a
//! whole-number field written as a decimal.

use super::super::{AscParseError, parse_asc};

#[test]
fn rejects_a_zero_gear_tooth_count_on_the_g_line() {
    let content = "GemCad 5.0\n\
                    g 0 0.0\n\
                    y 1 n\n\
                    I 1.72\n\
                    a -90.00 1.0 0\n";
    let err = parse_asc(content).unwrap_err();
    assert!(
        matches!(err, AscParseError::GearTeethZero { line: 2 }),
        "{err:?}"
    );
}

/// The bare-gear-line fallback applies the same zero-tooth check as the `g` line, so
/// a zero count is never accepted as a gear.
#[test]
fn rejects_a_zero_gear_tooth_count_on_a_bare_gear_line() {
    let content = "GemCad 5.0\n\
                    0 0.0\n\
                    y 1 n\n\
                    I 1.72\n\
                    a -90.00 1.0 0\n";
    // The bare line fails to register as a gear line at all (leniently ignored),
    // so parsing fails later for a plain missing 'g' header, not GearTeethZero --
    // either way, gear 0 must never be accepted.
    let err = parse_asc(content).unwrap_err();
    assert!(matches!(err, AscParseError::MissingGearLine), "{err:?}");
}

#[test]
fn mirror_flag_accepts_y_and_n_case_insensitively() {
    for (flag, expected) in [("y", true), ("Y", true), ("n", false), ("N", false)] {
        let content = format!(
            "GemCad 5.0\n\
             g 96 0.0\n\
             y 1 {flag}\n\
             I 1.72\n\
             a -90.00 1.0 0\n"
        );
        let schedule = parse_asc(&content).expect("y/n must parse regardless of case");
        assert_eq!(schedule.mirror, expected, "flag {flag:?}");
    }
}

#[test]
fn mirror_flag_rejects_anything_other_than_y_or_n() {
    let content = "GemCad 5.0\n\
                    g 96 0.0\n\
                    y 1 yes\n\
                    I 1.72\n\
                    a -90.00 1.0 0\n";
    let err = parse_asc(content).unwrap_err();
    assert!(
        matches!(
            err,
            AscParseError::MirrorFlagInvalid { line: 3, ref token } if token == "yes"
        ),
        "{err:?}"
    );
}

#[test]
fn rejects_empty_input() {
    assert!(parse_asc("").is_err());
    assert!(parse_asc("   \n  \n").is_err());
}

#[test]
fn rejects_truncated_file_with_no_tiers() {
    let content = "GemCad 5.0\ng 96 0.0\ny 1 y\nI 1.54\nH Truncated design\n";
    let err = parse_asc(content).expect_err("a file with headers but no 'a' records must error");
    assert_eq!(err, AscParseError::NoTierRecords);
}

#[test]
fn rejects_missing_mast_field() {
    let content = "GemCad 5.0\ng 96 0.0\ny 1 y\nI 1.54\nH Test\na -41.000000\n";
    let err = parse_asc(content).expect_err("an 'a' record with no mast field must error");
    assert_eq!(
        err,
        AscParseError::TierRecordTooShort {
            line: 6,
            field_count: 1
        }
    );
}

#[test]
fn rejects_garbage_angle_field() {
    let content = "GemCad 5.0\ng 96 0.0\ny 1 y\nI 1.54\nH Test\na not-a-number 0.5 92 n P1\n";
    let err = parse_asc(content).expect_err("a non-numeric angle must error");
    assert!(
        matches!(
            err,
            AscParseError::AngleNotNumeric { line: 6, ref token } if token == "not-a-number"
        ),
        "{err:?}"
    );
}

#[test]
fn rejects_missing_gear_line() {
    let content = "GemCad 5.0\ny 1 y\nI 1.54\nH Test\na -41.000000 0.5 92 n P1\n";
    let err = parse_asc(content).expect_err("a missing 'g' line must error");
    assert_eq!(err, AscParseError::MissingGearLine);
}

#[test]
fn accepts_whole_number_gear_tooth_counts_written_as_plain_or_decimal() {
    let plain = "GemCad 5.0\ng 96 0.0\ny 1 y\nI 1.54\nH Test\na -41.000000 0.5 92 n P1\n";
    assert_eq!(
        parse_asc(plain)
            .expect("plain whole number must parse")
            .gear_teeth,
        96
    );

    let decimal = "GemCad 5.0\ng 96.0 0.0\ny 1 y\nI 1.54\nH Test\na -41.000000 0.5 92 n P1\n";
    assert_eq!(
        parse_asc(decimal)
            .expect("a decimal that is exactly whole must parse")
            .gear_teeth,
        96
    );
}

#[test]
fn rejects_fractional_gear_tooth_count_with_the_line_number_and_token() {
    // Line 2 (1-indexed): the 'g' line itself.
    let content = "GemCad 5.0\ng 96.5 0.0\ny 1 y\nI 1.54\nH Test\na -41.000000 0.5 92 n P1\n";
    let err = parse_asc(content).expect_err("a fractional gear tooth count must error");
    assert!(
        matches!(
            err,
            AscParseError::NotWholeNumber {
                line: 2,
                field: "gear tooth count",
                ref token,
                ..
            } if token == "96.5"
        ),
        "{err:?}"
    );
}

#[test]
fn accepts_whole_number_symmetry_order_written_as_decimal() {
    let content = "GemCad 5.0\ng 96 0.0\ny 6.0 y\nI 1.54\nH Test\na -41.000000 0.5 92 n P1\n";
    assert_eq!(
        parse_asc(content)
            .expect("a decimal symmetry order that is exactly whole must parse")
            .symmetry_order,
        6
    );
}

/// A symmetry order above the shared bound is a hostile file: a consumer walks one
/// orbit entry per step, so `y 4000000000 n` would ask for gigabytes.
#[test]
fn rejects_a_symmetry_order_above_the_shared_bound() {
    let bound = AscParseError::MAX_GEAR_TEETH;
    let header = |order: u32| {
        format!("GemCad 5.0\ng 96 0.0\ny {order} n\nI 1.54\nH Test\na -41.000000 0.5 92 n P1\n")
    };
    assert_eq!(
        parse_asc(&header(bound))
            .expect("the bound itself is accepted")
            .symmetry_order,
        bound
    );
    for order in [bound + 1, 4_000_000_000] {
        let err = parse_asc(&header(order)).expect_err("an order above the bound must error");
        assert_eq!(err, AscParseError::SymmetryOrderTooLarge { line: 3, order });
    }
}

#[test]
fn rejects_fractional_symmetry_order_with_the_line_number_and_token() {
    // Line 3 (1-indexed): the 'y' line itself.
    let content = "GemCad 5.0\ng 96 0.0\ny 6.5 y\nI 1.54\nH Test\na -41.000000 0.5 92 n P1\n";
    let err = parse_asc(content).expect_err("a fractional symmetry order must error");
    assert!(
        matches!(
            err,
            AscParseError::NotWholeNumber {
                line: 3,
                field: "symmetry order",
                ref token,
                ..
            } if token == "6.5"
        ),
        "{err:?}"
    );
}

#[test]
fn rejects_garbage_gear_index_offset_with_the_line_number_and_token() {
    // Line 2 (1-indexed): the 'g' line itself. Like the other numeric fields, it is an error.
    let content =
        "GemCad 5.0\ng 96 not-a-number\ny 1 y\nI 1.54\nH Test\na -41.000000 0.5 92 n P1\n";
    let err = parse_asc(content).expect_err("a non-numeric gear index offset must error");
    assert!(
        matches!(
            err,
            AscParseError::GearIndexOffsetNotNumeric { line: 2, ref token }
                if token == "not-a-number"
        ),
        "{err:?}"
    );
}

#[test]
fn rejects_missing_refractive_index_line() {
    let content = "GemCad 5.0\ng 96 0.0\ny 1 y\nH Test\na -41.000000 0.5 92 n P1\n";
    let err = parse_asc(content).expect_err("a missing 'I' line must error");
    assert_eq!(err, AscParseError::MissingRefractiveIndexLine);
}

/// The shared base of the one-line-replaced header error tests: `line` (1-based) of
/// `GemCad 5.0 / g 96 0.0 / y 1 y / I 1.54 / a 1 1` is swapped for `replacement`.
fn base_with_line(line: usize, replacement: &str) -> String {
    ["GemCad 5.0", "g 96 0.0", "y 1 y", "I 1.54", "a 1 1"]
        .iter()
        .enumerate()
        .map(|(i, &text)| if i + 1 == line { replacement } else { text })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// Each malformed record exercises a different line-bearing variant. Literal messages
/// also protect CLI diagnostics if the parser and its `Display` implementation change together.
#[test]
fn every_error_with_a_line_prints_it_once_in_front_of_its_message() {
    for (line, record, expected) in [
        (
            2,
            "g 96",
            "'g' (gear) line needs a tooth count and an index offset, got \"g 96\"",
        ),
        (2, "g x 0", "gear tooth count \"x\" is not numeric"),
        (
            2,
            "g 96 x",
            "gear index offset \"x\" is not a number of teeth",
        ),
        (
            2,
            "g 96.5 0",
            "gear tooth count \"96.5\" must be a whole number in range, got 96.5",
        ),
        (2, "g 0 0", "'g' (gear) tooth count must not be zero"),
        (
            2,
            "g -721 0",
            "'g' (gear) tooth count -721 exceeds the limit of 720 teeth",
        ),
        (
            3,
            "y 1",
            "'y' (symmetry) line needs an order and a mirror flag, got \"y 1\"",
        ),
        (3, "y x n", "symmetry order \"x\" is not numeric"),
        (3, "y 0 n", "'y' (symmetry) order must not be zero"),
        (
            3,
            "y 721 n",
            "'y' (symmetry) order 721 exceeds the limit of 720",
        ),
        (
            3,
            "y 1 yes",
            "'y' (symmetry) line's mirror flag \"yes\" is neither 'y' nor 'n'",
        ),
        (4, "I", "'I' (refractive index) line has no value"),
        (4, "I x", "refractive index \"x\" is not numeric"),
        (4, "I 1", "refractive index 1 must be greater than 1.0"),
        (
            5,
            "a 41",
            "'a' record needs at least an angle and a mast distance, got 1 field(s)",
        ),
        (5, "a x 1", "angle \"x\" is not numeric"),
        (5, "a 41 x", "mast distance \"x\" is not numeric"),
        (5, "a NaN 1", "angle \"NaN\" must be finite, got NaN"),
        (5, "a 1e300 1", "angle \"1e300\" is beyond 1e6 in magnitude"),
    ] {
        let error = parse_asc(&base_with_line(line, record)).expect_err(record);
        assert_eq!(error.line(), Some(line), "{record}");
        assert_eq!(error.message(), expected, "{record}");
        assert_eq!(
            error.to_string(),
            format!("line {line}: {expected}"),
            "{record}"
        );
    }

    for (error, expected) in [
        (AscParseError::EmptyInput, "empty input"),
        (
            AscParseError::MissingGearLine,
            "missing required 'g' (gear teeth) header line",
        ),
        (
            AscParseError::MissingSymmetryLine,
            "missing required 'y' (symmetry) header line",
        ),
        (
            AscParseError::MissingRefractiveIndexLine,
            "missing required 'I' (refractive index) header line",
        ),
        (
            AscParseError::NoTierRecords,
            "no valid 'a' (facet tier) records found",
        ),
    ] {
        assert_eq!(error.line(), None, "{error:?}");
        assert_eq!(error.message(), expected);
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn a_gear_line_with_one_field_is_missing_fields() {
    let err = parse_asc(&base_with_line(2, "g 96")).expect_err("one gear field must error");
    assert!(
        matches!(
            err,
            AscParseError::GearLineMissingFields { line: 2, ref text } if text == "g 96"
        ),
        "{err:?}"
    );
}

#[test]
fn a_symmetry_line_with_one_field_is_missing_fields() {
    let err = parse_asc(&base_with_line(3, "y 1")).expect_err("one symmetry field must error");
    assert!(
        matches!(
            err,
            AscParseError::SymmetryLineMissingFields { line: 3, ref text } if text == "y 1"
        ),
        "{err:?}"
    );
}

#[test]
fn a_bare_refractive_index_keyword_is_missing_its_value() {
    let err = parse_asc(&base_with_line(4, "I")).expect_err("a valueless 'I' must error");
    assert_eq!(err, AscParseError::RefractiveIndexMissing { line: 4 });
}

#[test]
fn a_non_numeric_gear_tooth_count_is_named() {
    let err = parse_asc(&base_with_line(2, "g abc 0")).expect_err("a text gear must error");
    assert!(
        matches!(
            err,
            AscParseError::GearTeethNotNumeric { line: 2, ref token } if token == "abc"
        ),
        "{err:?}"
    );
}

#[test]
fn a_non_numeric_symmetry_order_is_named() {
    let err = parse_asc(&base_with_line(3, "y abc n")).expect_err("a text order must error");
    assert!(
        matches!(
            err,
            AscParseError::SymmetryOrderNotNumeric { line: 3, ref token } if token == "abc"
        ),
        "{err:?}"
    );
}

#[test]
fn a_non_numeric_refractive_index_is_named() {
    let err = parse_asc(&base_with_line(4, "I abc")).expect_err("a text index must error");
    assert!(
        matches!(
            err,
            AscParseError::RefractiveIndexNotNumeric { line: 4, ref token } if token == "abc"
        ),
        "{err:?}"
    );
}

#[test]
fn a_gear_beyond_the_i32_range_is_not_a_whole_number() {
    let err = parse_asc(&base_with_line(2, "g 1e20 0")).expect_err("1e20 teeth must error");
    assert!(
        matches!(
            err,
            AscParseError::NotWholeNumber {
                line: 2,
                field: "gear tooth count",
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn a_negative_symmetry_order_is_not_a_whole_number() {
    let err = parse_asc(&base_with_line(3, "y -2 n")).expect_err("a negative order must error");
    assert!(
        matches!(
            err,
            AscParseError::NotWholeNumber {
                line: 3,
                field: "symmetry order",
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn does_not_panic_on_arbitrary_garbage() {
    // Fuzz-ish smoke test: a grab-bag of binary-ish / malformed content must never
    // panic, only ever return Ok or Err.
    let samples = [
        "\u{0}\u{1}\u{2}garbage\u{ff}",
        "a a a a a a a a\n",
        "GemCad\ng\ny\nI\n",
        "g 96 0.0\ny 1 y\nI abc\na 1 2\n",
    ];
    for s in samples {
        let _ = parse_asc(s);
    }
}
