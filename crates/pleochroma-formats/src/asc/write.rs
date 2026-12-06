//! [`to_asc_string`]: serializes an [`AscSchedule`] back to `.asc` text, and
//! [`mark_reconstructed`]: marks a schedule as derived rather than authored.

use super::{error::AscParseError, schedule::AscSchedule, tier::AscTier};
use std::{
    borrow::Cow,
    collections::HashSet,
    fmt::{self, Write as _},
};

/// Everything that can go wrong serializing an [`AscSchedule`] to `.asc` text with
/// [`to_asc_string`].
///
/// A tier's name is never rejected here: an unsafe one is sanitised by
/// [`asc_safe_tier_name`] instead. Every variant is a value that would not survive the
/// round trip: a line break would split a single-line field, and a `NaN` or infinite
/// number is written as text that [`super::parse_asc`] rejects.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AscWriteError {
    /// The schedule's [`AscSchedule::gemcad_version`] contains a newline or carriage
    /// return, which would split the banner line.
    VersionContainsNewline {
        /// The offending version text.
        text: String,
    },
    /// An `H` (header) line's text contains a newline or carriage return, which would
    /// split the header across physical lines.
    HeaderContainsNewline {
        /// 0-based position of the offending header in [`AscSchedule::headers`].
        header_index: usize,
        /// The offending header text.
        text: String,
    },
    /// An `F` (footnote) line's text contains a newline or carriage return; see
    /// [`Self::HeaderContainsNewline`].
    FootnoteContainsNewline {
        /// 0-based position of the offending footnote in [`AscSchedule::footnotes`].
        footnote_index: usize,
        /// The offending footnote text.
        text: String,
    },
    /// A tier's `G`-field notes contain a newline or carriage return, which would end
    /// the tier's `a` record line early and truncate the note.
    NotesContainNewline {
        /// 0-based position of the offending tier in [`AscSchedule::tiers`].
        tier_index: usize,
        /// The offending notes text.
        text: String,
    },
    /// A number is `NaN` or infinite, which [`super::parse_asc`] rejects.
    NonFiniteValue {
        /// 0-based position of the offending tier in [`AscSchedule::tiers`], or
        /// `None` for a header-level number.
        tier_index: Option<usize>,
        /// Which number: `"angle"`, `"mast"`, `"index"`, `"gear reference angle"` or
        /// `"refractive index"`.
        field: &'static str,
        /// The value as `Display` writes it (`NaN`, `inf` or `-inf`).
        value: String,
    },
    /// The gear tooth count is zero or larger than [`AscParseError::MAX_GEAR_TEETH`] in
    /// magnitude, which [`super::parse_asc`] rejects.
    GearTeethOutOfRange {
        /// The offending signed tooth count.
        gear_teeth: i32,
    },
    /// The symmetry order is zero or larger than [`AscParseError::MAX_GEAR_TEETH`], which
    /// [`super::parse_asc`] rejects.
    SymmetryOrderOutOfRange {
        /// The offending symmetry order.
        symmetry_order: u32,
    },
    /// The refractive index is not greater than `1.0`, which [`super::parse_asc`] rejects.
    RefractiveIndexOutOfRange {
        /// The value as `Display` writes it.
        value: String,
    },
}

