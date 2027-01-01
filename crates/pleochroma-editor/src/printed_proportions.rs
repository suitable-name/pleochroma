//! The design settings panel's "Printed Proportions" form: the five figures (Vol/W^3,
//! L/W, C/W, P/W, H/W) that a printed sheet lists, parsed from their text fields.
//!
//! Each field takes a number or arithmetic over constants, such as `3 / 2`.
//! The editor returns one optional positive value for each printed ratio in
//! [`ExternalProportions`]. A blank field leaves that measurement unspecified.

use crate::loading::eval_number;
use pleochroma::geometry::stone_metrics::ExternalProportions;

/// One of the five printed proportions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintedFigure {
    /// Volume over width cubed.
    VolW3,
    /// Length over width.
    Lw,
    /// Crown height over width.
    Cw,
    /// Pavilion depth over width.
    Pw,
    /// Total height over width.
    Hw,
}

impl PrintedFigure {
    /// The five figures in the order of the form.
    pub const ALL: [Self; 5] = [Self::VolW3, Self::Lw, Self::Cw, Self::Pw, Self::Hw];

    /// The stored key of this figure.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::VolW3 => "vol-w3",
            Self::Lw => "lw",
            Self::Cw => "cw",
            Self::Pw => "pw",
            Self::Hw => "hw",
        }
    }

    /// The figure with exactly this key.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|figure| figure.key() == key)
    }

    /// The name of the figure as it is shown.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::VolW3 => "Vol/W\u{b3}",
            Self::Lw => "L/W",
            Self::Cw => "C/W",
            Self::Pw => "P/W",
            Self::Hw => "H/W",
        }
    }

    /// This figure of `printed`.
    #[must_use]
    pub const fn of(self, printed: &ExternalProportions) -> Option<f64> {
        match self {
            Self::VolW3 => printed.vol_w3,
            Self::Lw => printed.lw,
            Self::Cw => printed.cw,
            Self::Pw => printed.pw,
            Self::Hw => printed.hw,
        }
    }

    /// `printed` with this figure set to `value`; `None` when no figure is left.
    #[must_use]
    pub fn with(
        self,
        printed: Option<ExternalProportions>,
        value: Option<f64>,
    ) -> Option<ExternalProportions> {
        let mut next = printed.unwrap_or_default();
        match self {
            Self::VolW3 => next.vol_w3 = value,
            Self::Lw => next.lw = value,
            Self::Cw => next.cw = value,
            Self::Pw => next.pw = value,
            Self::Hw => next.hw = value,
        }
        Self::ALL
            .iter()
            .any(|figure| figure.of(&next).is_some())
            .then_some(next)
    }

    /// The shortest text that reads back as the same number; empty for a missing figure.
    #[must_use]
    pub fn text(self, printed: Option<&ExternalProportions>) -> String {
        printed
            .and_then(|printed| self.of(printed))
            .map_or_else(String::new, |value| format!("{value}"))
    }
}

/// Parses one field: `None` for blank text, `Some(value)` for a finite positive number.
///
/// # Errors
///
/// A ready-to-show message naming `label` when `text` is non-blank but does not
/// parse as a finite positive number.
pub fn parse_printed_proportions_field(label: &str, text: &str) -> Result<Option<f64>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let value = eval_number(trimmed, None).map_err(|error| error.message(label, trimmed))?;
    if !value.is_finite() || value <= 0.0 {
        return Err(format!("{label} must be a positive number."));
    }
    Ok(Some(value))
}

