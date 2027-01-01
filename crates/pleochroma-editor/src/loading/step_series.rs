//! The tier table's "Generate steps" form: parsing and validating its numeric fields.

use super::number_expr::{NumberExprError, comma_message, echo, eval_number};
use crate::session::MAX_FACET_ANGLE_DEG as MAX_ANGLE_DEG;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::ConstraintTier;
use std::fmt;

/// A numeric field in the Generate steps form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepSeriesField {
    /// Angle of the first tier.
    StartAngle,
    /// Difference between successive angles.
    AngleStep,
    /// Optional scale reference.
    Anchor,
}

impl StepSeriesField {
    const fn label(self) -> &'static str {
        match self {
            Self::StartAngle => "Start angle",
            Self::AngleStep => "Angle step",
            Self::Anchor => "Anchor",
        }
    }

    const fn not_a_number(self, text: String) -> StepSeriesError {
        match self {
            Self::StartAngle => StepSeriesError::StartNotANumber(text),
            Self::AngleStep => StepSeriesError::StepNotANumber(text),
            Self::Anchor => StepSeriesError::AnchorNotANumber(text),
        }
    }
}

/// Why the "Generate steps" form was refused.
///
/// Its [`fmt::Display`] text is the message to show the cutter, and it converts
/// into a `String` of that text for callers that only display it. Numeric
/// inputs quoted in errors are trimmed and shortened after 40 characters.
#[derive(Debug, Clone, PartialEq)]
pub enum StepSeriesError {
    /// The start angle field is not a number.
    StartNotANumber(String),
    /// The angle step field is not a number.
    StepNotANumber(String),
    /// The start angle or the angle step is infinite or NaN.
    NotFinite,
    /// The tier count field is blank, or holds no whole number. The text is trimmed and
    /// shortened like every quoted input.
    CountNotReadable(String),
    /// The tier count is below 1 or above [`ConstraintTier::MAX_STEP_SERIES`].
    CountOutOfRange {
        /// The count that was asked for.
        count: i32,
    },
    /// A zero step repeats the same tier.
    ZeroStep {
        /// The number of tiers requested.
        count: i32,
    },
    /// Successive angles coincide after rounding, despite a nonzero step.
    CoincidentAngles {
        /// One-based position of the earlier tier.
        first: usize,
        /// One-based position of the later tier.
        second: usize,
    },
    /// A generated tier's angle is 0 degrees or steeper than 90 degrees (either side).
    AngleOutOfRange {
        /// The 1-based position of the offending tier in the ladder.
        tier: usize,
        /// Its angle, in degrees.
        angle_deg: f64,
    },
    /// A generated tier's angle falls on the other side of the girdle from the start
    /// angle, which would put the ladder across the crown/pavilion boundary.
    CrossesBlock {
        /// The 1-based position of the offending tier in the ladder.
        tier: usize,
        /// Its angle, in degrees.
        angle_deg: f64,
    },
    /// The anchor field is not a number.
    AnchorNotANumber(String),
    /// The anchor is infinite or NaN.
    AnchorNotFinite,
    /// The supplied anchor is zero or negative.
    AnchorNotPositive,
    /// The field mixes decimal commas and points, and the correction gives a finite number.
    CommaDecimal {
        /// Which input needs correction.
        field: StepSeriesField,
        /// Trimmed input, shortened after 40 characters.
        text: String,
        /// Complete correction, displayed only if it fits.
        corrected: String,
    },
    /// A field holds a calculation (`40 + 2`) that cannot be read or done.
    CannotCalculate {
        /// The field's name as the message shows it ("Start angle", "Angle step",
        /// "Anchor").
        field: &'static str,
        /// The trimmed input, shortened after 40 characters.
        text: String,
        /// Why it cannot be done, as a phrase without a final full stop.
        reason: String,
    },
}