impl fmt::Display for AscWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VersionContainsNewline { text } => write!(
                f,
                "the version {text:?} contains a line break, which would split the first line"
            ),
            Self::HeaderContainsNewline { header_index, text } => write!(
                f,
                "header #{header_index} {text:?} contains a line break, which would split it \
                 across physical lines"
            ),
            Self::FootnoteContainsNewline {
                footnote_index,
                text,
            } => write!(
                f,
                "footnote #{footnote_index} {text:?} contains a line break, which would split \
                 it across physical lines"
            ),
            Self::NotesContainNewline { tier_index, text } => write!(
                f,
                "tier #{tier_index}: notes {text:?} contain a line break, which would truncate \
                 them on re-parse"
            ),
            Self::NonFiniteValue {
                tier_index: Some(tier_index),
                field,
                value,
            } => write!(
                f,
                "tier #{tier_index}: {field} is {value}, which cannot be read back"
            ),
            Self::NonFiniteValue {
                tier_index: None,
                field,
                value,
            } => write!(f, "{field} is {value}, which cannot be read back"),
            Self::GearTeethOutOfRange { gear_teeth } => write!(
                f,
                "the gear tooth count {gear_teeth} is zero or beyond +-{}, which cannot be read \
                 back",
                AscParseError::MAX_GEAR_TEETH
            ),
            Self::SymmetryOrderOutOfRange { symmetry_order } => write!(
                f,
                "the symmetry order {symmetry_order} is zero or above {}, which cannot be read \
                 back",
                AscParseError::MAX_GEAR_TEETH
            ),
            Self::RefractiveIndexOutOfRange { value } => write!(
                f,
                "the refractive index {value} is not greater than 1, which cannot be read back"
            ),
        }
    }
}

impl std::error::Error for AscWriteError {}

/// `true` iff `name` would survive a plain `.asc` write/re-parse round trip as this
/// exact string -- equivalently, iff [`asc_safe_tier_name`] returns `name` unchanged
/// (borrowed, allocating nothing).
///
/// [`super::parse_asc`] splits every record on ASCII whitespace, so a name with an
/// embedded space, tab, or newline would read back as several tokens. The extra
/// tokens can be misread as `n`/`G` markers and corrupt the rest of the record.
/// An empty name is safe, and names joined with `/` are still one token.
///
/// [`to_asc_string`] sanitises an unsafe name via [`asc_safe_tier_name`] rather than
/// rejecting it; this predicate checks, without allocating, whether that happens.
#[must_use]
pub fn is_asc_safe_tier_name(name: &str) -> bool {
    !name.chars().any(char::is_whitespace)
}

