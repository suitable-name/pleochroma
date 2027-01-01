//! [`parse_asc`]: splits `.asc` text into physical lines, reassembles
//! wrapped `a` records, and builds the resulting [`AscSchedule`].

use super::{
    error::AscParseError,
    schedule::{AscLineEnding, AscSchedule},
    tier::AscTier,
};
use crate::limits::{MAX_MAGNITUDE, in_range};
use std::{num::ParseFloatError, str::SplitWhitespace};

/// Splits `content` into physical lines and reassembles `a` records that `GemCAD`
/// wrapped across multiple lines, returning the parsed schedule.
///
/// # Errors
///
/// Returns `Err` (as a human-readable message, matching the other lenient parsers in
/// this crate) if:
/// - `content` is empty or whitespace-only;
/// - a required header field (`g`/gear-teeth, `y`/symmetry, `I`/refractive-index) is
///   missing or has a non-numeric value where a number is required -- these are the
///   fields the rest of the crate depends on, so a file missing them is treated as
///   corrupt rather than silently defaulted;
/// - an `a` record's angle or mast field is missing or non-numeric (the two fields
///   this parser exists to extract reliably);
/// - an angle, mast, index position, refractive index, or gear index offset parses
///   to `NaN` or an infinity (see [`AscParseError::NonFiniteValue`]) -- these values
///   feed the meet solver and stone measurement directly, where a non-finite value
///   would otherwise poison a result silently instead of failing loudly;
/// - one of those values is finite but beyond 1e6 in magnitude (see
///   [`AscParseError::ValueTooLarge`]): it overflows in the first product downstream;
/// - the symmetry order is exactly zero or larger than [`AscParseError::MAX_GEAR_TEETH`],
///   or the refractive index is not greater than `1.0` (see
///   [`AscParseError::SymmetryOrderZero`], [`AscParseError::SymmetryOrderTooLarge`] and
///   [`AscParseError::RefractiveIndexOutOfRange`]);
/// - the gear tooth count is zero or larger than [`AscParseError::MAX_GEAR_TEETH`] in
///   magnitude (see [`AscParseError::GearTeethZero`]/[`AscParseError::GearTeethTooLarge`]);
/// - the file contains no valid `a` records at all.
///
/// Everything else is handled leniently, and each such case is recorded in
/// [`AscSchedule::warnings`] rather than rejected or silently folded into tier data:
/// a duplicate `g`, `y` or `I` line (last value wins), extra fields after the values of a
/// `g`, `y` or `I` line, free text inside or after an `a` record, a stray token inside an
/// `a` record that is neither a number nor a name/notes marker, a negative mast on a nonzero-angle tier (its magnitude is stored), and an
/// unrecognized line outside any tier (skipped). A facet name with no indices becomes a
/// single azimuth-0 tier, as table and culet rows are commonly written. A `g` line
/// missing its leading keyword (a bare `"96 0.0"`) is read as the gear line (before the
/// first tier, if none is known yet), and a
/// `g`/`y`/`I` keyword glued to its value (`g96 0.0`, `y8y`, `I1.54`) is split apart.
///
/// A record wrapped right after its `n` marker takes the first word on the next nonblank,
/// non-comment line as its facet name, even if it is a record keyword. The rest of that
/// line continues the same tier.
///
/// A leading UTF-8 byte-order mark is ignored, and the line terminator (`\n` or
/// `\r\n`) is recorded in [`AscSchedule::line_ending`]. This takes text; for raw
/// file bytes (which may be Windows-1252) use [`super::parse_asc_bytes`].
pub fn parse_asc(content: &str) -> Result<AscSchedule, AscParseError> {
    parse_asc_with_gear_line(content).map(|(schedule, _)| schedule)
}

/// [`parse_asc`], and the 1-based line of the gear record the reader kept.
///
/// The line is the last `g` record, including a glued `g96 0.0` and a bare `96 0.0`. It is
/// taken from the reader itself, so it cannot disagree with what was parsed. It is `None`
/// only for text with no gear line, which is an error anyway.
///
/// # Errors
///
/// The same errors as [`parse_asc`].
pub fn parse_asc_with_gear_line(
    content: &str,
) -> Result<(AscSchedule, Option<usize>), AscParseError> {
    parse_records(content, None)
}