impl fmt::Display for StepSeriesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StartNotANumber(text) => write!(f, "Start angle '{text}' is not a number."),
            Self::StepNotANumber(text) => write!(f, "Angle step '{text}' is not a number."),
            Self::NotFinite => f.write_str("Start angle and angle step must be finite numbers."),
            Self::CountNotReadable(text) if text.is_empty() => write!(
                f,
                "Tier count is empty. Enter a whole number from 1 to {}.",
                ConstraintTier::MAX_STEP_SERIES
            ),
            Self::CountNotReadable(text) => write!(
                f,
                "Tier count '{text}' must be a whole number from 1 to {}.",
                ConstraintTier::MAX_STEP_SERIES
            ),
            Self::CountOutOfRange { count } => write!(
                f,
                "Tier count {count} is out of range -- enter a whole number from 1 to {}.",
                ConstraintTier::MAX_STEP_SERIES
            ),
            Self::ZeroStep { count } => write!(
                f,
                "Angle step is 0, so all {count} tiers would sit at the same angle. \
                 Type a step other than 0, or a tier count of 1."
            ),
            Self::CoincidentAngles { first, second } => write!(
                f,
                "Tiers {first} and {second} would sit at the same angle. \
                 Increase the size of the angle step."
            ),
            // Angles in a message are magnitudes: the side of the girdle is the block's, never
            // a sign (the stored `angle_deg` stays signed).
            Self::AngleOutOfRange { tier, angle_deg } => write!(
                f,
                "Tier {tier} of the ladder would sit at {:.2}\u{b0} -- every generated \
                 angle must be more than 0\u{b0} and at most {MAX_ANGLE_DEG}\u{b0} from the \
                 girdle plane.",
                angle_deg.abs()
            ),
            Self::CrossesBlock { tier, angle_deg } => write!(
                f,
                "Tier {tier} of the ladder would cross the girdle (it would sit at {:.2}\u{b0} \
                 on the other side of the start angle's block) -- a ladder stays within one \
                 block (crown or pavilion).",
                angle_deg.abs()
            ),
            Self::AnchorNotANumber(text) => write!(f, "Anchor '{text}' is not a number."),
            Self::AnchorNotFinite => f.write_str("Anchor must be a finite number."),
            Self::AnchorNotPositive => f.write_str("Anchor must be a positive number."),
            Self::CommaDecimal {
                field,
                text,
                corrected,
            } => {
                write!(f, "{} {}", field.label(), comma_message(text, corrected))
            }
            Self::CannotCalculate {
                field,
                text,
                reason,
            } => write!(f, "{field} '{text}' cannot be calculated: {reason}."),
        }
    }
}

impl std::error::Error for StepSeriesError {}

impl From<StepSeriesError> for String {
    fn from(error: StepSeriesError) -> Self {
        error.to_string()
    }
}

/// Reads the tier count of the "Generate steps" form: a number or a calculation that comes to a
/// whole number. The range is checked by [`parse_step_series_form`].
///
/// # Errors
///
/// [`StepSeriesError::CountNotReadable`] for a blank field, text that cannot be calculated, a
/// value that is not whole or not finite, and a number too large for the count.
pub fn parse_tier_count(text: &str) -> Result<i32, StepSeriesError> {
    let not_readable = || StepSeriesError::CountNotReadable(echo(text));
    let value = eval_number(text, None).map_err(|_| not_readable())?;
    if !value.is_finite() || value.fract() != 0.0 {
        return Err(not_readable());
    }
    format!("{value:.0}").parse::<i32>().map_err(|_| not_readable())
}

