//! Arithmetic in the editor's number fields: `41 + 0.5`, `(90 - 41) / 2`, `-2 * 3`.
//!
//! [`eval_number`] reads scalar inputs such as angles, dimensions, ratios and
//! printed proportions. Index lists and their shorthands take literal numbers,
//! and a symmetry order takes a literal whole number. A comma between digits
//! is a decimal mark outside bracketed tier names. An expression can use comma
//! or point decimal marks throughout.
//! Plain numbers retain the value from `str::parse::<f64>`, even `NaN` or `inf`,
//! so each field can explain its own finite-value requirement.
//! With a lookup, a single tier name (`P1`, `[Main Cut]`, `-P1`) also gives a value.
//! Without one, text that is neither a number nor a calculation is
//! [`NumberExprError::NotANumber`]. Calculations use the tier relation parser
//! ([`pleochroma_cut_core::design::Expr`]).

use pleochroma_cut_core::design::{
    Expr, ExprError, MAX_RELATION_CHARS, RawName, decimal_points, has_decimal_point, snap_noise,
};
use std::fmt;

/// Maximum number of characters quoted from a numeric field or index entry.
pub(super) const ECHO_LIMIT: usize = 40;

/// Quote only a prefix, counting Unicode scalar values rather than bytes.
pub(super) fn echo(text: &str) -> String {
    echo_chars(text.trim().chars())
}

/// Also handles an index shorthand made of two tokens without joining a large input.
pub(super) fn echo_chars(mut chars: impl Iterator<Item = char>) -> String {
    let mut shown: String = chars.by_ref().take(ECHO_LIMIT).collect();
    if chars.next().is_some() {
        shown.push_str("...");
    }
    shown
}

/// Why [`eval_number`] could not give a number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NumberExprError {
    /// The text is neither a number nor a calculation (see [`Self::message`]).
    NotANumber,
    /// The text mixes a decimal comma with a decimal point. Replacing the decimal
    /// commas with points gives a finite result.
    CommaDecimal {
        /// The complete corrected input, including any bracketed tier names.
        corrected: String,
    },
    /// The text looks like a calculation but cannot be done; the reason is a plain
    /// English phrase without a final full stop ("there is no tier called 'X'").
    Invalid(String),
}

impl NumberExprError {
    /// The message for a field called `label` that held `text`.
    ///
    /// Quoted text is trimmed and limited to 40 characters followed by `...` if
    /// shortened. A decimal correction is shown only when it fits in full.
    #[must_use]
    pub fn message(&self, label: &str, text: &str) -> String {
        let text = echo(text);
        match self {
            Self::NotANumber => format!("{label} '{text}' is not a number."),
            Self::CommaDecimal { corrected } => {
                format!("{label} {}", comma_message(&text, corrected))
            }
            Self::Invalid(reason) => format!("{label} '{text}' cannot be calculated: {reason}."),
        }
    }
}

