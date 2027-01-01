//! The raw text view of a design's cutting instructions ("Edit as Text").
//!
//! It holds the design's editable `.asc` text, a parser that tells the cutter
//! which line is wrong, a merge that applies an edited text back to the design in one undo
//! step, a plain line diff for comparing two texts, and the pure half of the "Edit as Text"
//! dialog ([`view`]).
//!
//! - [`generate_text`] writes the design's unshifted indices, effective refractive index,
//!   solved masts and concave tier footnotes. It uses line feeds only, so the text box
//!   never has to guess a line ending. [`omitted_line`] says what that text cannot carry.
//! - [`parse_text`] reads text back and reports a problem with its line number
//!   ([`TextProblem`]).
//! - [`plan_apply`] compares the edited text with the text the design produced and builds
//!   an [`ApplyPlan`]: the new schedule state for `Edit::ReplaceSchedule` plus an
//!   [`ApplyReport`] listing what changes and what is lost. A line that was not touched
//!   leaves the design data behind it exactly as it was, so a tier keeps its id, note,
//!   cheater offset, target, relation and meet rule unless the text changes something that
//!   contradicts them. [`apply_plan`] applies it through the session, and refuses a plan
//!   made for an older design state with [`ApplyError::DesignMoved`].
//! - [`diff_lines`] compares two texts line by line (longest common subsequence).
//! - [`follow`] decides what an open dialog does when the design moves under it.
//! - [`view`] holds the live check of an edited text, the sentences and labels the dialog
//!   shows, the comparison rows and the input a comparison with the saved file reads.
//!
//! The text carries no tier ids, so tiers are matched in four passes: a line equal in every
//! field first, then a line by its non-empty name (preferring the same angle and indices),
//! then by angle and indices for a renamed line, then by position when the tier count is
//! unchanged. This module is pure: no toolkit, no file access, no threads.

use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{ConstraintTier, Design};
use pleochroma_formats::asc::{
    AscLineEnding, AscParseError, AscSchedule, parse_asc, parse_asc_with_locations, to_asc_string,
};
use std::fmt;

mod diff;
pub mod follow;
#[cfg(test)]
mod name_tests;
mod pairing;
mod plan;
#[cfg(test)]
mod tests;
pub mod view;

pub use diff::{DiffKind, DiffRow, TextDiff, diff_lines};
pub use plan::{
    ApplyError, ApplyPlan, ApplyReport, TextBase, apply_plan, apply_plan_mapped, plan_apply,
};

/// The most names a one-line summary lists before it says "and N more".
const MAX_LISTED_NAMES: usize = 4;

// --- problems ----------------------------------------------------------------------------

/// Something wrong with the text, with the line it is on when there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextProblem {
    /// The 1-based line the problem is on; `None` for a problem with the text as a whole
    /// (nothing in it, no gear line).
    pub line: Option<usize>,
    /// What is wrong, as a sentence without the line number.
    pub message: String,
}

impl TextProblem {
    /// A problem on `line`.
    fn at(line: Option<usize>, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }

    /// A problem with the text as a whole.
    fn general(message: impl Into<String>) -> Self {
        Self::at(None, message)
    }
}

impl fmt::Display for TextProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "Line {line}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for TextProblem {}

/// `text` with its first letter in upper case.
fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Keep the parser's line separate from its explanation. For whole-input problems,
/// suggest how the cutter can complete the text.
fn problem_from(error: &AscParseError) -> TextProblem {
    let message = match error {
        AscParseError::EmptyInput => "The text is empty.".to_owned(),
        AscParseError::MissingGearLine => {
            "There is no gear line. Add one such as: g 96 0.0".to_owned()
        }
        AscParseError::MissingSymmetryLine => {
            "There is no symmetry line. Add one such as: y 8 y".to_owned()
        }
        AscParseError::MissingRefractiveIndexLine => {
            "There is no refractive index line. Add one such as: I 1.54".to_owned()
        }
        AscParseError::NoTierRecords => {
            "There are no facet tiers. Every tier is a line that starts with a.".to_owned()
        }
        other => {
            let mut message = capitalise(&other.message());
            if !message.ends_with('.') {
                message.push('.');
            }
            message
        }
    };
    TextProblem::at(error.line(), message)
}

// --- parsing -----------------------------------------------------------------------------

/// Text read back into a schedule, with the line each tier is on.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedText {
    /// The parsed schedule, parse notes included in [`AscSchedule::warnings`].
    pub schedule: AscSchedule,
    /// The 1-based line each tier starts on, in tier order.
    pub tier_lines: Vec<usize>,
    /// The 1-based line of the gear (`g`) record the parser read: the last one when the text
    /// has several.
    pub gear_line: Option<usize>,
}

impl ParsedText {
    /// The 1-based start line of the tier at zero-based `index`, if present.
    #[must_use]
    pub fn tier_line(&self, index: usize) -> Option<usize> {
        self.tier_lines.get(index).copied()
    }
}

