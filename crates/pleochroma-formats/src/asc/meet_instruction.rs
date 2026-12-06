//! [`MeetInstruction`]: a parsed `G`-field cutting/meet instruction, and the
//! lenient free-text parser ([`parse_meet_instruction`]) behind
//! [`super::AscTier::meet_instruction`].

/// A parsed `G`-field cutting/meet instruction.
///
/// `GemCAD` schedules record these as free text after a tier's `a` record (e.g. `a
/// -90.000000 0.58736554 69 n G2 27 G Meet P1, P2, G1`); this is what
/// [`super::AscTier::meet_instruction`] parses that text into.
///
/// Parsing is deliberately lenient (case-insensitive keyword matching, not a strict
/// grammar) since these are hand-typed free-text notes -- an instruction this module
/// doesn't recognize lands in [`MeetInstruction::Other`] rather than erroring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeetInstruction {
    /// `"Meet <name>[, <name>...]"` -- explicit facet-name references this tier is
    /// stated to close against (e.g. `"Meet P1, P2, G1"` -> `["P1", "P2", "G1"]`).
    /// Names are kept exactly as written; resolving them against other tiers' names
    /// is the caller's job (this module has no notion of "other tiers").
    Meet(Vec<String>),
    /// `"Cut to centerpoint"` / `"Cut to TCP"` / `"Cut to PCP"` / a bare `"TCP"` /
    /// `"PCP"` -- meets at the crown or pavilion's central closing point. Distinct
    /// from [`Self::Meet`] only in that no specific facet names are given; it is
    /// still support-function tangency against the solid formed so far (see
    /// `pleochroma::geometry::meet_solver`'s module docs).
    CutToCenterpoint,
    /// `"GMP"` / `"Girdle meet point"` -- meets at the girdle edge. Same tangency
    /// semantics as [`Self::CutToCenterpoint`], just at a different point.
    GirdleMeetPoint,
    /// `"Level girdle[.]"` -- this facet is cut to bring the (already-mounted, still
    /// rough) girdle to a true, level plane. Conventionally one of the very first
    /// cuts made, before anything else exists to meet against, so its mast is a
    /// directly chosen/measured value rather than a meet-derived one.
    LevelGirdle,
    /// `"Set girdle width"` / `"Set girdle thickness"` / `"Set girdle line"` /
    /// `"Establish girdle thickness"` / `"Set stone size"` / `"Set table size"` -- an
    /// externally supplied scale choice, not derivable from other facets.
    ScaleReference,
    /// Any other free-text note that doesn't match a recognized instruction verb
    /// (e.g. `"Cut to mast depth X."`, `"Or continuous girdle"`, a stray comment).
    Other(String),
}

/// Parses one tier's raw `G`-field text into a [`MeetInstruction`]. See
/// [`MeetInstruction`]'s doc comment for the recognized verbs and real examples.
///
/// A leading Meet verb wins: `Meet girdle point` is `Meet(["girdle"])`, which the meet
/// solver resolves to the girdle tier, and `Meet GMP` is `Meet(["GMP"])`.
pub(super) fn parse_meet_instruction(notes: &str) -> Option<MeetInstruction> {
    let text = notes.trim();
    if text.is_empty() {
        return None;
    }
    let lower = text.to_ascii_lowercase();

    if let Some(names) = extract_meet_names(text, &lower) {
        return Some(MeetInstruction::Meet(names));
    }
    if lower.contains("gmp")
        || (lower.contains("girdle") && lower.contains("meet") && lower.contains("point"))
    {
        return Some(MeetInstruction::GirdleMeetPoint);
    }
    if lower.contains("level") && lower.contains("girdle") {
        return Some(MeetInstruction::LevelGirdle);
    }
    if lower.contains("centerpoint")
        || lower.contains("center point")
        || lower == "tcp"
        || lower == "pcp"
        || lower.contains("cut to tcp")
        || lower.contains("cut to pcp")
    {
        return Some(MeetInstruction::CutToCenterpoint);
    }
    if lower.contains("set girdle")
        || lower.contains("set stone size")
        || lower.contains("set table size")
        || lower.contains("girdle thickness")
        || lower.contains("girdle width")
        || lower.contains("establish girdle")
    {
        return Some(MeetInstruction::ScaleReference);
    }
    Some(MeetInstruction::Other(text.to_string()))
}

/// The verbs that open a `"Meet ..."` instruction, matched ASCII case-insensitively as a
/// whole leading word (`Meets P1`, `Meeting P1, P2`, `Meetpoint C1 C2`).
const MEET_VERBS: [&str; 5] = ["meet", "meets", "meeting", "meetpoint", "meetpoints"];

/// The length in bytes of the verb that opens `lower` (the lowercase form of the
/// instruction), or `None` when the instruction does not start with one.
///
/// The verb is the leading run of ASCII letters, so `Meetings`, `Meety` and `Meeting`
/// are told apart from `Meet`. One legacy spelling is kept: `meet` glued to a facet
/// name of one letter and digits (`MeetG1`, `Meet1` is covered by the word rule), which
/// real files contain.
fn meet_verb_len(lower: &str) -> Option<usize> {
    let word_len = lower
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(lower.len());
    if MEET_VERBS.contains(&&lower[..word_len]) {
        return Some(word_len);
    }
    let glued = lower.strip_prefix("meet")?;
    let name_len = glued
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(glued.len());
    let name = &glued[..name_len];
    let mut chars = name.chars();
    let is_letter_and_digits = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && name.len() > 1
        && chars.all(|c| c.is_ascii_digit());
    is_letter_and_digits.then_some(4)
}

/// Extracts the facet-name list from a `"Meet ..."` instruction's text (original case
/// preserved), or `None` when `text` does not open with a meet verb (`lower` is its
/// lowercase form). Tolerant of both comma- and whitespace-separated lists, and strips
/// stray leading/trailing punctuation from each name.
///
/// Also drops lowercase English connector words ("Meet 2 and the culet" -> `["2", "culet"]`,
/// "Meet at P1 with P2" -> `["P1", "P2"]`). A caller resolving a `Meet` instruction usually
/// needs every listed name to resolve, so one stray "and" would fail the whole tier. Only
/// multi-letter connectors are listed, since lowercase single-letter facet names are
/// common; "a" and "an" are kept.
fn extract_meet_names(text: &str, lower: &str) -> Option<Vec<String>> {
    // `lower` is the ASCII lowercase form of `text`, so a byte length found in one is a
    // char boundary in the other.
    let verb_len = meet_verb_len(lower)?;
    let after = text.get(verb_len..).unwrap_or("");
    Some(
        after
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .map(|s| s.trim_matches(|c: char| !c.is_alphanumeric()))
            .filter(|s| !s.is_empty() && !is_connector_word(s))
            .map(str::to_string)
            .collect(),
    )
}

/// Lowercase English connector words that appear in hand-typed `"Meet ..."` prose but
/// are never a facet name (see [`extract_meet_names`]). Case-sensitive, so capitalised
/// words are kept.
fn is_connector_word(token: &str) -> bool {
    matches!(
        token,
        "and" | "the" | "or" | "at" | "of" | "with" | "to" | "point" | "points"
    )
}
