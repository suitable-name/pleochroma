//! Tests for [`super::super::to_asc_string`]'s write-time safety handling.
//!
//! Covers [`super::super::AscWriteError`], [`super::super::is_asc_safe_tier_name`],
//! and [`super::super::asc_safe_tier_name`]: a tier name that would not survive a
//! `.asc` write/re-parse round trip unchanged must be sanitised at write time (never
//! silently corrupted at read time), while a header, footnote, or notes string with
//! an embedded line break, and any non-finite number, is still rejected outright,
//! since there is no sane single-line sanitisation for those fields.

use super::super::{
    AscSchedule, AscTier, AscWriteError, asc_safe_tier_name, is_asc_safe_tier_name, parse_asc,
    to_asc_string,
};

const HDR: &str = "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\n";

fn one_tier_schedule() -> AscSchedule {
    parse_asc(&format!("{HDR}a 41 0.5 0 12\n")).expect("must parse")
}

#[test]
fn is_asc_safe_tier_name_accepts_empty_and_single_token_names() {
    assert!(is_asc_safe_tier_name(""));
    assert!(is_asc_safe_tier_name("P1"));
    assert!(is_asc_safe_tier_name("G")); // the real "girdle named G" corpus quirk
    assert!(is_asc_safe_tier_name("n")); // a name that happens to equal the marker word
    assert!(is_asc_safe_tier_name("c/d")); // the joined-multi-name convention
}

#[test]
fn is_asc_safe_tier_name_rejects_embedded_whitespace() {
    assert!(!is_asc_safe_tier_name("Crown Main"));
    assert!(!is_asc_safe_tier_name("Upper G girdle"));
    assert!(!is_asc_safe_tier_name("a\tb"));
    assert!(!is_asc_safe_tier_name("a\nb"));
}

#[test]
fn asc_safe_tier_name_collapses_whitespace_runs_and_trims_ends() {
    assert_eq!(asc_safe_tier_name("Crown Main"), "Crown_Main");
    assert_eq!(asc_safe_tier_name("  Star  "), "Star");
    assert_eq!(asc_safe_tier_name(""), "");
    assert_eq!(asc_safe_tier_name("Upper G girdle"), "Upper_G_girdle");
    assert_eq!(asc_safe_tier_name("a\nb"), "a_b");
    assert_eq!(asc_safe_tier_name("   "), "");
}

#[test]
fn asc_safe_tier_name_leaves_already_safe_names_untouched() {
    for name in ["", "P1", "G", "n", "c/d"] {
        assert_eq!(asc_safe_tier_name(name), name);
    }
}

/// A tier name with embedded whitespace is sanitised, not rejected: built-in templates
/// name tiers with spaces (e.g. `"Crown Main"`), and the native design file keeps the
/// true name.
#[test]
fn to_asc_string_sanitises_a_tier_name_with_embedded_whitespace() {
    let mut schedule = one_tier_schedule();
    schedule.tiers[0].name = "Crown Main".to_string();
    let text = to_asc_string(&schedule).expect("a spaced tier name must not be rejected");
    assert!(
        text.contains(" n Crown_Main"),
        "expected the sanitised name in the written text: {text}"
    );
    let reparsed = parse_asc(&text).expect("must still parse");
    assert_eq!(reparsed.tiers.len(), 1);
    assert_eq!(reparsed.tiers[0].name, "Crown_Main");
}

/// A name with an embedded `G` token must not split into a truncated name plus a notes
/// tail, which would change the tier count on re-parse.
#[test]
fn to_asc_string_round_trip_preserves_tier_count_for_names_with_spaces() {
    let mut schedule = one_tier_schedule();
    schedule.tiers[0].name = "Upper G girdle".to_string();
    let text = to_asc_string(&schedule).expect("a name embedding a 'G' token must not be rejected");
    let reparsed = parse_asc(&text).expect("must still parse");
    assert_eq!(
        reparsed.tiers.len(),
        schedule.tiers.len(),
        "sanitised write must not split one tier into extra tiers on re-parse: {text}"
    );
    assert_eq!(reparsed.tiers[0].name, "Upper_G_girdle");
}