/// Sanitises `name` into a value [`to_asc_string`] can safely write as a tier's
/// single ` n <name>` token.
///
/// Every run of Unicode whitespace (spaces, tabs, newlines, ...) becomes one `_`,
/// and leading/trailing whitespace is trimmed away entirely rather than becoming a
/// leading/trailing `_`. `"Crown Main"` becomes `"Crown_Main"`; `"  Star  "` becomes
/// `"Star"`; `""` stays `""`. Returns `name` itself, borrowed, whenever it is
/// already [`is_asc_safe_tier_name`] -- the common case allocates nothing.
///
/// The true name (e.g. `"Crown Main"`) is kept by the native design file; only a plain
/// `.asc` export carries this single-token form.
#[must_use]
pub fn asc_safe_tier_name(name: &str) -> Cow<'_, str> {
    if is_asc_safe_tier_name(name) {
        return Cow::Borrowed(name);
    }
    let mut out = String::with_capacity(name.len());
    let mut last_was_space = true; // leading whitespace is trimmed, not turned into `_`
    for ch in name.chars() {
        if ch.is_whitespace() {
            if !last_was_space {
                out.push('_');
            }
            last_was_space = true;
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    if out.ends_with('_') {
        out.pop();
    }
    Cow::Owned(out)
}

/// Serializes an [`AscSchedule`] back to `.asc` text.
///
/// Not byte-identical to hand-authored `GemCAD` output (whitespace and numbers are
/// normalized, a wrapped tier is written on one line, and a culet is always written as
/// `a -0 -<mast> <indices>`, see [`AscTier::angle_deg`]), but it round-trips
/// semantically. The one exception: a culet with no index comes back with the gear
/// tooth count as its index, which is the same azimuth-independent plane.
///
/// Names are written at the positions in [`AscTier::index_names`], as long as they still
/// agree with [`AscTier::name`]; a tier whose `name` was changed on its own is written
/// under that name after its first index. Every line ends with
/// [`AscSchedule::line_ending`]. Numbers use `Display`, which emits the shortest decimal
/// that reads back to the same `f64`, so no precision is lost. A mast is written as its
/// magnitude (the culet's sign is the documented `-<mast>`), and notes that are only
/// whitespace are left out.
///
/// A name is sanitised via [`asc_safe_tier_name`] before it becomes an `n` token. A
/// name that sanitises to nothing would leave the marker bare, so it is written as an
/// automatic label: the block letter (`C` crown, `G` girdle, `P` pavilion or culet)
/// and the tier's 1-based ordinal within that block, e.g. `C3`. A table is `Table`. A
/// label another tier really carries is skipped (the next ordinal is used), since meet
/// instructions refer to tiers by name.
///
/// # Errors
///
/// [`AscWriteError`] when the version, a header, a footnote, or tier notes string contains
/// a line break, when a tier angle, mast or index, the gear reference angle, or the
/// refractive index is `NaN` or infinite, or when the gear tooth count or symmetry order is
/// zero or above [`AscParseError::MAX_GEAR_TEETH`] (in magnitude, for the gear), or the
/// refractive index is not greater than `1.0`. [`AscSchedule::default`] is therefore not
/// writable as is.
pub fn to_asc_string(schedule: &AscSchedule) -> Result<String, AscWriteError> {
    validate_writable(schedule)?;

    let eol = schedule.line_ending.as_str();
    let mut out = String::new();

    // The parser keeps only the text after the `GemCad` keyword; strip a keyword the
    // version string still carries, or the header would read "GemCad GemCad 5.0".
    let version = schedule.gemcad_version.trim();
    let version = match version.get(..6) {
        Some(keyword)
            if keyword.eq_ignore_ascii_case("gemcad")
                && version[6..].starts_with(char::is_whitespace) =>
        {
            version[6..].trim_start()
        }
        _ => version,
    };
    let _ = write!(out, "GemCad {version}{eol}");
    let _ = write!(
        out,
        "g {} {}{eol}",
        schedule.gear_teeth, schedule.gear_reference_angle
    );
    let _ = write!(
        out,
        "y {} {}{eol}",
        schedule.symmetry_order,
        if schedule.mirror { "y" } else { "n" }
    );
    let _ = write!(out, "I {}{eol}", schedule.refractive_index);
    for header in &schedule.headers {
        let _ = write!(out, "H {header}{eol}");
    }

    let mut used_names: HashSet<String> = HashSet::new();
    for tier in &schedule.tiers {
        for (_, name) in written_names(tier).iter() {
            let safe = asc_safe_tier_name(name);
            if !safe.is_empty() {
                used_names.insert(safe.into_owned());
            }
        }
    }
    let mut g_count = 0usize;
    let mut c_count = 0usize;
    let mut p_count = 0usize;
    for tier in &schedule.tiers {
        let block_ordinal = if is_girdle(tier) {
            g_count += 1;
            g_count
        } else if tier.angle_deg > 0.0 {
            c_count += 1;
            c_count
        } else if tier.angle_deg < 0.0 || tier.is_culet() {
            p_count += 1;
            p_count
        } else {
            1
        };
        write_tier(
            &mut out,
            tier,
            block_ordinal,
            schedule.gear_teeth_abs(),
            &mut used_names,
        );
        out.push_str(eol);
    }

    for footnote in &schedule.footnotes {
        let _ = write!(out, "F {footnote}{eol}");
    }

    Ok(out)
}

/// `true` when `text` holds a newline or a carriage return. The reader turns either
/// into a line break, so neither may sit inside a single-line field.
fn has_line_break(text: &str) -> bool {
    text.contains(['\n', '\r'])
}

/// An [`AscWriteError::NonFiniteValue`] unless `value` is finite.
fn require_finite(
    tier_index: Option<usize>,
    field: &'static str,
    value: f64,
) -> Result<(), AscWriteError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(AscWriteError::NonFiniteValue {
            tier_index,
            field,
            value: value.to_string(),
        })
    }
}