impl fmt::Display for NumberExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotANumber => f.write_str("that is not a number"),
            Self::CommaDecimal { .. } => f.write_str("it uses a comma as the decimal mark"),
            Self::Invalid(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for NumberExprError {}

/// `text` is the bounded echo. Never ask the cutter to type an incomplete value.
pub(super) fn comma_message(text: &str, corrected: &str) -> String {
    let suggestion = if corrected.chars().nth(ECHO_LIMIT).is_some() {
        "a period instead"
    } else {
        corrected
    };
    format!("'{text}' uses a comma as the decimal mark: type {suggestion}.")
}

/// Resolves a tier name to its value or explains why the name is missing or ambiguous.
pub type NameValues<'a> = &'a dyn Fn(&str) -> Result<f64, ExprError>;

/// Reads `text` as a number or as arithmetic over numbers.
///
/// `names`, when given, accepts a name alone or in arithmetic (`P1`, `[Main Cut]`,
/// `P1 - 2`). Without a lookup a name is an error.
///
/// # Errors
///
/// [`NumberExprError::CommaDecimal`] suggests a period when the expression mixes
/// decimal commas and points and the correction evaluates to a finite number.
/// Otherwise nonnumeric text gives
/// [`NumberExprError::NotANumber`] and failed calculations or unresolved
/// names give [`NumberExprError::Invalid`].
pub fn eval_number(text: &str, names: Option<NameValues<'_>>) -> Result<f64, NumberExprError> {
    let trimmed = text.trim();
    if trimmed.contains(',')
        && let Some(corrected) = decimal_points(trimmed)
        && let Ok(value) = evaluate(&corrected, names)
        && value.is_finite()
    {
        if has_decimal_point(trimmed) {
            return Err(NumberExprError::CommaDecimal { corrected });
        }
        return Ok(value);
    }
    evaluate(trimmed, names)
}

/// Parse once, without offering another correction.
fn evaluate(trimmed: &str, names: Option<NameValues<'_>>) -> Result<f64, NumberExprError> {
    if let Ok(value) = trimmed.parse::<f64>() {
        return Ok(value);
    }
    if trimmed.starts_with('=') {
        return Err(NumberExprError::Invalid(
            "a leading '=' makes a relation, which only a tier's angle can use".to_owned(),
        ));
    }
    if names.is_none() && !has_operator(trimmed) {
        return Err(NumberExprError::NotANumber);
    }
    let syntax_tree = Expr::<RawName>::parse_syntax(trimmed, MAX_RELATION_CHARS)
        .map_err(|error| NumberExprError::Invalid(error.to_string()))?;
    let mut lookup = |name: &RawName| -> Result<f64, ExprError> {
        match (name, names) {
            (RawName::Bare(word) | RawName::Bracketed(word), Some(names)) => names(word),
            (other, _) => Err(ExprError::UnknownName(format!(
                "'{}' is not a number",
                echo(&other.text())
            ))),
        }
    };
    syntax_tree
        .eval(&mut lookup)
        .map(snap_noise)
        .map_err(|error| NumberExprError::Invalid(error.to_string()))
}

/// Whether `text` holds an operator or bracket beyond one leading sign.
fn has_operator(text: &str) -> bool {
    let body = text.strip_prefix(['+', '-']).unwrap_or(text);
    body.contains(['+', '-', '*', '/', '(', ')'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> f64 {
        eval_number(text, None).expect("a number")
    }

    #[test]
    fn plain_numbers_come_back_exactly_as_parse_gives_them() {
        assert_eq!(value("-41.0").to_bits(), (-41.0_f64).to_bits());
        assert_eq!(value(" 12 ").to_bits(), 12.0_f64.to_bits());
        assert_eq!(value("90.01").to_bits(), 90.01_f64.to_bits());
        assert_eq!(value("-90").to_bits(), (-90.0_f64).to_bits());
        assert_eq!(value("1e-3").to_bits(), 1e-3_f64.to_bits());
        assert_eq!(value("+5").to_bits(), 5.0_f64.to_bits());
        // Each field reports non-finite numbers in its own terms.
        assert!(value("NaN").is_nan());
        assert_eq!(value("inf"), f64::INFINITY);
    }

    #[test]
    fn text_that_is_no_number_and_no_calculation_is_not_a_number() {
        for text in ["x", "", "  ", "12abc", "1.2.3", "- 41", "1e", "P1"] {
            let error = eval_number(text, None).expect_err("not a number");
            assert_eq!(error, NumberExprError::NotANumber, "{text:?}");
        }
        assert_eq!(
            NumberExprError::NotANumber.message("Angle", "  x "),
            "Angle 'x' is not a number."
        );
    }

    #[test]
    fn a_long_input_is_shortened_in_the_message() {
        let error = NumberExprError::NotANumber;
        let message = error.message("Angle", &"x".repeat(1000));
        assert!(message.chars().count() < 80);
        assert!(message.ends_with("...' is not a number."));
        assert_eq!(
            message,
            format!("Angle '{}...' is not a number.", "x".repeat(40))
        );

        let forty = "🍎".repeat(40);
        assert_eq!(
            error.message("Angle", &format!("  {forty}  ")),
            format!("Angle '{forty}' is not a number.")
        );
        assert_eq!(
            NumberExprError::Invalid("missing operand".into())
                .message("Depth", &format!("  {forty}x  ")),
            format!("Depth '{forty}...' cannot be calculated: missing operand.")
        );
    }

    #[test]
    fn a_decimal_comma_is_read_and_a_mixed_text_is_not() {
        use crate::loading::{FormField, parse_angle_only};

        for (text, expected) in [
            ("6,5", 6.5_f64),
            (" -41,5 ", -41.5),
            ("41,5 + 0,25", 41.75),
            ("1,544", 1.544),
            ("(90 - 41,5) / 2", 24.25),
            ("0,1 + 0,2", 0.3),
        ] {
            assert_eq!(value(text).to_bits(), expected.to_bits(), "{text}");
        }

        for (text, corrected) in [
            ("41,5 + 0.25", "41.5 + 0.25"),
            ("1.5 * 2,5", "1.5 * 2.5"),
        ] {
            let error = eval_number(text, None).unwrap_err();
            assert_eq!(
                error,
                NumberExprError::CommaDecimal {
                    corrected: corrected.into(),
                }
            );
            assert_eq!(error.to_string(), "it uses a comma as the decimal mark");
        }

        for text in ["1,2,3", "1.234,5"] {
            assert_eq!(eval_number(text, None), Err(NumberExprError::NotANumber));
        }

        let error = parse_angle_only("  41,5 + 0.25  ").unwrap_err();
        assert_eq!(error.field, FormField::Angle);
        assert_eq!(
            error.message,
            "Angle '41,5 + 0.25' uses a comma as the decimal mark: type 41.5 + 0.25."
        );
        assert_eq!(parse_angle_only("41,5"), Ok(41.5));
    }

    #[test]
    fn a_decimal_correction_keeps_commas_inside_tier_names() {
        let tier = |name: &str| {
            matches!(name, "Main 1,2" | "Main 1.2")
                .then_some(40.0)
                .ok_or_else(|| ExprError::UnknownName(name.into()))
        };
        assert_eq!(eval_number("[Main 1,2]", Some(&tier)), Ok(40.0));
        for text in [
            "[Main 1,2] + 1,5",
            "[Main 1.2] + 1,5",
            "[Main 1,2] + 1.5",
        ] {
            assert_eq!(eval_number(text, Some(&tier)), Ok(41.5), "{text}");
        }
        assert_eq!(
            eval_number("[Main 1,2] + 1,5 + 0.5", Some(&tier)),
            Err(NumberExprError::CommaDecimal {
                corrected: "[Main 1,2] + 1.5 + 0.5".into()
            })
        );
        assert!(matches!(
            eval_number("[Other 1,2] + 1,5", Some(&tier)),
            Err(NumberExprError::Invalid(_))
        ));
    }

    #[test]
    fn a_failed_or_nonfinite_correction_keeps_the_ordinary_error() {
        for text in [
            ",5",
            "5,",
            "1, 2",
            "1,2,3",
            "1,5e999",
            "1,2 / 0",
            "1,2 +",
            "1,2e308 * 10",
        ] {
            let ordinary = evaluate(text, None).unwrap_err();
            assert_eq!(eval_number(text, None), Err(ordinary), "{text}");
        }
    }

    #[test]
    fn a_long_correction_never_suggests_typing_a_truncated_number() {
        let forty = format!("1,{} + 0.5", "0".repeat(32));
        let corrected = forty.replace(',', ".");
        assert_eq!(
            eval_number(&forty, None)
                .unwrap_err()
                .message("Depth", &forty),
            format!("Depth '{forty}' uses a comma as the decimal mark: type {corrected}.")
        );
        let long = format!("1,{} + 0.5", "0".repeat(33));
        let error = eval_number(&long, None).unwrap_err();
        assert_eq!(
            error,
            NumberExprError::CommaDecimal {
                corrected: long.replace(',', "."),
            }
        );
        let prefix: String = long.chars().take(40).collect();
        assert_eq!(
            error.message("Depth", &long),
            format!("Depth '{prefix}...' uses a comma as the decimal mark: type a period instead.")
        );
        assert_eq!(value("1,5"), 1.5);
    }

    #[test]
    fn arithmetic_follows_the_usual_precedence() {
        assert_eq!(value("41 + 0.5"), 41.5);
        assert_eq!(value("2 + 3 * 4"), 14.0);
        assert_eq!(value("(2 + 3) * 4"), 20.0);
        assert_eq!(value("10 - 4 - 3"), 3.0);
        assert_eq!(value("100 / 4 / 5"), 5.0);
        assert_eq!(value("-2 * 3"), -6.0);
        assert_eq!(value("-(2 + 3)"), -5.0);
        assert_eq!(value("2 * -3"), -6.0);
        assert_eq!(value("(90 - 41) / 2"), 24.5);
    }

    #[test]
    fn float_noise_is_snapped_away() {
        assert_eq!(value("0.1 + 0.2").to_bits(), 0.3_f64.to_bits());
        assert_eq!(value("40 + 3 * 0.1").to_bits(), 40.3_f64.to_bits());
    }

    #[test]
    fn a_broken_calculation_says_why() {
        for (text, needle) in [
            ("1 / 0", "divides by zero"),
            ("(1 + 2", "("),
            ("1 +", "missing"),
            ("2 3 + 1", "put +"),
            ("1 + x", "is not a number"),
        ] {
            match eval_number(text, None) {
                Err(NumberExprError::Invalid(reason)) => {
                    assert!(reason.contains(needle), "{text:?}: {reason}");
                }
                other => panic!("{text:?}: expected Invalid, got {other:?}"),
            }
        }
        let error = eval_number("1 / 0", None).expect_err("divides by zero");
        assert_eq!(
            error.message("Step", " 1 / 0 "),
            "Step '1 / 0' cannot be calculated: it divides by zero."
        );
    }

    #[test]
    fn a_result_that_is_not_finite_is_refused() {
        assert!(matches!(
            eval_number("1e308 * 10", None),
            Err(NumberExprError::Invalid(_))
        ));
    }

    fn lookup(name: &str) -> Result<f64, ExprError> {
        (name == "P1")
            .then_some(41.0)
            .ok_or_else(|| ExprError::UnknownName(format!("there is no tier called '{name}'")))
    }

    #[test]
    fn a_lone_name_resolves_when_a_lookup_is_given() {
        assert_eq!(eval_number("P1", Some(&lookup)), Ok(41.0));
        assert_eq!(eval_number("[P1]", Some(&lookup)), Ok(41.0));
        assert_eq!(eval_number("-P1", Some(&lookup)), Ok(-41.0));
        assert_eq!(
            eval_number("Q9", Some(&lookup)),
            Err(NumberExprError::Invalid(
                "there is no tier called 'Q9'".into()
            ))
        );
        assert_eq!(eval_number("[P1]", None), Err(NumberExprError::NotANumber));
        assert_eq!(
            eval_number("=P1", Some(&lookup)),
            Err(NumberExprError::Invalid(
                "a leading '=' makes a relation, which only a tier's angle can use".into()
            ))
        );
    }

    #[test]
    fn names_resolve_only_when_a_lookup_is_given() {
        assert_eq!(eval_number("P1 - 2", Some(&lookup)), Ok(39.0));
        assert_eq!(eval_number("[P1] + 0.5", Some(&lookup)), Ok(41.5));
        match eval_number("P2 - 2", Some(&lookup)) {
            Err(NumberExprError::Invalid(reason)) => {
                assert_eq!(reason, "there is no tier called 'P2'");
            }
            other => panic!("expected Invalid, got {other:?}"),
        }
        assert!(matches!(
            eval_number("P1 - 2", None),
            Err(NumberExprError::Invalid(_))
        ));
    }

    #[test]
    fn overlong_text_is_refused() {
        let any_name = |_: &str| Ok(41.0);
        let long_name = "A".repeat(MAX_RELATION_CHARS + 1);
        assert!(matches!(
            eval_number(&long_name, Some(&any_name)),
            Err(NumberExprError::Invalid(_))
        ));
        let long = format!("1{}", " + 1".repeat(200));
        assert!(matches!(
            eval_number(&long, None),
            Err(NumberExprError::Invalid(_))
        ));
    }
}