#[test]
fn to_asc_string_rejects_a_header_containing_a_newline() {
    let mut schedule = one_tier_schedule();
    schedule.headers = vec!["Title\na -10 0.3 5".to_string()];
    let err =
        to_asc_string(&schedule).expect_err("a header with an embedded newline must be rejected");
    assert!(
        matches!(
            err,
            AscWriteError::HeaderContainsNewline {
                header_index: 0,
                ..
            }
        ),
        "{err:?}"
    );
}

/// A `gemcad_version` holding a line break is rejected like headers and notes.
#[test]
fn to_asc_string_rejects_a_version_containing_a_newline() {
    let mut schedule = one_tier_schedule();
    schedule.gemcad_version = "5.0\ng 12 0".to_string();
    assert!(matches!(
        to_asc_string(&schedule),
        Err(AscWriteError::VersionContainsNewline { .. })
    ));
}

#[test]
fn to_asc_string_rejects_a_footnote_containing_a_newline() {
    let mut schedule = one_tier_schedule();
    schedule.footnotes = vec!["line one\nline two".to_string()];
    let err =
        to_asc_string(&schedule).expect_err("a footnote with an embedded newline must be rejected");
    assert!(matches!(
        err,
        AscWriteError::FootnoteContainsNewline {
            footnote_index: 0,
            ..
        }
    ));
}

#[test]
fn to_asc_string_rejects_notes_containing_a_newline() {
    let mut schedule = one_tier_schedule();
    schedule.tiers[0].notes = "Meet P1\nMeet P2".to_string();
    let err =
        to_asc_string(&schedule).expect_err("notes with an embedded newline must be rejected");
    assert!(matches!(
        err,
        AscWriteError::NotesContainNewline { tier_index: 0, .. }
    ));
}

/// A schedule with no unsafe names/headers/notes must still write and round-trip
/// exactly as before -- the safety checks must not reject ordinary, real data.
#[test]
fn to_asc_string_still_succeeds_for_an_ordinary_schedule() {
    let schedule = one_tier_schedule();
    let text = to_asc_string(&schedule).expect("an ordinary schedule must still write");
    let reparsed = parse_asc(&text).expect("must still parse");
    assert_eq!(reparsed, schedule);
}

/// A lone carriage return is a line break to the reader, exactly like a newline, so
/// it is rejected in every single-line free-text field.
#[test]
fn to_asc_string_rejects_a_lone_carriage_return_in_free_text() {
    let mut schedule = one_tier_schedule();
    schedule.headers = vec!["Title\rmore".to_string()];
    assert!(matches!(
        to_asc_string(&schedule),
        Err(AscWriteError::HeaderContainsNewline {
            header_index: 0,
            ..
        })
    ));
    schedule.headers.clear();

    schedule.footnotes = vec!["note\r".to_string()];
    assert!(matches!(
        to_asc_string(&schedule),
        Err(AscWriteError::FootnoteContainsNewline {
            footnote_index: 0,
            ..
        })
    ));
    schedule.footnotes.clear();

    schedule.tiers[0].notes = "Meet P1\rMeet P2".to_string();
    assert!(matches!(
        to_asc_string(&schedule),
        Err(AscWriteError::NotesContainNewline { tier_index: 0, .. })
    ));
}

/// A name of only whitespace sanitises to nothing; written as a bare ` n ` the next
/// index would be read back as the name. It is written as an automatic label instead,
/// and every index survives.
#[test]
fn to_asc_string_gives_a_whitespace_only_tier_name_an_automatic_name() {
    let mut schedule = one_tier_schedule();
    schedule.tiers[0].name = " \t ".to_string();
    let text = to_asc_string(&schedule).expect("a blank tier name must not be rejected");
    let reparsed = parse_asc(&text).expect("must still parse");
    assert_eq!(
        reparsed.tiers[0].indices, schedule.tiers[0].indices,
        "{text}"
    );
    assert_eq!(reparsed.tiers[0].name, "C1", "{text}");

    // The same holds for a blank name recorded at an explicit index position.
    let mut schedule = one_tier_schedule();
    schedule.tiers[0].index_names = vec![(1, "  ".to_string())];
    let text = to_asc_string(&schedule).expect("a blank facet name must not be rejected");
    let reparsed = parse_asc(&text).expect("must still parse");
    assert_eq!(
        reparsed.tiers[0].indices, schedule.tiers[0].indices,
        "{text}"
    );
    assert_eq!(reparsed.tiers[0].index_names, [(1, "C1".to_string())]);
}