/// Checks everything [`to_asc_string`] cannot write faithfully: a line break in a
/// header, footnote or tier note, a `NaN` or infinite number anywhere, and a gear, order or
/// refractive index the reader would refuse.
fn validate_writable(schedule: &AscSchedule) -> Result<(), AscWriteError> {
    if has_line_break(&schedule.gemcad_version) {
        return Err(AscWriteError::VersionContainsNewline {
            text: schedule.gemcad_version.clone(),
        });
    }
    for (header_index, text) in schedule.headers.iter().enumerate() {
        if has_line_break(text) {
            return Err(AscWriteError::HeaderContainsNewline {
                header_index,
                text: text.clone(),
            });
        }
    }
    for (footnote_index, text) in schedule.footnotes.iter().enumerate() {
        if has_line_break(text) {
            return Err(AscWriteError::FootnoteContainsNewline {
                footnote_index,
                text: text.clone(),
            });
        }
    }
    if schedule.gear_teeth == 0 || schedule.gear_teeth_abs() > AscParseError::MAX_GEAR_TEETH {
        return Err(AscWriteError::GearTeethOutOfRange {
            gear_teeth: schedule.gear_teeth,
        });
    }
    if schedule.symmetry_order == 0 || schedule.symmetry_order > AscParseError::MAX_GEAR_TEETH {
        return Err(AscWriteError::SymmetryOrderOutOfRange {
            symmetry_order: schedule.symmetry_order,
        });
    }
    require_finite(None, "gear reference angle", schedule.gear_reference_angle)?;
    require_finite(None, "refractive index", schedule.refractive_index)?;
    if schedule.refractive_index <= 1.0 {
        return Err(AscWriteError::RefractiveIndexOutOfRange {
            value: schedule.refractive_index.to_string(),
        });
    }
    for (tier_index, tier) in schedule.tiers.iter().enumerate() {
        if has_line_break(&tier.notes) {
            return Err(AscWriteError::NotesContainNewline {
                tier_index,
                text: tier.notes.clone(),
            });
        }
        let at = Some(tier_index);
        require_finite(at, "angle", tier.angle_deg)?;
        require_finite(at, "mast", tier.mast)?;
        for &index in &tier.indices {
            require_finite(at, "index", index)?;
        }
    }
    Ok(())
}

/// Whether `tier` is a girdle tier (`|angle| = 90` exactly, as the format writes it).
#[expect(
    clippy::float_cmp,
    reason = "the format marks a girdle by the literal angle 90; the angle is parsed or stored exactly"
)]
fn is_girdle(tier: &AscTier) -> bool {
    tier.angle_deg.abs() == 90.0
}

/// The label written for a facet name that sanitises to nothing: the tier's block
/// letter and `block_ordinal`, or `Table` for the table. A label already in `used` (a
/// name some tier really carries, or a label given out before) is skipped by taking the
/// next ordinal; the label returned is added to `used`.
fn auto_tier_name(tier: &AscTier, block_ordinal: usize, used: &mut HashSet<String>) -> String {
    let letter = if is_girdle(tier) {
        'G'
    } else if tier.angle_deg > 0.0 {
        'C'
    } else if tier.angle_deg < 0.0 || tier.is_culet() {
        'P'
    } else {
        'T'
    };
    let mut ordinal = block_ordinal;
    loop {
        let label = match (letter, ordinal) {
            ('T', 1) => "Table".to_string(),
            ('T', _) => format!("Table{ordinal}"),
            _ => format!("{letter}{ordinal}"),
        };
        if used.insert(label.clone()) {
            return label;
        }
        ordinal += 1;
    }
}

/// The `(position, name)` pairs [`write_tier`] writes for `tier`: the recorded
/// [`AscTier::index_names`] while they still fold into [`AscTier::name`] (or `name` is
/// empty), otherwise the tier's `name` alone, after the first index. Two fields hold one
/// fact, and a caller that renamed the tier through `name` means the new name.
fn written_names(tier: &AscTier) -> Cow<'_, [(usize, String)]> {
    if tier.name.is_empty() || folds_to(&tier.index_names, &tier.name) {
        Cow::Borrowed(&tier.index_names)
    } else {
        Cow::Owned(vec![(0, tier.name.clone())])
    }
}

