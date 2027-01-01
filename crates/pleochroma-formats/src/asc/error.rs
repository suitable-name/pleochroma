//! [`AscParseError`]: everything that can go wrong parsing an `.asc` file's cutting
//! instructions with [`super::parse_asc`].

use std::fmt;

/// Errors from [`super::parse_asc`].
///
/// Each variant's [`Display`](fmt::Display) gives the human-readable message, so callers
/// that print it or match on its substrings keep working. Match on the variant to branch
/// on a specific failure, such as a missing header versus a bad numeric token.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum AscParseError {
    /// `content` was empty or contained only whitespace.
    EmptyInput,
    /// A `g` (gear) line had fewer than the two required fields (tooth count,
    /// index offset). `text` is the offending line, trimmed.
    GearLineMissingFields { line: usize, text: String },
    /// The `g` line's tooth-count field did not parse as a number.
    GearTeethNotNumeric { line: usize, token: String },
    /// The `g` line's index-offset field (the wheel's offset in teeth) did not parse as a
    /// number.
    GearIndexOffsetNotNumeric { line: usize, token: String },
    /// A `y` (symmetry) line had fewer than the two required fields (order, mirror
    /// flag). `text` is the offending line, trimmed.
    SymmetryLineMissingFields { line: usize, text: String },
    /// The `y` line's order field did not parse as a number.
    SymmetryOrderNotNumeric { line: usize, token: String },
    /// An `I` (refractive index) line had no value at all.
    RefractiveIndexMissing { line: usize },
    /// The `I` line's value did not parse as a number.
    RefractiveIndexNotNumeric { line: usize, token: String },
    /// A field required to be a whole number (the `g` line's gear tooth count, or the
    /// `y` line's symmetry order) was fractional or out of range. `field` names which
    /// one (e.g. `"gear tooth count"`, `"symmetry order"`).
    NotWholeNumber {
        line: usize,
        field: &'static str,
        token: String,
        value: f64,
    },
    /// The `g` line's gear tooth count was exactly zero. `phi = 2*pi*index/gear_teeth_abs()`
    /// (see [`super::AscSchedule::gear_teeth_abs`]) divides by this value downstream, so a
    /// zero-tooth gear is nonsensical, not merely unusual.
    GearTeethZero { line: usize },
    /// The `g` line's gear tooth count was larger in magnitude than
    /// [`AscParseError::MAX_GEAR_TEETH`]. Real index gears have a few hundred teeth
    /// at most, and every consumer that draws the wheel does work per tooth, so a
    /// count in the billions is a hostile file, not a gear.
    GearTeethTooLarge {
        /// 1-based line of the `g` record.
        line: usize,
        /// The tooth count as written (sign kept).
        teeth: i32,
    },
    /// The `y` line's mirror-flag field was neither `y` nor `n` (case-insensitive).
    MirrorFlagInvalid { line: usize, token: String },
    /// The file had no `g` (gear teeth) header line at all.
    MissingGearLine,
    /// The file had no `y` (symmetry) header line at all.
    MissingSymmetryLine,
    /// The file had no `I` (refractive index) header line at all.
    MissingRefractiveIndexLine,
    /// The file contained no valid `a` (facet tier) records.
    NoTierRecords,
    /// An `a` record had fewer than the two required fields (angle, mast distance).
    TierRecordTooShort { line: usize, field_count: usize },
    /// An `a` record's angle field did not parse as a number.
    AngleNotNumeric { line: usize, token: String },
    /// An `a` record's mast-distance field did not parse as a number.
    MastNotNumeric { line: usize, token: String },
    /// A field that must be finite (an `a` record's angle, mast, or an index-wheel
    /// position; the `I` (refractive index) line; or the `g` line's index offset)
    /// parsed to `NaN` or an infinity. These fields feed the meet solver and stone
    /// measurement directly, where a non-finite value silently poisons a result
    /// (e.g. a "converged" solve with a `NaN` mast) instead of failing loudly, so
    /// they are rejected here instead.
    NonFiniteValue {
        line: usize,
        field: &'static str,
        token: String,
        value: f64,
    },
    /// A field that [`Self::NonFiniteValue`] covers parsed to a finite number beyond 1e6 in
    /// magnitude. Such a value overflows to an infinity or `NaN` in the first product
    /// downstream (an index angle, a mast squared), so it is rejected like one.
    ValueTooLarge {
        line: usize,
        field: &'static str,
        token: String,
        value: f64,
    },
    /// The `y` line's symmetry order was exactly zero. Every azimuth computation in
    /// the crate divides by the symmetry order (directly or via the gear-tooth
    /// count it partitions), so a zero order is nonsensical, not merely unusual.
    SymmetryOrderZero { line: usize },
    /// The `y` line's symmetry order was larger than [`AscParseError::MAX_GEAR_TEETH`].
    /// An order above the tooth count of any real gear has no meaning, and consumers
    /// walk the orbit of an order (one entry per step), so a count in the billions
    /// is a hostile file, not a design.
    SymmetryOrderTooLarge {
        /// 1-based line of the `y` record.
        line: usize,
        /// The order as written.
        order: u32,
    },
    /// The `I` line's refractive index was not greater than `1.0`. A refractive
    /// index of `1.0` or less has no physical meaning for a faceted gemstone (it is
    /// the index of a vacuum), and a negative one is nonsensical outright.
    RefractiveIndexOutOfRange { line: usize, value: f64 },
}