/// Parses the panel's five text fields into [`ExternalProportions`], the same shape a
/// catalogue row's measured columns produce.
///
/// # Errors
///
/// The first field (in `vol_w3, lw, cw, pw, hw` order) that fails to parse, via
/// [`parse_printed_proportions_field`].
pub fn parse_printed_proportions_form(
    vol_w3: &str,
    lw: &str,
    cw: &str,
    pw: &str,
    hw: &str,
) -> Result<ExternalProportions, String> {
    Ok(ExternalProportions {
        vol_w3: parse_printed_proportions_field(PrintedFigure::VolW3.label(), vol_w3)?,
        lw: parse_printed_proportions_field(PrintedFigure::Lw.label(), lw)?,
        cw: parse_printed_proportions_field(PrintedFigure::Cw.label(), cw)?,
        pw: parse_printed_proportions_field(PrintedFigure::Pw.label(), pw)?,
        hw: parse_printed_proportions_field(PrintedFigure::Hw.label(), hw)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_round_trips_and_changes_alone() {
        let start = ExternalProportions {
            vol_w3: Some(1.3),
            lw: Some(1.05),
            cw: Some(0.1),
            pw: Some(1.333_333_333_333_333_3),
            hw: Some(0.6),
        };
        let bits = |figure: Option<f64>| figure.map(f64::to_bits);
        for figure in PrintedFigure::ALL {
            assert_eq!(PrintedFigure::from_key(figure.key()), Some(figure));
            let text = figure.text(Some(&start));
            let read = parse_printed_proportions_field(figure.label(), &text).unwrap();
            assert_eq!(bits(read), bits(figure.of(&start)), "{text}");
            let set = figure.with(Some(start), Some(2.5)).unwrap();
            let cleared = figure.with(Some(start), None).unwrap();
            for other in PrintedFigure::ALL {
                if other == figure {
                    assert_eq!(bits(other.of(&set)), bits(Some(2.5)));
                    assert_eq!(other.of(&cleared), None);
                } else {
                    assert_eq!(bits(other.of(&set)), bits(other.of(&start)));
                    assert_eq!(bits(other.of(&cleared)), bits(other.of(&start)));
                }
            }
        }
        let only = PrintedFigure::Lw.with(None, Some(1.1)).expect("one figure");
        assert_eq!(bits(only.lw), bits(Some(1.1)));
        assert!(PrintedFigure::Lw.with(None, None).is_none());
        assert!(PrintedFigure::Lw.with(Some(only), None).is_none());
        assert_eq!(PrintedFigure::Lw.text(None), "");
        assert_eq!(
            PrintedFigure::Lw.text(Some(&ExternalProportions::default())),
            ""
        );
        assert_eq!(PrintedFigure::from_key("x"), None);
        assert_eq!(PrintedFigure::from_key("LW"), None);
        assert_eq!(
            PrintedFigure::ALL.map(PrintedFigure::key),
            ["vol-w3", "lw", "cw", "pw", "hw"]
        );
        assert_eq!(
            PrintedFigure::ALL.map(PrintedFigure::label),
            ["Vol/W\u{b3}", "L/W", "C/W", "P/W", "H/W"]
        );
        assert_eq!(
            PrintedFigure::ALL.map(|figure| figure.text(Some(&start))),
            ["1.3", "1.05", "0.1", "1.3333333333333333", "0.6"]
        );
    }

    #[test]
    fn a_printed_proportion_is_optional_but_must_be_finite_and_positive() {
        for blank in ["", "  \t "] {
            assert_eq!(parse_printed_proportions_field("L/W", blank), Ok(None));
        }
        assert_eq!(
            parse_printed_proportions_field("L/W", "  1.25  "),
            Ok(Some(1.25))
        );
        assert_eq!(
            parse_printed_proportions_field("C/W", " wide ").unwrap_err(),
            "C/W 'wide' is not a number."
        );
        for text in [
            "0", "-0", "-1", "NaN", "inf", "-inf", "1e999", "2 - 2", "2 - 3",
        ] {
            assert_eq!(
                parse_printed_proportions_field("P/W", text).unwrap_err(),
                "P/W must be a positive number.",
                "{text}"
            );
        }
    }

    #[test]
    fn the_printed_proportion_fields_take_arithmetic() {
        assert_eq!(
            parse_printed_proportions_field("L/W", "3 / 2"),
            Ok(Some(1.5))
        );
        assert_eq!(
            parse_printed_proportions_field("L/W", "1 / 0").unwrap_err(),
            "L/W '1 / 0' cannot be calculated: it divides by zero."
        );
        assert_eq!(
            parse_printed_proportions_field("C/W", " 0,25 + 0.5 ").unwrap_err(),
            "C/W '0,25 + 0.5' uses a comma as the decimal mark: type 0.25 + 0.5."
        );
        assert_eq!(
            parse_printed_proportions_field("C/W", " 0,25 "),
            Ok(Some(0.25))
        );
        let form =
            parse_printed_proportions_form(" 1 / 8 ", "1 + 1 / 2", "(1 + 1) / 8", "3 / 8", "5 / 8")
                .unwrap();
        assert_eq!(form.vol_w3, Some(0.125));
        assert_eq!(form.lw, Some(1.5));
        assert_eq!(form.cw, Some(0.25));
        assert_eq!(form.pw, Some(0.375));
        assert_eq!(form.hw, Some(0.625));
    }

    #[test]
    fn blank_measurements_stay_absent_in_the_form() {
        let form = parse_printed_proportions_form(" ", "", "1", " ", "").unwrap();
        assert_eq!(form.vol_w3, None);
        assert_eq!(form.lw, None);
        assert_eq!(form.cw, Some(1.0));
        assert_eq!(form.pw, None);
        assert_eq!(form.hw, None);
    }

    #[test]
    fn the_first_bad_printed_proportion_names_its_own_field() {
        for (index, label) in ["Vol/W³", "L/W", "C/W", "P/W", "H/W"].iter().enumerate() {
            let mut fields = ["1"; 5];
            fields[index] = "1 / 0";
            for later in ["1", "bad"] {
                fields[index + 1..].fill(later);
                let [volume, length, crown, pavilion, height] = fields;
                assert_eq!(
                    parse_printed_proportions_form(volume, length, crown, pavilion, height)
                        .unwrap_err(),
                    format!("{label} '1 / 0' cannot be calculated: it divides by zero.")
                );
            }
        }
    }
}