/// `NaN` and infinities are written as `NaN`/`inf`, which the reader rejects, so the
/// write fails with a typed error naming the field instead.
#[test]
fn to_asc_string_rejects_non_finite_numbers() {
    let mut schedule = one_tier_schedule();
    schedule.tiers[0].mast = f64::NAN;
    assert!(matches!(
        to_asc_string(&schedule),
        Err(AscWriteError::NonFiniteValue {
            tier_index: Some(0),
            field: "mast",
            ..
        })
    ));

    let mut schedule = one_tier_schedule();
    schedule.tiers[0].angle_deg = f64::INFINITY;
    assert!(matches!(
        to_asc_string(&schedule),
        Err(AscWriteError::NonFiniteValue {
            tier_index: Some(0),
            field: "angle",
            ..
        })
    ));

    let mut schedule = one_tier_schedule();
    schedule.tiers[0].indices.push(f64::NEG_INFINITY);
    assert!(matches!(
        to_asc_string(&schedule),
        Err(AscWriteError::NonFiniteValue {
            tier_index: Some(0),
            field: "index",
            ..
        })
    ));

    let mut schedule = one_tier_schedule();
    schedule.refractive_index = f64::NAN;
    assert!(matches!(
        to_asc_string(&schedule),
        Err(AscWriteError::NonFiniteValue {
            tier_index: None,
            field: "refractive index",
            ..
        })
    ));

    let mut schedule = one_tier_schedule();
    schedule.gear_index_offset = f64::INFINITY;
    let err = to_asc_string(&schedule).expect_err("an infinite index offset is rejected");
    assert!(
        matches!(
            err,
            AscWriteError::NonFiniteValue {
                tier_index: None,
                field: "gear index offset",
                ..
            }
        ),
        "{err:?}"
    );
    assert!(err.to_string().contains("inf"), "{err}");
}

/// A version string that still carries the `GemCad` keyword is written once, not as
/// `GemCad GemCad 5.0`, and parses back to the bare version.
#[test]
fn a_version_with_the_keyword_is_not_doubled() {
    let mut schedule = one_tier_schedule();
    assert_eq!(
        schedule.gemcad_version, "5.0",
        "test premise: the parser keeps the bare version"
    );
    schedule.gemcad_version = "GemCad 5.0".to_string();
    let text = to_asc_string(&schedule).expect("must write");
    let first_line = text.lines().next().unwrap_or_default();
    assert_eq!(first_line.trim_end(), "GemCad 5.0", "{text}");
    assert_eq!(parse_asc(&text).expect("must parse").gemcad_version, "5.0");

    // The keyword is stripped in any letter case, but only as a whole word.
    for version in ["GEMCAD 5.0", "gemcad\t5.0", "  gEmCaD   5.0  "] {
        schedule.gemcad_version = version.to_string();
        let text = to_asc_string(&schedule).expect("must write");
        assert_eq!(
            text.lines().next(),
            Some("GemCad 5.0"),
            "{version:?}: {text}"
        );
    }
    schedule.gemcad_version = "GemCadX".to_string();
    let text = to_asc_string(&schedule).expect("must write");
    assert_eq!(text.lines().next(), Some("GemCad GemCadX"), "{text}");
}

/// A lone carriage return in the version is a line break too.
#[test]
fn a_version_with_a_carriage_return_is_rejected() {
    let mut schedule = one_tier_schedule();
    schedule.gemcad_version = "5.0\rx".to_string();
    assert!(matches!(
        to_asc_string(&schedule),
        Err(AscWriteError::VersionContainsNewline { .. })
    ));
}

/// Non-breaking and ideographic spaces are whitespace to `char::is_whitespace`, so a
/// name holding one is sanitised like a plain space.
#[test]
fn asc_safe_tier_name_handles_unicode_spaces() {
    assert_eq!(asc_safe_tier_name("A\u{a0}B"), "A_B");
    assert_eq!(asc_safe_tier_name("A\u{3000}B"), "A_B");
}

