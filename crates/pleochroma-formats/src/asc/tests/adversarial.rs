//! Hostile `.asc` inputs, each either parsed leniently with a warning or rejected with a
//! typed error. Pinned as unit tests so that boundary stays a tested contract.

use super::super::{AscLineEnding, AscParseError, parse_asc};

const HDR: &str = "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\n";

/// A UTF-8 BOM plus CRLF line endings.
///
/// The BOM is stripped before the first line is read, so the `GemCad` keyword still
/// matches and the version survives, and the CRLF terminator is recorded.
#[test]
fn adversarial_01_bom_plus_crlf() {
    let content = "\u{feff}GemCad 5.0\r\ng 96 0.0\r\ny 8 y\r\nI 1.54\r\na 41 0.5 0 12\r\n";
    let schedule = parse_asc(content).expect("BOM-prefixed first line must not be fatal");
    assert_eq!(schedule.gemcad_version, "5.0");
    assert_eq!(schedule.gear_teeth, 96);
    assert_eq!(schedule.tiers.len(), 1);
    assert_eq!(schedule.line_ending, AscLineEnding::CrLf);
    assert_eq!(schedule.warnings, Vec::<String>::new());
}

/// `NaN` in an `a` record's angle field (the mast is `inf` too, but the angle is read first).
///
/// Rejected outright: these feed the meet solver and stone measurement directly.
#[test]
fn adversarial_02_nan_angle() {
    let content = format!("{HDR}a NaN inf 0 12\n");
    let err = parse_asc(&content).expect_err("NaN angle must be rejected");
    assert!(
        matches!(err, AscParseError::NonFiniteValue { field: "angle", .. }),
        "{err:?}"
    );
}

/// `inf` in an `a` record's mast field.
///
/// Rejected with the mast's own field name and the token as written.
#[test]
fn adversarial_02b_inf_mast() {
    let content = format!("{HDR}a 41 inf 0\n");
    let err = parse_asc(&content).expect_err("an infinite mast must be rejected");
    assert!(
        matches!(
            err,
            AscParseError::NonFiniteValue { line: 5, field: "mast distance", ref token, .. }
                if token == "inf"
        ),
        "{err:?}"
    );
}

/// `NaN` as an index position, on a continuation line.
///
/// Rejected, naming the line the token sits on (not the line the record opened on).
#[test]
fn adversarial_02c_nan_index_names_its_own_line() {
    let content = format!("{HDR}a 1 1 NaN\n");
    let err = parse_asc(&content).expect_err("a NaN index must be rejected");
    assert!(
        matches!(
            err,
            AscParseError::NonFiniteValue {
                line: 5,
                field: "index",
                ..
            }
        ),
        "{err:?}"
    );

    let wrapped = format!("{HDR}a 41 0.5 1\n2 NaN\n");
    let err = parse_asc(&wrapped).expect_err("a NaN index on a continuation line must be rejected");
    assert!(
        matches!(
            err,
            AscParseError::NonFiniteValue {
                line: 6,
                field: "index",
                ..
            }
        ),
        "{err:?}"
    );
}

/// Comment lines (`;` and `#`) between the header and the tiers.
///
/// Skipped silently: no warning, and the tier after them still reads.
#[test]
fn adversarial_02d_comment_lines_are_silent() {
    let content = format!("{HDR}; comment\n# other\na 41 0.5 0\n");
    let schedule = parse_asc(&content).expect("comment lines must not be fatal");
    assert_eq!(schedule.warnings, Vec::<String>::new());
    assert_eq!(schedule.tiers.len(), 1);
}

/// A stray token on a continuation line is warned about with that line's number.
#[test]
fn adversarial_02e_stray_token_warning_names_its_own_line() {
    let content = format!("{HDR}a 41 0.5 1\n2 x3\n");
    let schedule = parse_asc(&content).expect("a stray token must not be fatal");
    assert_eq!(schedule.warnings.len(), 1);
    assert!(
        schedule.warnings[0].starts_with("line 6:"),
        "{:?}",
        schedule.warnings
    );
}

