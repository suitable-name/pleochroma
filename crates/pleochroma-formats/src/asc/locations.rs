//! Physical record locations for callers that report problems in editable text.

use super::{AscParseError, AscSchedule, parse::parse_records};

/// One-based source lines for the records in an [`AscSchedule`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AscLocations {
    /// The gear record the reader kept, as in [`super::parse_asc_with_gear_line`].
    pub gear_line: Option<usize>,
    /// The start of each `a` record, in the same order as [`AscSchedule::tiers`].
    /// A wrapped facet name of `a` belongs to the preceding record.
    pub tier_lines: Vec<usize>,
}

/// Reads a schedule like [`super::parse_asc`] and records where each tier starts.
///
/// # Errors
///
/// The same errors as [`super::parse_asc`].
pub fn parse_asc_with_locations(
    content: &str,
) -> Result<(AscSchedule, AscLocations), AscParseError> {
    let mut tier_lines = Vec::new();
    let (schedule, gear_line) = parse_records(content, Some(&mut tier_lines))?;
    let locations = AscLocations {
        gear_line,
        tier_lines,
    };
    Ok((schedule, locations))
}