pub(super) fn parse_records(
    content: &str,
    tier_lines: Option<&mut Vec<usize>>,
) -> Result<(AscSchedule, Option<usize>), AscParseError> {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    if content.trim().is_empty() {
        return Err(AscParseError::EmptyInput);
    }

    let mut state = ParseState {
        schedule: AscSchedule {
            line_ending: AscLineEnding::detect(content),
            ..AscSchedule::default()
        },
        gear_teeth: None,
        gear_line: None,
        tier_lines,
        symmetry_order: None,
        refractive_index: None,
        seen_any_tier: false,
        pending: None,
        name_scan: (0, false, false),
    };

    for (i, raw_line) in content.lines().enumerate() {
        state.parse_line(i + 1, raw_line)?;
    }
    let gear_line = state.gear_line;
    state.finish().map(|schedule| (schedule, gear_line))
}

/// Everything [`parse_asc`] accumulates while it walks the lines of a file.
struct ParseState<'a, 'lines> {
    /// The schedule being built.
    schedule: AscSchedule,
    /// The `g` record's tooth count, once seen.
    gear_teeth: Option<i32>,
    /// The 1-based line of the gear record that set [`Self::gear_teeth`] (the last one).
    gear_line: Option<usize>,
    /// Optional output for the start line of each successfully parsed tier.
    tier_lines: Option<&'lines mut Vec<usize>>,
    /// The `y` record's symmetry order, once seen.
    symmetry_order: Option<u32>,
    /// The `I` record's refractive index, once seen.
    refractive_index: Option<f64>,
    /// Whether an `a` record has started yet.
    seen_any_tier: bool,
    /// Tokens accumulated for the 'a' record currently being assembled (possibly
    /// across several continuation lines), each with its own 1-based physical line,
    /// plus the physical line number the record started on (for error messages).
    pending: Option<(usize, Vec<(usize, &'a str)>)>,
    /// How far [`Self::pending_awaits_name`] has scanned the open record: the number of
    /// tokens scanned, whether the scan is inside the notes, and whether the last scanned
    /// `n` marker still waits for its name. Reset whenever `pending` is set or taken.
    name_scan: (usize, bool, bool),
}

impl<'a> ParseState<'a, '_> {
    /// Turns the open `a` record, if any, into a tier.
    fn flush_pending(&mut self) -> Result<(), AscParseError> {
        self.name_scan = (0, false, false);
        if let Some((start_line, tokens)) = self.pending.take() {
            let tier = parse_tier(start_line, &tokens, &mut self.schedule.warnings)?;
            self.schedule.tiers.push(tier);
            if let Some(lines) = &mut self.tier_lines {
                lines.push(start_line);
            }
        }
        Ok(())
    }

    /// Handles one physical line (`line_no` is 1-based).
    fn parse_line(&mut self, line_no: usize, raw_line: &'a str) -> Result<(), AscParseError> {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            return Ok(());
        }
        // A record wrapped right after an `n` marker puts the facet name first on the next
        // line: that token is the name whatever it reads like, and the rest of the line
        // continues the record.
        if self.pending_awaits_name() {
            if let Some((_, buf)) = self.pending.as_mut() {
                buf.extend(line.split_whitespace().map(|tok| (line_no, tok)));
            }
            return Ok(());
        }
        let split_line = split_glued_keyword(line);
        if let Some(split) = &split_line {
            self.schedule.warnings.push(format!(
                "line {line_no}: keyword glued to its value, read as {split:?}"
            ));
        }
        // Only a `g`, `y` or `I` line is ever glued, so every other line is read from the
        // text itself and its tokens can be borrowed from the input.
        let trimmed = line;
        let line = split_line.as_deref().unwrap_or(line);

        let mut tokens = line.split_whitespace();
        let Some(first) = tokens.next() else {
            return Ok(());
        };

        match first {
            banner if banner.eq_ignore_ascii_case("gemcad") => {
                self.flush_pending()?;
                self.schedule.gemcad_version = tokens.collect::<Vec<_>>().join(" ");
            }
            "g" => {
                self.flush_pending()?;
                self.read_gear_line(line_no, line, tokens)?;
            }
            "y" => {
                self.flush_pending()?;
                self.read_symmetry_line(line_no, line, tokens)?;
            }
            "I" => {
                self.flush_pending()?;
                self.read_refractive_index_line(line_no, tokens)?;
            }
            "H" => {
                self.flush_pending()?;
                self.schedule.headers.push(line[1..].trim().to_string());
            }
            "F" => {
                self.flush_pending()?;
                self.schedule.footnotes.push(line[1..].trim().to_string());
            }
            "a" => {
                self.flush_pending()?;
                self.seen_any_tier = true;
                self.name_scan = (0, false, false);
                self.pending = Some((
                    line_no,
                    trimmed
                        .split_whitespace()
                        .skip(1)
                        .map(|tok| (line_no, tok))
                        .collect(),
                ));
            }
            _ => self.read_other_line(line_no, trimmed),
        }
        Ok(())
    }