/// The "Generate steps" form's parsing half.
///
/// Turns the form's text into the values `ConstraintTier::step_series` needs. The caller
/// parses the indices list separately with [`super::parse_index_list`], which also needs the
/// design's `gear_teeth_abs`. An empty anchor field means [`MeetConstraint::MeetExisting`]
/// (the caller relies on an anchor elsewhere in the design). A supplied anchor must
/// be positive and finite and is pinned via [`MeetConstraint::ScaleReference`].
///
/// The ladder must be one a cutter can cut: `count` is from 1 to
/// [`ConstraintTier::MAX_STEP_SERIES`], and every generated angle (`start_angle` plus
/// `n * angle_step`, as `ConstraintTier::step_series` computes it) has a magnitude above 0
/// and at most 90 degrees, on the start angle's side of the girdle: crown (positive) or
/// pavilion (negative), never across. A zero step is valid for one tier only.
/// Even a nonzero step must produce distinct angles after rounding.
///
/// # Errors
///
/// A [`StepSeriesError`] naming the offending field or tier, ready to show the cutter.
pub fn parse_step_series_form(
    start_angle_text: &str,
    angle_step_text: &str,
    count: i32,
    anchor_text: &str,
) -> Result<(f64, f64, usize, MeetConstraint), StepSeriesError> {
    let ladder_len = usize::try_from(count)
        .ok()
        .filter(|&len| (1..=ConstraintTier::MAX_STEP_SERIES).contains(&len))
        .ok_or(StepSeriesError::CountOutOfRange { count })?;
    let start_angle = read_field(StepSeriesField::StartAngle, start_angle_text)?;
    let angle_step = read_field(StepSeriesField::AngleStep, angle_step_text)?;
    if !start_angle.is_finite() || !angle_step.is_finite() {
        return Err(StepSeriesError::NotFinite);
    }
    let anchor_text = anchor_text.trim();
    let first_constraint = if anchor_text.is_empty() {
        MeetConstraint::MeetExisting
    } else {
        let anchor = read_field(StepSeriesField::Anchor, anchor_text)?;
        if !anchor.is_finite() {
            return Err(StepSeriesError::AnchorNotFinite);
        }
        if anchor <= 0.0 {
            return Err(StepSeriesError::AnchorNotPositive);
        }
        MeetConstraint::ScaleReference(anchor)
    };
    if ladder_len > 1 && angle_step == 0.0 {
        return Err(StepSeriesError::ZeroStep { count });
    }
    check_ladder_angles(start_angle, angle_step, ladder_len)?;
    Ok((start_angle, angle_step, ladder_len, first_constraint))
}

/// Keep each failure attached to the control that supplied the text.
fn read_field(field: StepSeriesField, text: &str) -> Result<f64, StepSeriesError> {
    eval_number(text, None).map_err(|error| match error {
        NumberExprError::NotANumber => field.not_a_number(echo(text)),
        NumberExprError::CommaDecimal { corrected } => StepSeriesError::CommaDecimal {
            field,
            text: echo(text),
            corrected,
        },
        NumberExprError::Invalid(reason) => StepSeriesError::CannotCalculate {
            field: field.label(),
            text: echo(text),
            reason,
        },
    })
}