/// Extra fields after the values of a `g`, `y` or `I` line.
///
/// Dropped as before, but each is warned about.
#[test]
fn adversarial_02f_extra_header_fields_are_warned_about() {
    let content = "GemCad 5.0\ng 96 0.0 extra\ny 8 y more here\nI 1.54 tail\na 41 0.5 0\n";
    let schedule = parse_asc(content).expect("extra header fields must not be fatal");
    assert_eq!(schedule.gear_teeth, 96);
    assert_eq!(schedule.symmetry_order, 8);
    assert_eq!(schedule.warnings.len(), 3, "{:?}", schedule.warnings);
    assert!(schedule.warnings[0].contains("'g'"));
    assert!(schedule.warnings[0].contains("extra"));
    assert!(schedule.warnings[1].contains("'y'"));
    assert!(schedule.warnings[1].contains("more here"));
    assert!(schedule.warnings[2].contains("'I'"));
    assert!(schedule.warnings[2].contains("tail"));
}

/// A wrapped record whose name sits alone on lines is read in time linear in its length.
///
/// Lines alternating `5 n` and a lone keyword keep one record open the whole time; the
/// name scan must resume, not restart, so this finishes at once and every keyword is a name.
#[test]
fn adversarial_02g_alternating_name_and_keyword_lines() {
    let mut content = format!("{HDR}a 41 0.5 0\n");
    for _ in 0..2000 {
        content.push_str("5 n\ng\n");
    }
    let schedule = parse_asc(&content).expect("alternating lines must parse");
    assert_eq!(schedule.tiers.len(), 1);
    assert_eq!(schedule.tiers[0].name, "g");
    assert_eq!(schedule.tiers[0].index_names.len(), 2000);
}

/// A garbage index token (neither numeric nor an `n`/`G` marker).
///
/// Warned about, not fatal, and not folded into the name. The surrounding indices
/// still parse.
#[test]
fn adversarial_03_garbage_index_token() {
    let content = format!("{HDR}a 41 0.5 1 2 x3 4\n");
    let schedule = parse_asc(&content).expect("a stray garbage token must not be fatal");
    assert_eq!(schedule.tiers[0].indices, vec![1.0, 2.0, 4.0]);
    assert_eq!(
        schedule.tiers[0].name, "",
        "the garbage token must not become a name"
    );
    assert_eq!(schedule.warnings.len(), 1);
    assert!(schedule.warnings[0].contains("x3"));
}

/// A comma-separated index token (`"2,5"`).
///
/// Warned about and dropped, not misread as two indices or as a name.
#[test]
fn adversarial_04_comma_index_token() {
    let content = format!("{HDR}a 41 0.5 1 2,5 4\n");
    let schedule = parse_asc(&content).expect("a comma index token must not be fatal");
    assert_eq!(schedule.tiers[0].indices, vec![1.0, 4.0]);
    assert_eq!(schedule.warnings.len(), 1);
    assert!(schedule.warnings[0].contains("2,5"));
}

/// Free text trailing the last facet tier.
///
/// Warned about, not folded in as a continuation. The tier's own data is unchanged.
#[test]
fn adversarial_05_trailing_free_text_annotation() {
    let content = format!("{HDR}a 41 0.5 0 12\nDesigned 1999 by X\n");
    let schedule = parse_asc(&content).expect("trailing free text must not be fatal");
    assert_eq!(schedule.tiers.len(), 1);
    assert_eq!(schedule.tiers[0].indices, vec![0.0, 12.0]);
    assert_eq!(schedule.tiers[0].name, "");
    assert_eq!(schedule.warnings.len(), 1);
    assert!(schedule.warnings[0].contains("Designed"));
    assert!(schedule.warnings[0].contains("inside or after an 'a' record"));
}

/// A zero symmetry order.
///
/// Rejected: every azimuth computation divides by it.
#[test]
fn adversarial_06_symmetry_order_zero() {
    let content = "GemCad 5.0\ng 96 0.0\ny 0 n\nI 1.54\na 41 0.5 0\n";
    let err = parse_asc(content).expect_err("symmetry order 0 must be rejected");
    assert!(
        matches!(err, AscParseError::SymmetryOrderZero { line: 3 }),
        "{err:?}"
    );
}