    /// Whether the open `a` record ends in an `n` marker that is still waiting for its
    /// facet name.
    ///
    /// The scan resumes where the last call stopped (the buffer only grows), so a hostile
    /// file cannot make it quadratic.
    fn pending_awaits_name(&mut self) -> bool {
        let Some((_, buf)) = &self.pending else {
            return false;
        };
        let (scanned, mut in_notes, mut expect_name) = self.name_scan;
        for &(_, tok) in buf.iter().skip(scanned.max(2)) {
            if in_notes {
                continue;
            }
            if expect_name {
                expect_name = false;
            } else if tok == "n" {
                expect_name = true;
            } else if tok == "G" {
                in_notes = true;
            }
        }
        self.name_scan = (buf.len(), in_notes, expect_name);
        expect_name
    }

    /// The `g` record: gear tooth count and index offset.
    fn read_gear_line(
        &mut self,
        line_no: usize,
        line: &str,
        tokens: SplitWhitespace<'_>,
    ) -> Result<(), AscParseError> {
        let rest: Vec<&str> = tokens.collect();
        if rest.len() < 2 {
            return Err(AscParseError::GearLineMissingFields {
                line: line_no,
                text: line.to_string(),
            });
        }
        let teeth: f64 = parse_number(rest[0]).map_err(|_| AscParseError::GearTeethNotNumeric {
            line: line_no,
            token: rest[0].to_string(),
        })?;
        let teeth_i32 = require_nonzero_gear_teeth(teeth, line_no, rest[0])?;
        let index_offset: f64 =
            parse_number(rest[1]).map_err(|_| AscParseError::GearIndexOffsetNotNumeric {
                line: line_no,
                token: rest[1].to_string(),
            })?;
        if !index_offset.is_finite() {
            return Err(AscParseError::NonFiniteValue {
                line: line_no,
                field: "gear index offset",
                token: rest[1].to_string(),
                value: index_offset,
            });
        }
        if index_offset.abs() > MAX_MAGNITUDE {
            return Err(AscParseError::ValueTooLarge {
                line: line_no,
                field: "gear index offset",
                token: rest[1].to_string(),
                value: index_offset,
            });
        }
        if rest.len() > 2 {
            self.schedule.warnings.push(format!(
                "line {line_no}: extra fields after the 'g' record ignored: {:?}",
                rest[2..].join(" ")
            ));
        }
        if self.gear_teeth.is_some() {
            self.schedule.warnings.push(format!(
                "line {line_no}: duplicate 'g' (gear) line overrides the previous value"
            ));
        }
        self.gear_teeth = Some(teeth_i32);
        self.gear_line = Some(line_no);
        self.schedule.gear_index_offset = index_offset;
        Ok(())
    }