/// Reads `text` as `.asc` cutting instructions.
///
/// # Errors
///
/// A [`TextProblem`] naming the line when the text cannot be read: a missing or
/// non-numeric field, a zero gear or symmetry order, a refractive index of 1 or less, a
/// number that is not finite, or no gear, symmetry, refractive index or tier line at all.
pub fn parse_text(text: &str) -> Result<ParsedText, TextProblem> {
    let (schedule, locations) =
        parse_asc_with_locations(text).map_err(|error| problem_from(&error))?;
    if locations.tier_lines.len() != schedule.tiers.len() {
        return Err(TextProblem::general(
            "Could not match each facet tier to its line in the text.",
        ));
    }
    Ok(ParsedText {
        schedule,
        tier_lines: locations.tier_lines,
        gear_line: locations.gear_line,
    })
}

/// `text` read and written again with line feeds: the same instructions in the text view's
/// own layout, so a file written by another program compares line for line against the
/// generated text.
///
/// # Errors
///
/// A [`TextProblem`] when the text cannot be read or written back.
pub fn normalize_text(text: &str) -> Result<String, TextProblem> {
    let mut schedule = parse_asc(text).map_err(|error| problem_from(&error))?;
    schedule.warnings.clear();
    schedule_text(schedule).map_err(TextProblem::general)
}

// --- generating --------------------------------------------------------------------------

/// Writes editable `.asc` text with the design's own tier indices and LF line endings.
///
/// Export shifts indices by each tier's cheater offset. [`plan_apply`] keeps that offset
/// separately and matches detached marks against the unshifted indices. Both formats use
/// the effective refractive index (including `custom` materials), the solved masts and
/// generated footnotes for concave tiers.
///
/// # Errors
///
/// A sentence when `solved` does not have one mast per tier, or when a header, footnote or
/// note holds a line break or a number that cannot be written.
pub fn generate_text(
    design: &Design,
    solved: &[SolvedTier],
    custom: &[GemMaterial],
) -> Result<String, String> {
    let mut schedule = design
        .try_to_asc_schedule_from_solved_with(solved, custom)
        .map_err(|error| error.to_string())?;
    design.append_concave_footnotes(&mut schedule);
    schedule_text(schedule)
}

/// Writes the chosen schedule with LF line endings for editing or comparison.
pub(crate) fn schedule_text(mut schedule: AscSchedule) -> Result<String, String> {
    schedule.line_ending = AscLineEnding::Lf;
    to_asc_string(&schedule).map_err(|error| error.to_string())
}

/// `count` followed by `noun`, pluralised with an "s".
fn counted(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// What the text cannot carry for `design`, one phrase each. The preform, the material
/// and the girdle size are always among them.
#[must_use]
pub fn omitted_items(design: &Design) -> Vec<String> {
    let mut items = Vec::new();
    let notes = design
        .tier_notes
        .values()
        .filter(|note| !note.trim().is_empty())
        .count();
    if notes > 0 {
        items.push(counted(notes, "tier note"));
    }
    let offsets = design
        .cheater_offsets_deg
        .values()
        .filter(|offset| **offset != 0.0)
        .count();
    if offsets > 0 {
        items.push(counted(offsets, "cheater offset"));
    }
    if !design.tier_targets.is_empty() {
        items.push(format!(
            "{} (only the cut depths they give are written)",
            counted(design.tier_targets.len(), "target")
        ));
    }
    if !design.tier_relations.is_empty() {
        items.push(format!(
            "{} (only the angles they give are written)",
            counted(design.tier_relations.len(), "tier relation")
        ));
    }
    if !design.concave_tiers.is_empty() {
        items.push(format!(
            "{} (written as footnotes only)",
            counted(design.concave_tiers.len(), "concave tier")
        ));
    }
    items.push("the preform, the material and the girdle size".to_owned());
    items
}

/// One sentence saying what the text leaves out, for the line under the text box.
#[must_use]
pub fn omitted_line(design: &Design) -> String {
    format!(
        "Not in this text: {}. Tiers you keep by name keep these.",
        omitted_items(design).join(", ")
    )
}

// --- comparing numbers and words ----------------------------------------------------------

/// Whether two numbers are the same value, sign of zero included (a culet is a negative
/// zero angle and a table a positive one).
const fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits()
}

/// Whether two number lists are equal, number for number.
fn same_all(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(*x, *y))
}

/// Up to [`MAX_LISTED_NAMES`] of `names` joined with commas, then "and N more".
fn list(names: &[String]) -> String {
    let shown = names
        .iter()
        .take(MAX_LISTED_NAMES)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    match names.len().saturating_sub(MAX_LISTED_NAMES) {
        0 => shown,
        rest => format!("{shown} and {rest} more"),
    }
}

/// The sentence for `names`, led by `one` when there is exactly one name and by `many`
/// otherwise; `None` for no names.
fn sentence(one: &str, many: &str, names: &[String]) -> Option<String> {
    let prefix = if names.len() == 1 { one } else { many };
    (!names.is_empty()).then(|| format!("{prefix} {}.", list(names)))
}

/// How a message names a tier: its name, or its place in the list when it has none.
fn tier_label(tier: &ConstraintTier, position: usize) -> String {
    if tier.name.is_empty() {
        format!("tier {}", position + 1)
    } else {
        tier.name.clone()
    }
}