/// A tier of the given angle, mast and name, with the single index 96.
fn named_tier(angle_deg: f64, mast: f64, name: &str) -> AscTier {
    AscTier {
        angle_deg,
        mast,
        name: name.to_string(),
        indices: vec![96.0],
        index_names: Vec::new(),
        notes: String::new(),
    }
}

/// Two blank-named tables get distinct automatic labels.
#[test]
fn two_blank_named_tables_get_distinct_labels() {
    let mut schedule = one_tier_schedule();
    schedule.tiers = vec![named_tier(0.0, 0.5, " "), named_tier(0.0, 0.5, " ")];
    let text = to_asc_string(&schedule).expect("blank names are not rejected");
    assert!(
        text.contains(" n Table\n") || text.contains(" n Table\r\n"),
        "{text}"
    );
    assert!(text.contains(" n Table2"), "{text}");
}

/// Two names that sanitise to the same token are both written as that token: the
/// collision is documented behavior, not an error.
#[test]
fn names_that_sanitise_alike_collide_on_purpose() {
    let mut schedule = one_tier_schedule();
    schedule.tiers = vec![
        named_tier(41.0, 0.5, "Crown Main"),
        named_tier(30.0, 0.4, "Crown_Main"),
    ];
    let text = to_asc_string(&schedule).expect("must write");
    assert_eq!(text.matches(" n Crown_Main").count(), 2, "{text}");
}

/// A gear outside the reader's range cannot be written, and the limits themselves can.
#[test]
fn to_asc_string_refuses_a_gear_the_reader_would_refuse() {
    for gear_teeth in [0, 721, -721] {
        let mut schedule = one_tier_schedule();
        schedule.gear_teeth = gear_teeth;
        assert_eq!(
            to_asc_string(&schedule),
            Err(AscWriteError::GearTeethOutOfRange { gear_teeth })
        );
    }
    for gear_teeth in [1, 720, -720] {
        let mut schedule = one_tier_schedule();
        schedule.gear_teeth = gear_teeth;
        let text = to_asc_string(&schedule).expect("the limits are writable");
        assert_eq!(parse_asc(&text).expect("must parse"), schedule);
    }
}

/// A symmetry order outside the reader's range cannot be written.
#[test]
fn to_asc_string_refuses_a_symmetry_order_the_reader_would_refuse() {
    for symmetry_order in [0, 721] {
        let mut schedule = one_tier_schedule();
        schedule.symmetry_order = symmetry_order;
        assert_eq!(
            to_asc_string(&schedule),
            Err(AscWriteError::SymmetryOrderOutOfRange { symmetry_order })
        );
    }
    for symmetry_order in [1, 720] {
        let mut schedule = one_tier_schedule();
        schedule.symmetry_order = symmetry_order;
        let text = to_asc_string(&schedule).expect("the limits are writable");
        assert_eq!(parse_asc(&text).expect("must parse"), schedule);
    }
}

/// A refractive index of 1 or less cannot be written, and one just above 1 can.
#[test]
fn to_asc_string_refuses_a_refractive_index_the_reader_would_refuse() {
    for refractive_index in [1.0, 0.0, -1.0] {
        let mut schedule = one_tier_schedule();
        schedule.refractive_index = refractive_index;
        let err = to_asc_string(&schedule).expect_err("an index of 1 or less is refused");
        assert!(
            matches!(err, AscWriteError::RefractiveIndexOutOfRange { .. }),
            "{err:?}"
        );
    }
    let mut schedule = one_tier_schedule();
    schedule.refractive_index = 1.000_000_1;
    let text = to_asc_string(&schedule).expect("an index just above 1 is writable");
    assert_eq!(parse_asc(&text).expect("must parse"), schedule);
}

/// The derived default has no gear, so it is not writable as is.
#[test]
fn the_default_schedule_is_not_writable() {
    let schedule = AscSchedule {
        tiers: one_tier_schedule().tiers,
        ..AscSchedule::default()
    };
    assert_eq!(
        to_asc_string(&schedule),
        Err(AscWriteError::GearTeethOutOfRange { gear_teeth: 0 })
    );
}