    /// The `y` record: symmetry order and mirror flag.
    fn read_symmetry_line(
        &mut self,
        line_no: usize,
        line: &str,
        tokens: SplitWhitespace<'_>,
    ) -> Result<(), AscParseError> {
        let rest: Vec<&str> = tokens.collect();
        if rest.len() < 2 {
            return Err(AscParseError::SymmetryLineMissingFields {
                line: line_no,
                text: line.to_string(),
            });
        }
        let order: f64 =
            parse_number(rest[0]).map_err(|_| AscParseError::SymmetryOrderNotNumeric {
                line: line_no,
                token: rest[0].to_string(),
            })?;
        let order_u32 = require_integral_u32(order, line_no, "symmetry order", rest[0])?;
        if order_u32 == 0 {
            return Err(AscParseError::SymmetryOrderZero { line: line_no });
        }
        if order_u32 > AscParseError::MAX_GEAR_TEETH {
            return Err(AscParseError::SymmetryOrderTooLarge {
                line: line_no,
                order: order_u32,
            });
        }
        if rest.len() > 2 {
            self.schedule.warnings.push(format!(
                "line {line_no}: extra fields after the 'y' record ignored: {:?}",
                rest[2..].join(" ")
            ));
        }
        if self.symmetry_order.is_some() {
            self.schedule.warnings.push(format!(
                "line {line_no}: duplicate 'y' (symmetry) line overrides the previous value"
            ));
        }
        self.symmetry_order = Some(order_u32);
        self.schedule.mirror = if rest[1].eq_ignore_ascii_case("y") {
            true
        } else if rest[1].eq_ignore_ascii_case("n") {
            false
        } else {
            return Err(AscParseError::MirrorFlagInvalid {
                line: line_no,
                token: rest[1].to_string(),
            });
        };
        Ok(())
    }

    /// The `I` record: the refractive index.
    fn read_refractive_index_line(
        &mut self,
        line_no: usize,
        mut tokens: SplitWhitespace<'_>,
    ) -> Result<(), AscParseError> {
        let val = tokens
            .next()
            .ok_or(AscParseError::RefractiveIndexMissing { line: line_no })?;
        let ri: f64 = parse_number(val).map_err(|_| AscParseError::RefractiveIndexNotNumeric {
            line: line_no,
            token: val.to_string(),
        })?;
        if !ri.is_finite() {
            return Err(AscParseError::NonFiniteValue {
                line: line_no,
                field: "refractive index",
                token: val.to_string(),
                value: ri,
            });
        }
        if ri.abs() > MAX_MAGNITUDE {
            return Err(AscParseError::ValueTooLarge {
                line: line_no,
                field: "refractive index",
                token: val.to_string(),
                value: ri,
            });
        }
        if ri <= 1.0 {
            return Err(AscParseError::RefractiveIndexOutOfRange {
                line: line_no,
                value: ri,
            });
        }
        let extra: Vec<&str> = tokens.collect();
        if !extra.is_empty() {
            self.schedule.warnings.push(format!(
                "line {line_no}: extra fields after the 'I' record ignored: {:?}",
                extra.join(" ")
            ));
        }
        if self.refractive_index.is_some() {
            self.schedule.warnings.push(format!(
                "line {line_no}: duplicate 'I' (refractive index) line overrides the previous value"
            ));
        }
        self.refractive_index = Some(ri);
        Ok(())
    }

    /// A line whose first token is no record keyword: a wrapped continuation of the open
    /// `a` record, a bare gear line, or stray text. A continuation of a record that waits
    /// for a facet name never reaches it: [`Self::parse_line`] takes that line whole.
    fn read_other_line(&mut self, line_no: usize, line: &'a str) {
        if let Some((_, buf)) = self.pending.as_mut() {
            // A continuation starts with a bare, finite index number (read as the tier
            // tokens are, so `inf`, `nan` and a note such as "Infinity cut, 1999" are
            // not numbers), an "n" name marker or a "G" notes marker. Any other line
            // (such as a trailing "Designed 1999 by X" annotation) is free text and is
            // only warned about, so it cannot add bogus indices or names.
            let toks = line.split_whitespace();
            let first_tok = toks.clone().next();
            let looks_like_continuation = first_tok
                .is_some_and(|t| parse_number(t).is_ok_and(f64::is_finite) || t == "n" || t == "G");
            if looks_like_continuation {
                buf.extend(toks.map(|tok| (line_no, tok)));
            } else {
                self.schedule.warnings.push(format!(
                    "line {line_no}: ignored free text inside or after an 'a' record: {line:?}"
                ));
            }
        } else if self.gear_teeth.is_none() && !self.seen_any_tier {
            // A 'g' line that lost its leading keyword ("96 0.0" for "g 96 0.0") is
            // accepted. Only tried before the first tier, and only for a line that
            // looks exactly like a bare gear record.
            let bare: Vec<&str> = line.split_whitespace().collect();
            if bare.len() == 2
                && let (Ok(teeth), Ok(refang)) = (parse_number(bare[0]), parse_number(bare[1]))
                && in_range(refang)
                && let Ok(teeth_i32) = require_nonzero_gear_teeth(teeth, line_no, bare[0])
            {
                self.gear_teeth = Some(teeth_i32);
                self.gear_line = Some(line_no);
                self.schedule.gear_index_offset = refang;
            } else {
                // An unrecognized header-area line: skipped, with a warning.
                push_unrecognized_line_warning(&mut self.schedule.warnings, line_no, line);
            }
        } else {
            // Unrecognized line with no open tier: skipped, with a warning.
            push_unrecognized_line_warning(&mut self.schedule.warnings, line_no, line);
        }
    }