/// Whether `index_names` fold into `name` the way [`super::parse_asc`] folds them: in
/// order, consecutive repeats collapsed, joined with `/`.
fn folds_to(index_names: &[(usize, String)], name: &str) -> bool {
    let mut rest = name;
    let mut last: Option<&str> = None;
    let mut first = true;
    for (_, part) in index_names {
        if last != Some(part.as_str()) {
            if !first {
                // A part after the first is preceded by the `/` joiner.
                let Some(tail) = rest.strip_prefix('/') else {
                    return false;
                };
                rest = tail;
            }
            let Some(tail) = rest.strip_prefix(part.as_str()) else {
                return false;
            };
            rest = tail;
            first = false;
            last = Some(part.as_str());
        }
    }
    rest.is_empty()
}

/// Collapses every run of CR/LF (real `.gcs` `<info>` values end in `\r\r\n`, and `.gem`
/// strings may hold any line break) into one space and trims, so the text fits on one
/// `.asc` line.
pub fn one_line(text: &str) -> String {
    text.split(['\r', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Writes one `a` record (without its line terminator).
///
/// A culet ([`AscTier::is_culet`]) is written as `a -0 -<mast> <indices>`, the form
/// `GemCAD` documents. It always has at least one index: when the tier has none, the
/// gear tooth count is used, since a culet is azimuth-independent and readers need an
/// index to create a facet.
///
/// Names go where [`written_names`] puts them. A name that sanitises to nothing is
/// written as [`auto_tier_name`] of `ordinal`, so the `n` marker is never bare. Notes
/// that are only whitespace are left out, since the reader would take them as empty.
fn write_tier(
    out: &mut String,
    tier: &AscTier,
    ordinal: usize,
    gear_teeth_abs: u32,
    used_names: &mut HashSet<String>,
) {
    let culet = tier.is_culet();
    if culet {
        let _ = write!(out, "a -0 {}", -tier.mast.abs());
    } else {
        let _ = write!(out, "a {} {}", tier.angle_deg, tier.mast.abs());
    }
    let gear_index = [f64::from(gear_teeth_abs)];
    let indices: &[f64] = if culet && tier.indices.is_empty() {
        &gear_index
    } else {
        &tier.indices
    };
    let names = written_names(tier);
    let mut write_name = |out: &mut String, name: &str| {
        let safe = asc_safe_tier_name(name);
        if safe.is_empty() {
            let _ = write!(out, " n {}", auto_tier_name(tier, ordinal, used_names));
        } else {
            let _ = write!(out, " n {safe}");
        }
    };
    if indices.is_empty() {
        for (_, name) in names.iter() {
            write_name(out, name);
        }
    } else {
        // A position past the end (indices removed after recording) stays on the last
        // index rather than being dropped.
        let last = indices.len() - 1;
        let mut names_at: Vec<Vec<&str>> = vec![Vec::new(); indices.len()];
        for (at, name) in names.iter() {
            names_at[(*at).min(last)].push(name);
        }
        for (idx, names_here) in indices.iter().zip(&names_at) {
            let _ = write!(out, " {idx}");
            for name in names_here {
                write_name(out, name);
            }
        }
    }
    if !tier.notes.trim().is_empty() {
        let _ = write!(out, " G {}", tier.notes);
    }
}

/// Prepends a `RECONSTRUCTED` marker to `schedule`'s headers, so a schedule whose masts were solved
/// rather than measured is not mistaken for authored cutting instructions.
///
/// Does nothing if the first header already is the marker.
///
/// `note` says how the schedule was derived; it follows the marker on the same line.
pub fn mark_reconstructed(schedule: &mut AscSchedule, note: &str) {
    let already_marked = schedule
        .headers
        .first()
        .is_some_and(|h| h.starts_with("RECONSTRUCTED"));
    if already_marked {
        return;
    }
    schedule.headers.insert(
        0,
        format!("RECONSTRUCTED -- mast distances are solved, not original -- {note}"),
    );
}