impl AscParseError {
    /// The largest gear tooth count (in magnitude) and the largest symmetry order
    /// [`super::parse_asc`] accepts: an order above the tooth count has no meaning, so
    /// one bound serves both. The `.gem`/`.gcs` converters substitute a default beyond
    /// it, so their text always parses.
    pub const MAX_GEAR_TEETH: u32 = 720;

    /// The one-based input line, or `None` for errors about the entire schedule.
    #[must_use]
    pub const fn line(&self) -> Option<usize> {
        match self {
            Self::GearLineMissingFields { line, .. }
            | Self::GearTeethNotNumeric { line, .. }
            | Self::GearIndexOffsetNotNumeric { line, .. }
            | Self::SymmetryLineMissingFields { line, .. }
            | Self::SymmetryOrderNotNumeric { line, .. }
            | Self::RefractiveIndexMissing { line }
            | Self::RefractiveIndexNotNumeric { line, .. }
            | Self::NotWholeNumber { line, .. }
            | Self::GearTeethZero { line }
            | Self::GearTeethTooLarge { line, .. }
            | Self::MirrorFlagInvalid { line, .. }
            | Self::TierRecordTooShort { line, .. }
            | Self::AngleNotNumeric { line, .. }
            | Self::MastNotNumeric { line, .. }
            | Self::NonFiniteValue { line, .. }
            | Self::ValueTooLarge { line, .. }
            | Self::SymmetryOrderZero { line }
            | Self::SymmetryOrderTooLarge { line, .. }
            | Self::RefractiveIndexOutOfRange { line, .. } => Some(*line),
            Self::EmptyInput
            | Self::MissingGearLine
            | Self::MissingSymmetryLine
            | Self::MissingRefractiveIndexLine
            | Self::NoTierRecords => None,
        }
    }

    /// The parser's explanation without the line prefix added by [`Display`](fmt::Display).
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::EmptyInput => "empty input".to_owned(),
            Self::GearLineMissingFields { text, .. } => {
                format!("'g' (gear) line needs a tooth count and an index offset, got {text:?}")
            }
            Self::GearTeethNotNumeric { token, .. } => {
                format!("gear tooth count {token:?} is not numeric")
            }
            Self::GearIndexOffsetNotNumeric { token, .. } => {
                format!("gear index offset {token:?} is not a number of teeth")
            }
            Self::SymmetryLineMissingFields { text, .. } => {
                format!("'y' (symmetry) line needs an order and a mirror flag, got {text:?}")
            }
            Self::SymmetryOrderNotNumeric { token, .. } => {
                format!("symmetry order {token:?} is not numeric")
            }
            Self::RefractiveIndexMissing { .. } => {
                "'I' (refractive index) line has no value".to_owned()
            }
            Self::RefractiveIndexNotNumeric { token, .. } => {
                format!("refractive index {token:?} is not numeric")
            }
            Self::NotWholeNumber {
                field,
                token,
                value,
                ..
            } => format!("{field} {token:?} must be a whole number in range, got {value}"),
            Self::GearTeethZero { .. } => "'g' (gear) tooth count must not be zero".to_owned(),
            Self::GearTeethTooLarge { teeth, .. } => format!(
                "'g' (gear) tooth count {teeth} exceeds the limit of {} teeth",
                Self::MAX_GEAR_TEETH
            ),
            Self::MirrorFlagInvalid { token, .. } => {
                format!("'y' (symmetry) line's mirror flag {token:?} is neither 'y' nor 'n'")
            }
            Self::MissingGearLine => "missing required 'g' (gear teeth) header line".to_owned(),
            Self::MissingSymmetryLine => "missing required 'y' (symmetry) header line".to_owned(),
            Self::MissingRefractiveIndexLine => {
                "missing required 'I' (refractive index) header line".to_owned()
            }
            Self::NoTierRecords => "no valid 'a' (facet tier) records found".to_owned(),
            Self::TierRecordTooShort { field_count, .. } => format!(
                "'a' record needs at least an angle and a mast distance, got {field_count} field(s)"
            ),
            Self::AngleNotNumeric { token, .. } => format!("angle {token:?} is not numeric"),
            Self::MastNotNumeric { token, .. } => format!("mast distance {token:?} is not numeric"),
            Self::NonFiniteValue {
                field,
                token,
                value,
                ..
            } => format!("{field} {token:?} must be finite, got {value}"),
            Self::ValueTooLarge { field, token, .. } => {
                format!("{field} {token:?} is beyond 1e6 in magnitude")
            }
            Self::SymmetryOrderZero { .. } => "'y' (symmetry) order must not be zero".to_owned(),
            Self::SymmetryOrderTooLarge { order, .. } => format!(
                "'y' (symmetry) order {order} exceeds the limit of {}",
                Self::MAX_GEAR_TEETH
            ),
            Self::RefractiveIndexOutOfRange { value, .. } => {
                format!("refractive index {value} must be greater than 1.0")
            }
        }
    }
}

impl fmt::Display for AscParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line() {
            write!(f, "line {line}: ")?;
        }
        f.write_str(&self.message())
    }
}

impl std::error::Error for AscParseError {}