    /// Closes the last open record and checks that every required header field and at
    /// least one tier were seen.
    fn finish(mut self) -> Result<AscSchedule, AscParseError> {
        self.flush_pending()?;

        self.schedule.gear_teeth = self.gear_teeth.ok_or(AscParseError::MissingGearLine)?;
        self.schedule.symmetry_order = self
            .symmetry_order
            .ok_or(AscParseError::MissingSymmetryLine)?;
        self.schedule.refractive_index = self
            .refractive_index
            .ok_or(AscParseError::MissingRefractiveIndexLine)?;

        if self.schedule.tiers.is_empty() {
            return Err(AscParseError::NoTierRecords);
        }

        Ok(self.schedule)
    }
}

/// Records a skipped, unrecognised line in [`AscSchedule::warnings`].
fn push_unrecognized_line_warning(warnings: &mut Vec<String>, line_no: usize, line: &str) {
    warnings.push(format!(
        "line {line_no}: ignored unrecognized line: {line:?}"
    ));
}

/// Splits a `g`, `y` or `I` keyword glued to its value (`g96 0.0`, `y8y`,
/// `I1.54`) into the spaced form the record match below expects (`g 96 0.0`,
/// `y 8 y`, `I 1.54`). `None` when `line` does not start with such a token (a
/// standalone keyword, or a word such as `gear` whose tail is not numeric).
fn split_glued_keyword(line: &str) -> Option<String> {
    let first = line.split_whitespace().next()?;
    let mut chars = first.chars();
    let keyword = chars.next()?;
    if !matches!(keyword, 'g' | 'y' | 'I') {
        return None;
    }
    let value = chars.as_str();
    if value.is_empty() {
        return None;
    }
    let value = if keyword == 'y' {
        split_symmetry_value(value)?
    } else {
        parse_number(value).ok()?;
        value.to_string()
    };
    let rest = line[first.len()..].trim();
    Some(if rest.is_empty() {
        format!("{keyword} {value}")
    } else {
        format!("{keyword} {value} {rest}")
    })
}

/// The value part of a glued `y` token: `"8y"` becomes `"8 y"`, `"8"` stays
/// `"8"`. `None` unless what precedes an optional trailing `y`/`n` flag is a
/// number.
fn split_symmetry_value(value: &str) -> Option<String> {
    let (order, flag) = match value.char_indices().last() {
        Some((i, flag)) if matches!(flag, 'y' | 'Y' | 'n' | 'N') => (&value[..i], Some(flag)),
        _ => (value, None),
    };
    parse_number(order).ok()?;
    Some(flag.map_or_else(|| order.to_string(), |flag| format!("{order} {flag}")))
}

/// Parses a numeric token, accepting the Unicode minus sign (U+2212) the
/// `GemCAD` manuals' typeset examples use, so a line copied out of a PDF reads
/// the same as one `GemCAD` wrote.
fn parse_number(token: &str) -> Result<f64, ParseFloatError> {
    if token.contains('\u{2212}') {
        token.replace('\u{2212}', "-").parse()
    } else {
        token.parse()
    }
}

/// How far `value` may sit from its own nearest whole number and still count as
/// "integral" -- generous enough to absorb ordinary `f64` parse/arithmetic noise,
/// tight enough that anything a real `.asc` file would write on purpose (e.g. `96.5`)
/// still fails it.
const INTEGRAL_TOLERANCE: f64 = 1e-9;