/// Checks every angle of a `len`-tier ladder from `start_angle` by `angle_step`: each
/// within (0, 90] degrees of magnitude and on the start angle's side of the girdle.
fn check_ladder_angles(
    start_angle: f64,
    angle_step: f64,
    len: usize,
) -> Result<(), StepSeriesError> {
    let start_is_pavilion = start_angle.is_sign_negative();
    let mut previous_bits = None;
    for n in 0..len {
        let angle_deg = angle_step.mul_add(n as f64, start_angle);
        let magnitude = angle_deg.abs();
        let within_range = magnitude > 0.0 && magnitude <= MAX_ANGLE_DEG;
        if !within_range {
            return Err(StepSeriesError::AngleOutOfRange {
                tier: n + 1,
                angle_deg,
            });
        }
        if angle_deg.is_sign_negative() != start_is_pavilion {
            return Err(StepSeriesError::CrossesBlock {
                tier: n + 1,
                angle_deg,
            });
        }
        // The sequence is monotone. Any repeat occurs at adjacent rungs.
        // Compare the represented angles exactly, including at a change in precision.
        if previous_bits == Some(angle_deg.to_bits()) {
            return Err(StepSeriesError::CoincidentAngles {
                first: n,
                second: n + 1,
            });
        }
        previous_bits = Some(angle_deg.to_bits());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_odd_tier_count_is_named() {
        for (text, count) in [
            ("3", 3),
            (" 3 ", 3),
            ("1+2", 3),
            ("6,0", 6),
            ("0", 0),
            ("-1", -1),
            ("65", 65),
        ] {
            assert_eq!(parse_tier_count(text), Ok(count), "{text:?}");
        }
        let max = ConstraintTier::MAX_STEP_SERIES;
        let empty = format!("Tier count is empty. Enter a whole number from 1 to {max}.");
        for text in ["", "  "] {
            let error = parse_tier_count(text).unwrap_err();
            assert_eq!(error.to_string(), empty, "{text:?}");
        }
        let shortened = format!("{}...", "é".repeat(40));
        let long = "é".repeat(41);
        for (text, shown) in [
            ("abc", "abc"),
            ("2.5", "2.5"),
            ("1/0", "1/0"),
            ("inf", "inf"),
            ("4e9", "4e9"),
            (long.as_str(), shortened.as_str()),
        ] {
            assert_eq!(
                parse_tier_count(text).unwrap_err().to_string(),
                format!("Tier count '{shown}' must be a whole number from 1 to {max}.")
            );
        }
        assert_eq!(
            parse_step_series_form("30", "1", 65, "")
                .unwrap_err()
                .to_string(),
            "Tier count 65 is out of range -- enter a whole number from 1 to 64."
        );
    }

    #[test]
    fn a_blank_anchor_means_meet_existing() {
        let (start, step, count, constraint) =
            parse_step_series_form("40", " 0.5 ", 3, "  ").expect("parses");
        assert_eq!(start.to_bits(), 40.0_f64.to_bits());
        assert_eq!(step.to_bits(), 0.5_f64.to_bits());
        assert_eq!(count, 3);
        assert_eq!(constraint, MeetConstraint::MeetExisting);
    }

    #[test]
    fn an_anchor_pins_the_first_tier() {
        let (_, _, _, constraint) = parse_step_series_form("30", "1", 1, "0.32").expect("parses");
        assert_eq!(constraint, MeetConstraint::ScaleReference(0.32));
    }

    /// A blank Anchor field leaves the first rung on an unspecified vertex; a value pins it.
    #[test]
    fn a_blank_anchor_leaves_the_first_rung_on_a_vertex() {
        let (_, _, _, blank) = parse_step_series_form("30", "4", 3, "").expect("parses");
        assert_eq!(blank, MeetConstraint::MeetExisting);
        let (_, _, _, pinned) = parse_step_series_form("30", "4", 3, "0.6").expect("parses");
        assert_eq!(pinned, MeetConstraint::ScaleReference(0.6));
    }

    #[test]
    fn a_zero_step_is_refused_for_more_than_one_tier() {
        for step in ["0", "-0", "1 - 1"] {
            let error = parse_step_series_form("40", step, 5, "").unwrap_err();
            assert_eq!(error, StepSeriesError::ZeroStep { count: 5 });
            assert_eq!(
                error.to_string(),
                "Angle step is 0, so all 5 tiers would sit at the same angle. \
                 Type a step other than 0, or a tier count of 1."
            );
            assert!(parse_step_series_form("40", step, 1, "").is_ok());
            assert_eq!(
                parse_step_series_form("-40", step, 2, "").unwrap_err(),
                StepSeriesError::ZeroStep { count: 2 }
            );
        }
        for count in [-1, 0, i32::MAX] {
            assert_eq!(
                parse_step_series_form("40", "0", count, "").unwrap_err(),
                StepSeriesError::CountOutOfRange { count }
            );
        }
        assert_eq!(
            parse_step_series_form("NaN", "0", 2, "").unwrap_err(),
            StepSeriesError::NotFinite
        );
        assert_eq!(
            parse_step_series_form("40", "0", 2, "inf").unwrap_err(),
            StepSeriesError::AnchorNotFinite
        );
    }

    #[test]
    fn a_nonzero_step_must_give_distinct_angles_on_every_rung() {
        for sign in ["", "-"] {
            let start = format!("{sign}40");
            let tiny = format!("{sign}1e-100");
            let error = parse_step_series_form(&start, &tiny, 2, "").unwrap_err();
            assert_eq!(
                error,
                StepSeriesError::CoincidentAngles {
                    first: 1,
                    second: 2
                }
            );
            assert_eq!(
                error.to_string(),
                "Tiers 1 and 2 would sit at the same angle. Increase the size of the angle step."
            );
            assert!(parse_step_series_form(&start, &tiny, 1, "").is_ok());

            // At 40 degrees the spacing is 2^-47. Both 5e-15 and 10e-15
            // round to one spacing from 40, so the first two rungs are fine.
            let step = format!("{sign}5e-15");
            assert!(parse_step_series_form(&start, &step, 2, "").is_ok());
            let error = parse_step_series_form(&start, &step, 3, "").unwrap_err();
            assert_eq!(
                error,
                StepSeriesError::CoincidentAngles {
                    first: 2,
                    second: 3
                }
            );
            let one_spacing = format!("{sign}7.105427357601002e-15");
            assert!(parse_step_series_form(&start, &one_spacing, 3, "").is_ok());
        }
    }

    #[test]
    fn the_not_a_number_variants_keep_the_trimmed_text() {
        let start = parse_step_series_form(" x ", "1", 1, "").unwrap_err();
        assert_eq!(start, StepSeriesError::StartNotANumber("x".into()));
        assert_eq!(start.to_string(), "Start angle 'x' is not a number.");
        let step = parse_step_series_form("40", " y ", 1, "").unwrap_err();
        assert_eq!(step, StepSeriesError::StepNotANumber("y".into()));
        assert_eq!(step.to_string(), "Angle step 'y' is not a number.");
        let anchor = parse_step_series_form("40", "1", 1, " z ").unwrap_err();
        assert_eq!(anchor, StepSeriesError::AnchorNotANumber("z".into()));
        assert_eq!(anchor.to_string(), "Anchor 'z' is not a number.");
        let long = "é".repeat(41);
        assert_eq!(
            parse_step_series_form("40", &long, 2, "")
                .unwrap_err()
                .to_string(),
            format!("Angle step '{}...' is not a number.", "é".repeat(40))
        );
    }

    #[test]
    fn the_anchor_must_be_positive() {
        for start in ["30", "-30"] {
            for text in ["-0.3", "0", "-0", "1 - 1", "2 - 3"] {
                let error = parse_step_series_form(start, "1", 2, text).unwrap_err();
                assert_eq!(error, StepSeriesError::AnchorNotPositive);
                assert_eq!(error.to_string(), "Anchor must be a positive number.");
            }
            for text in ["inf", "-inf", "NaN"] {
                let error = parse_step_series_form(start, "1", 2, text).unwrap_err();
                assert_eq!(error, StepSeriesError::AnchorNotFinite);
                assert_eq!(error.to_string(), "Anchor must be a finite number.");
            }
            for (text, expected) in [
                (" ", MeetConstraint::MeetExisting),
                ("1 / 4", MeetConstraint::ScaleReference(0.25)),
            ] {
                assert_eq!(
                    parse_step_series_form(start, "1", 2, text).unwrap().3,
                    expected
                );
            }
        }
    }

    #[test]
    fn refused_ladders_leave_linked_and_unlinked_sessions_unchanged() {
        use crate::session::{EditorSession, tests::saved::session_state};

        for generate in [
            EditorSession::generate_step_series,
            EditorSession::generate_step_series_linked,
        ] {
            let mut session = EditorSession::fresh();
            generate(&mut session, "S", "40", "0", 1, "0", "0.5").unwrap();
            session.undo().unwrap().unwrap();
            let before = session_state(&session);
            let zero = "Angle step is 0, so all 2 tiers would sit at the same angle. \
                        Type a step other than 0, or a tier count of 1.";
            for (start, step, count, anchor, expected) in [
                ("40", "-0", 2, "", zero),
                ("40", "2 - 2", 2, "0.5", zero),
                ("40", "1", 2, "-0", "Anchor must be a positive number."),
                (
                    "40",
                    "1e-100",
                    2,
                    "",
                    "Tiers 1 and 2 would sit at the same angle. Increase the size of the angle step.",
                ),
                (
                    "-40",
                    "-5e-15",
                    3,
                    "",
                    "Tiers 2 and 3 would sit at the same angle. Increase the size of the angle step.",
                ),
            ] {
                let error =
                    generate(&mut session, "S", start, step, count, "0", anchor).unwrap_err();
                assert_eq!(error, expected);
                assert_eq!(session_state(&session), before);
            }
        }
    }

    #[test]
    fn each_bad_field_is_named() {
        assert_eq!(
            parse_step_series_form("x", "1", 1, "").unwrap_err(),
            StepSeriesError::StartNotANumber("x".to_string())
        );
        assert!(
            parse_step_series_form("x", "1", 1, "")
                .unwrap_err()
                .to_string()
                .starts_with("Start angle 'x'")
        );
        assert_eq!(
            parse_step_series_form("30", "y", 1, "").unwrap_err(),
            StepSeriesError::StepNotANumber("y".to_string())
        );
        assert_eq!(
            parse_step_series_form("30", "1", 1, "z").unwrap_err(),
            StepSeriesError::AnchorNotANumber("z".to_string())
        );
        assert_eq!(
            parse_step_series_form("inf", "1", 1, "").unwrap_err(),
            StepSeriesError::NotFinite
        );
        assert_eq!(
            parse_step_series_form("30", "1", 1, "inf").unwrap_err(),
            StepSeriesError::AnchorNotFinite
        );
    }

    #[test]
    fn the_count_is_held_to_one_through_the_cap() {
        let cap = i32::try_from(ConstraintTier::MAX_STEP_SERIES).expect("the cap fits an i32");
        assert!(parse_step_series_form("10", "0.5", cap, "").is_ok());
        for bad in [0, -1, cap + 1, i32::MAX, i32::MIN] {
            assert_eq!(
                parse_step_series_form("10", "0.5", bad, "").unwrap_err(),
                StepSeriesError::CountOutOfRange { count: bad },
                "count {bad}"
            );
        }
        assert!(
            parse_step_series_form("10", "0.5", 0, "")
                .unwrap_err()
                .to_string()
                .contains("1 to 64")
        );
    }

    #[test]
    fn a_crown_ladder_must_stay_above_zero_and_within_ninety() {
        // 40, 30, 20, 10, 0: the fifth rung is the table, not a crown facet.
        assert_eq!(
            parse_step_series_form("40", "-10", 5, "").unwrap_err(),
            StepSeriesError::AngleOutOfRange {
                tier: 5,
                angle_deg: 0.0
            }
        );
        // 80, 85, 90 fits; one more rung (95) does not.
        assert!(parse_step_series_form("80", "5", 3, "").is_ok());
        assert_eq!(
            parse_step_series_form("80", "5", 4, "").unwrap_err(),
            StepSeriesError::AngleOutOfRange {
                tier: 4,
                angle_deg: 95.0
            }
        );
        // A start of 0 is already outside the range.
        assert!(matches!(
            parse_step_series_form("0", "1", 1, "").unwrap_err(),
            StepSeriesError::AngleOutOfRange { tier: 1, .. }
        ));
        assert!(matches!(
            parse_step_series_form("91", "0", 1, "").unwrap_err(),
            StepSeriesError::AngleOutOfRange { tier: 1, .. }
        ));
    }

    #[test]
    fn a_pavilion_ladder_keeps_its_sign_and_the_same_limits() {
        assert!(parse_step_series_form("-40", "-5", 10, "").is_ok());
        // -40, -60, -80, -100: past the girdle on the fourth rung.
        assert_eq!(
            parse_step_series_form("-40", "-20", 4, "").unwrap_err(),
            StepSeriesError::AngleOutOfRange {
                tier: 4,
                angle_deg: -100.0
            }
        );
        // -90 is the girdle itself and is allowed.
        assert!(parse_step_series_form("-70", "-10", 3, "").is_ok());
        // -0.0 is the culet, not a pavilion facet.
        assert!(matches!(
            parse_step_series_form("-0", "0", 1, "").unwrap_err(),
            StepSeriesError::AngleOutOfRange { tier: 1, .. }
        ));
    }

    #[test]
    fn a_ladder_may_not_cross_into_the_other_block() {
        // -40, -10, +20: the third rung is a crown facet.
        assert_eq!(
            parse_step_series_form("-40", "30", 3, "").unwrap_err(),
            StepSeriesError::CrossesBlock {
                tier: 3,
                angle_deg: 20.0
            }
        );
        // 10, -5: the second rung is a pavilion facet.
        assert_eq!(
            parse_step_series_form("10", "-15", 2, "").unwrap_err(),
            StepSeriesError::CrossesBlock {
                tier: 2,
                angle_deg: -5.0
            }
        );
    }

    #[test]
    fn the_refusal_messages_show_angles_as_positive_numbers() {
        // The error keeps the stored angle (-100); the message a person reads does not.
        let past_the_girdle = parse_step_series_form("-40", "-20", 4, "").unwrap_err();
        assert_eq!(
            past_the_girdle.to_string(),
            "Tier 4 of the ladder would sit at 100.00\u{b0} -- every generated angle must be \
             more than 0\u{b0} and at most 90\u{b0} from the girdle plane."
        );
        let across = parse_step_series_form("10", "-15", 2, "").unwrap_err();
        assert_eq!(
            across.to_string(),
            "Tier 2 of the ladder would cross the girdle (it would sit at 5.00\u{b0} on the \
             other side of the start angle's block) -- a ladder stays within one block (crown \
             or pavilion)."
        );
    }

    #[test]
    fn a_step_series_decimal_correction_names_the_field() {
        use StepSeriesField::{Anchor, AngleStep, StartAngle};

        for (start, step, anchor, field, label) in [
            (" 1,5 + 0.5 ", "1", "1", StartAngle, "Start angle"),
            ("41", " 1,5 + 0.5 ", "1", AngleStep, "Angle step"),
            ("41", "1", " 1,5 + 0.5 ", Anchor, "Anchor"),
        ] {
            let error = parse_step_series_form(start, step, 2, anchor).unwrap_err();
            assert_eq!(
                error,
                StepSeriesError::CommaDecimal {
                    field,
                    text: "1,5 + 0.5".into(),
                    corrected: "1.5 + 0.5".into(),
                }
            );
            assert_eq!(
                error.to_string(),
                format!("{label} '1,5 + 0.5' uses a comma as the decimal mark: type 1.5 + 0.5.")
            );
        }
        assert_eq!(
            parse_step_series_form("1,5", "1,5", 2, "1,5").unwrap(),
            (1.5, 1.5, 2, MeetConstraint::ScaleReference(1.5))
        );
    }

    #[test]
    fn the_numeric_fields_take_arithmetic() {
        let (start, step, count, constraint) =
            parse_step_series_form("40 + 2", " -(1 / 2) ", 3, "0.3 + 0.02").expect("parses");
        assert_eq!(start.to_bits(), 42.0_f64.to_bits());
        assert_eq!(step.to_bits(), (-0.5_f64).to_bits());
        assert_eq!(count, 3);
        assert_eq!(constraint, MeetConstraint::ScaleReference(0.32));
    }

    #[test]
    fn a_calculation_that_fails_names_its_field() {
        let error = parse_step_series_form("40", "1 / 0", 3, "").unwrap_err();
        assert_eq!(
            error.to_string(),
            "Angle step '1 / 0' cannot be calculated: it divides by zero."
        );
        let error = parse_step_series_form("40", "1", 3, "(2").unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("Anchor '(2' cannot be calculated:"),
            "{error}"
        );
        let error = parse_step_series_form("4 0 +", "1", 3, "").unwrap_err();
        assert!(
            error.to_string().starts_with("Start angle '4 0 +'"),
            "{error}"
        );
    }

    #[test]
    fn the_error_text_converts_to_a_string() {
        let message: String = StepSeriesError::NotFinite.into();
        assert_eq!(
            message,
            "Start angle and angle step must be finite numbers."
        );
    }
}