/// A refractive index of `1.0` or less (here, negative).
///
/// Rejected: it has no physical meaning for a faceted gemstone.
#[test]
fn adversarial_07_refractive_index_zero_or_negative() {
    for ri in ["-1", "0", "1", "1.0"] {
        let content = format!("GemCad 5.0\ng 96 0.0\ny 8 n\nI {ri}\na 41 0.5 0\n");
        let err = parse_asc(&content).expect_err("an index of 1 or less must be rejected");
        let expected: f64 = ri.parse().expect("the table holds numbers");
        assert!(
            matches!(
                err,
                AscParseError::RefractiveIndexOutOfRange { line: 4, value }
                    if value.total_cmp(&expected).is_eq()
            ),
            "{ri}: {err:?}"
        );
    }
    let just_above = "GemCad 5.0\ng 96 0.0\ny 8 n\nI 1.0000001\na 41 0.5 0\n";
    let schedule = parse_asc(just_above).expect("an index just above 1 is accepted");
    assert_eq!(
        schedule.refractive_index.to_bits(),
        1.000_000_1_f64.to_bits()
    );
}

/// Index positions beyond the gear-tooth count, or negative.
///
/// Finite numbers are accepted without a range check. Only non-finite indices are
/// rejected.
#[test]
fn adversarial_08_index_beyond_gear_or_negative_is_accepted() {
    let content = format!("{HDR}a 41 0.5 96 200 -5\n");
    let schedule = parse_asc(&content).expect("out-of-range but finite indices are accepted");
    assert_eq!(schedule.tiers[0].indices, vec![96.0, 200.0, -5.0]);
    assert_eq!(schedule.warnings, Vec::<String>::new());
}

/// A comma-decimal angle (`"41,5"`).
///
/// Rejected as non-numeric, not silently truncated to `41`.
#[test]
fn adversarial_09_comma_decimal_angle() {
    let content = format!("{HDR}a 41,5 0,5 0\n");
    let err = parse_asc(&content).expect_err("a comma-decimal angle must not parse");
    assert!(
        matches!(err, AscParseError::AngleNotNumeric { .. }),
        "{err:?}"
    );
}

/// Lone `\r` line endings (no `\n` at all).
///
/// [`str::lines`] does not split on a lone CR, so the file collapses into one line and
/// no `g` line is seen. It fails closed (`MissingGearLine`). Files are read through
/// `decode_asc_bytes`, which turns a lone CR into LF first (see
/// `encoding::cr_only_line_endings_parse_through_parse_asc_bytes`). This pins the
/// plain-text entry point on undecoded input.
#[test]
fn adversarial_10_lone_cr_line_endings() {
    let content = "GemCad 5.0\rg 96 0.0\ry 8 y\rI 1.54\ra 41 0.5 0\r";
    let err = parse_asc(content).expect_err("lone-CR line endings must not silently succeed");
    assert!(matches!(err, AscParseError::MissingGearLine), "{err:?}");
}

/// A trailing `n` marker with nothing after it.
///
/// Yields no name, but is not an error. The tier's other data is kept.
#[test]
fn adversarial_11_trailing_n_marker_with_no_name() {
    let content = format!("{HDR}a 41 0.5 0 n\n");
    let schedule = parse_asc(&content).expect("a trailing 'n' with no name must not be fatal");
    assert_eq!(schedule.tiers[0].indices, vec![0.0]);
    assert_eq!(schedule.tiers[0].name, "");
}

/// A `G` marker with nothing after it.
///
/// Yields empty notes, not an error.
#[test]
fn adversarial_12_notes_marker_with_no_text() {
    let content = format!("{HDR}a 41 0.5 G\n");
    let schedule = parse_asc(&content).expect("a 'G' marker with no notes must not be fatal");
    assert_eq!(schedule.tiers[0].indices, Vec::<f64>::new());
    assert_eq!(schedule.tiers[0].notes, "");
}

/// A bare `a` record with no fields.
///
/// Rejected: it needs at least an angle and a mast.
#[test]
fn adversarial_13_tier_record_alone_with_no_fields() {
    let content = format!("{HDR}a\n");
    let err = parse_asc(&content).expect_err("an 'a' record with no fields must be rejected");
    assert!(
        matches!(
            err,
            AscParseError::TierRecordTooShort { field_count: 0, .. }
        ),
        "{err:?}"
    );
}