/// Rejects `value` unless it is both integral (within [`INTEGRAL_TOLERANCE`]) and
/// small enough to fit an `i32` -- used for the `g` (gear teeth) header field, which
/// can legitimately be negative (an internal handedness convention), so this checks
/// magnitude, not sign. A plain `as i32` would silently truncate or saturate; this
/// reports the exact line and token instead.
fn require_integral_i32(
    value: f64,
    line_no: usize,
    field: &'static str,
    token: &str,
) -> Result<i32, AscParseError> {
    if !value.is_finite() {
        return Err(AscParseError::NonFiniteValue {
            line: line_no,
            field,
            token: token.to_string(),
            value,
        });
    }
    if (value - value.round()).abs() > INTEGRAL_TOLERANCE || value.abs() > f64::from(i32::MAX) {
        return Err(AscParseError::NotWholeNumber {
            line: line_no,
            field,
            token: token.to_string(),
            value,
        });
    }
    Ok(crate::cast::f64_to_i32(value.round()))
}

/// Parses and validates a gear-tooth-count token exactly like [`require_integral_i32`],
/// additionally rejecting an all-zero tooth count: `phi = 2*pi*index/gear_teeth_abs()`
/// (see [`super::AscSchedule::gear_teeth_abs`]) divides by this value downstream, so a
/// zero-tooth gear is nonsensical. A count beyond [`AscParseError::MAX_GEAR_TEETH`] in
/// magnitude is rejected too: the index wheel draws and hit-tests once per tooth, so an
/// `i32`-sized count would stall every consumer. Shared by both places a gear tooth
/// count is parsed: the `g` line itself, and the bare-gear-line fallback.
fn require_nonzero_gear_teeth(
    value: f64,
    line_no: usize,
    token: &str,
) -> Result<i32, AscParseError> {
    let teeth = require_integral_i32(value, line_no, "gear tooth count", token)?;
    if teeth == 0 {
        return Err(AscParseError::GearTeethZero { line: line_no });
    }
    if teeth.unsigned_abs() > AscParseError::MAX_GEAR_TEETH {
        return Err(AscParseError::GearTeethTooLarge {
            line: line_no,
            teeth,
        });
    }
    Ok(teeth)
}

/// Same contract as [`require_integral_i32`], narrowed to `u32` instead -- used for
/// the `y` (symmetry order) header field, which (unlike gear teeth) has no negative
/// convention, so this also rejects negative values outright.
fn require_integral_u32(
    value: f64,
    line_no: usize,
    field: &'static str,
    token: &str,
) -> Result<u32, AscParseError> {
    if !value.is_finite() {
        return Err(AscParseError::NonFiniteValue {
            line: line_no,
            field,
            token: token.to_string(),
            value,
        });
    }
    if (value - value.round()).abs() > INTEGRAL_TOLERANCE
        || !(0.0..=f64::from(u32::MAX)).contains(&value)
    {
        return Err(AscParseError::NotWholeNumber {
            line: line_no,
            field,
            token: token.to_string(),
            value,
        });
    }
    Ok(crate::cast::f64_to_u32(value.round()))
}

/// Parses one accumulated `a` record's token buffer (everything after the leading
/// `a`, with continuation-line tokens already appended) into an [`AscTier`].
///
/// Every token carries its own physical line, so an error or warning names the line the
/// token sits on; `start_line` is the line the record opened on.
fn parse_tier(
    start_line: usize,
    tokens: &[(usize, &str)],
    warnings: &mut Vec<String>,
) -> Result<AscTier, AscParseError> {
    if tokens.len() < 2 {
        return Err(AscParseError::TierRecordTooShort {
            line: start_line,
            field_count: tokens.len(),
        });
    }
    let (angle_deg, mast) = parse_angle_and_mast(tokens[0], tokens[1], warnings)?;

    let mut indices = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut index_names: Vec<(usize, String)> = Vec::new();
    let mut note_tokens: Vec<&str> = Vec::new();
    let mut in_notes = false;
    // Set right after consuming an "n" marker. Facet names can be plain numbers
    // ("n 1"), so the token right after "n" is always the name, and any other
    // number is an index.
    let mut expect_name = false;

    for &(tok_line, tok) in &tokens[2..] {
        if in_notes {
            note_tokens.push(tok);
            continue;
        }
        // Runs before the "n"/"G" marker checks below: a facet name can be exactly
        // "G" (a girdle tier), so the token right after "n" is always the name, even
        // when it reads like the notes marker.
        if expect_name {
            expect_name = false;
            // GemCAD binds a name to the index written just before it; a name
            // before any index binds to position 0.
            index_names.push((indices.len().saturating_sub(1), tok.to_string()));
            if names.last().map(String::as_str) != Some(tok) {
                // Repeated occurrences of the same name (common when a tier's indices
                // are split across more than one `n <name>` group) are folded
                // together rather than duplicated.
                names.push(tok.to_string());
            }
            continue;
        }
        if tok == "n" {
            expect_name = true; // marker: the next token is a facet name, not an index
            continue;
        }
        if tok == "G" {
            in_notes = true;
            continue;
        }
        if let Ok(v) = parse_number(tok) {
            if !v.is_finite() {
                return Err(AscParseError::NonFiniteValue {
                    line: tok_line,
                    field: "index",
                    token: tok.to_string(),
                    value: v,
                });
            }
            if v.abs() > MAX_MAGNITUDE {
                return Err(AscParseError::ValueTooLarge {
                    line: tok_line,
                    field: "index",
                    token: tok.to_string(),
                    value: v,
                });
            }
            indices.push(v);
        } else {
            // Neither a number nor a marker, and not right after "n": indistinguishable
            // from a garbled index or stray text, so it is warned about and dropped
            // rather than becoming part of the tier's name.
            warnings.push(format!(
                "line {tok_line}: ignored token that is neither a number nor a name/notes marker: {tok:?}"
            ));
        }
    }

    Ok(AscTier {
        angle_deg,
        mast,
        name: names.join("/"),
        indices,
        index_names,
        notes: note_tokens.join(" "),
    })
}

/// Parses and validates an `a` record's angle and mast tokens, then applies the
/// culet convention (see [`AscTier::angle_deg`]): a zero angle with a negative
/// distance is `GemCAD`'s documented culet, stored as a sign-negative zero angle
/// with a positive mast. Every consumer then reads the side from the angle's sign
/// alone. A negative mast on any other tier is stored as its magnitude, with a warning.
fn parse_angle_and_mast(
    (angle_line, angle_token): (usize, &str),
    (mast_line, mast_token): (usize, &str),
    warnings: &mut Vec<String>,
) -> Result<(f64, f64), AscParseError> {
    let angle_deg = parse_number(angle_token).map_err(|_| AscParseError::AngleNotNumeric {
        line: angle_line,
        token: angle_token.to_string(),
    })?;
    if !angle_deg.is_finite() {
        return Err(AscParseError::NonFiniteValue {
            line: angle_line,
            field: "angle",
            token: angle_token.to_string(),
            value: angle_deg,
        });
    }
    if angle_deg.abs() > MAX_MAGNITUDE {
        return Err(AscParseError::ValueTooLarge {
            line: angle_line,
            field: "angle",
            token: angle_token.to_string(),
            value: angle_deg,
        });
    }
    let mast = parse_number(mast_token).map_err(|_| AscParseError::MastNotNumeric {
        line: mast_line,
        token: mast_token.to_string(),
    })?;
    if !mast.is_finite() {
        return Err(AscParseError::NonFiniteValue {
            line: mast_line,
            field: "mast distance",
            token: mast_token.to_string(),
            value: mast,
        });
    }
    if mast.abs() > MAX_MAGNITUDE {
        return Err(AscParseError::ValueTooLarge {
            line: mast_line,
            field: "mast distance",
            token: mast_token.to_string(),
            value: mast,
        });
    }
    // The sign bit, not `< 0.0`: `-0` is a negative distance too, so `a 0 -0` is a culet.
    if mast.is_sign_negative() {
        if angle_deg == 0.0 {
            // The culet: "positive unless the facet is a culet (0° pavilion) facet".
            return Ok((-0.0, -mast));
        }
        if mast == 0.0 {
            // A signed zero distance on a nonzero angle: nothing to warn about.
            return Ok((angle_deg, 0.0));
        }
        // Outside the documented conventions: the magnitude is stored on the angle's side.
        warnings.push(format!(
            "line {mast_line}: negative mast {mast} on a nonzero-angle tier ({angle_deg} deg); \
             its magnitude is used"
        ));
        return Ok((angle_deg, -mast));
    }
    Ok((angle_deg, mast))
}