/// `NaN` in the `g` line's gear-tooth-count field.
///
/// Rejected as a non-finite value.
#[test]
fn adversarial_14_gear_teeth_nan() {
    let content = "GemCad 5.0\ng NaN 0\ny 8 y\nI 1.5\na 1 1\n";
    let err = parse_asc(content).expect_err("NaN gear tooth count must be rejected");
    assert!(
        matches!(
            err,
            AscParseError::NonFiniteValue {
                field: "gear tooth count",
                ..
            }
        ),
        "{err:?}"
    );
}

/// `NaN` in the `g` line's reference-angle field.
///
/// Rejected.
#[test]
fn adversarial_15_gear_reference_angle_nan() {
    let content = "GemCad 5.0\ng 96 NaN\ny 8 y\nI 1.5\na 1 1\n";
    let err = parse_asc(content).expect_err("NaN gear reference angle must be rejected");
    assert!(
        matches!(
            err,
            AscParseError::NonFiniteValue {
                field: "gear reference angle",
                ..
            }
        ),
        "{err:?}"
    );
}

/// `NaN` in the `I` (refractive index) line.
///
/// Rejected.
#[test]
fn adversarial_16_refractive_index_nan() {
    let content = "GemCad 5.0\ng 96 0\ny 8 y\nI NaN\na 1 1\n";
    let err = parse_asc(content).expect_err("NaN refractive index must be rejected");
    assert!(
        matches!(
            err,
            AscParseError::NonFiniteValue {
                field: "refractive index",
                ..
            }
        ),
        "{err:?}"
    );
}

/// Duplicate `g` lines.
///
/// Not an error. The later value wins, and the override is recorded as a warning.
#[test]
fn adversarial_17_duplicate_gear_lines_last_wins_with_a_warning() {
    let content = "GemCad 5.0\ng 96 0\ng 64 0\ny 8 y\nI 1.5\na 1 1 0\n";
    let schedule = parse_asc(content).expect("duplicate 'g' lines must not be fatal");
    assert_eq!(schedule.gear_teeth, 64, "the later 'g' line must win");
    assert_eq!(schedule.warnings.len(), 1);
    assert!(schedule.warnings[0].contains("duplicate"));
}

/// A gear of two billion teeth.
///
/// Fits an `i32`, but every consumer does work per tooth, so it is rejected on the `g` line
/// with `GearTeethTooLarge`. The bare-gear-line fallback does not take it as a gear (it is
/// skipped with an "unrecognized line" warning), so that file fails with `MissingGearLine`.
#[test]
fn adversarial_18_gear_of_two_billion_teeth() {
    let content = "GemCad 5.0\ng 2000000000 0\ny 8 y\nI 1.5\na 1 1 0\n";
    let err = parse_asc(content).expect_err("a two-billion-tooth gear must be rejected");
    assert!(
        matches!(
            err,
            AscParseError::GearTeethTooLarge {
                line: 2,
                teeth: 2_000_000_000
            }
        ),
        "{err:?}"
    );

    let bare = "GemCad 5.0\n2000000000 0\ny 8 y\nI 1.5\na 1 1 0\n";
    let err = parse_asc(bare).expect_err("the bare-gear fallback must not accept it either");
    assert!(matches!(err, AscParseError::MissingGearLine), "{err:?}");
}

/// The gear limit itself.
///
/// [`AscParseError::MAX_GEAR_TEETH`] teeth parse in either handedness; one more does not.
#[test]
fn adversarial_19_gear_limit_is_inclusive() {
    let max = i32::try_from(AscParseError::MAX_GEAR_TEETH).expect("the limit fits an i32");
    for teeth in [max, -max] {
        let content = format!("GemCad 5.0\ng {teeth} 0\ny 8 y\nI 1.5\na 1 1 0\n");
        let schedule = parse_asc(&content).expect("the limit itself is accepted");
        assert_eq!(schedule.gear_teeth, teeth);
    }
    for teeth in [max + 1, -(max + 1)] {
        let content = format!("GemCad 5.0\ng {teeth} 0\ny 8 y\nI 1.5\na 1 1 0\n");
        let err = parse_asc(&content).expect_err("one tooth past the limit is rejected");
        assert!(
            matches!(err, AscParseError::GearTeethTooLarge { line: 2, teeth: t } if t == teeth),
            "{err:?}"
        );
    }
}
