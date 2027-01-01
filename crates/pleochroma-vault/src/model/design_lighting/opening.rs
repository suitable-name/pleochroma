//! What opening a design should do: what the library holds for it ([`Lookup`]), what to do
//! about that ([`decide`]) and what to tell the cutter. Pure functions, tested without a window.
//!
//! Both apps share these rules and [`LightingValues`]'s JSON. Which rigs are offered stays
//! per app: [`lookup_from_row`] takes the app's own check for a row's lighting rig.

use super::values::LightingValues;
use std::collections::HashSet;

/// What the library holds for a design, as far as this build can use it.
#[derive(Debug, Clone, PartialEq)]
pub enum Lookup {
    /// No lighting is stored, or no design is open.
    NoRow,
    /// Usable lighting.
    Row(LightingValues),
    /// The row names a lighting rig this build does not have.
    UnknownRig(String),
    /// The row (or the library) could not be read.
    Unreadable(String),
}

impl Lookup {
    /// Whether a row exists for the design, usable or not.
    #[must_use]
    pub const fn has_row(&self) -> bool {
        !matches!(self, Self::NoRow)
    }

    /// The line the Lighting tab shows under the heading.
    #[must_use]
    pub fn summary_text(&self) -> String {
        match self {
            Self::NoRow => String::new(),
            Self::Row(values) => values.summary(),
            Self::UnknownRig(rig) => format!(
                "The saved lighting uses '{rig}', which this version does not have, \
                 so your normal lighting is used."
            ),
            Self::Unreadable(reason) => {
                format!("The saved lighting could not be read ({reason}).")
            }
        }
    }
}

/// Reads a stored row's JSON into a [`Lookup`]: the pure half of reading the library.
///
/// `known_rig` tells whether this app offers the lighting rig a parsed row names; it runs
/// only for a row that parsed.
#[must_use]
pub fn lookup_from_row(
    settings_json: Option<&str>,
    known_rig: impl FnOnce(&str) -> bool,
) -> Lookup {
    let Some(text) = settings_json else {
        return Lookup::NoRow;
    };
    match LightingValues::from_json(text) {
        Err(reason) => Lookup::Unreadable(reason),
        Ok(values) => {
            if known_rig(&values.lighting_rig) {
                Lookup::Row(values)
            } else {
                Lookup::UnknownRig(values.lighting_rig)
            }
        }
    }
}

/// What to do to the live view when a design opens.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Leave the lighting as it is.
    Keep,
    /// Show this lighting.
    Apply(LightingValues),
    /// Put the app's normal lighting back.
    Restore,
}

/// What to tell the cutter after a design opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    /// The design's saved lighting is now showing.
    UsingSaved,
    /// The design has none, so the normal lighting is back.
    BackToNormal,
    /// The saved lighting names a rig this version does not have.
    UnknownRig(String),
    /// The saved lighting could not be read.
    Unreadable(String),
}

/// A plan and the note that goes with it.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    /// What the live view should do.
    pub plan: Plan,
    /// What to tell the cutter, if anything.
    pub note: Option<Note>,
}

/// Decides what opening a design does, given what the library holds for it and whether a
/// design's own lighting is showing now (`override_active`).
///
/// - Usable saved lighting is applied.
/// - No saved lighting restores the normal lighting if a design's own is showing, and
///   changes nothing otherwise.
/// - Saved lighting that cannot be used (an unknown rig, an unreadable row) falls back to
///   the normal lighting the same way, and says so.
#[must_use]
pub fn decide(lookup: &Lookup, override_active: bool) -> Decision {
    let back = if override_active {
        Plan::Restore
    } else {
        Plan::Keep
    };
    match lookup {
        Lookup::NoRow => Decision {
            note: override_active.then_some(Note::BackToNormal),
            plan: back,
        },
        Lookup::Row(values) => Decision {
            plan: Plan::Apply(values.clone()),
            note: Some(Note::UsingSaved),
        },
        Lookup::UnknownRig(rig) => Decision {
            plan: back,
            note: Some(Note::UnknownRig(rig.clone())),
        },
        Lookup::Unreadable(reason) => Decision {
            plan: back,
            note: Some(Note::Unreadable(reason.clone())),
        },
    }
}

/// Whether the note describes a normal outcome or a partial failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Info,
    Warning,
}

/// The message text and kind for `note`.
#[must_use]
pub fn note_text(note: &Note) -> (String, NoteKind) {
    match note {
        Note::UsingSaved => ("Using this design's saved lighting.".to_string(), NoteKind::Info),
        Note::BackToNormal => ("Back to your normal lighting.".to_string(), NoteKind::Info),
        Note::UnknownRig(rig) => (
            format!(
                "This design's saved lighting uses '{rig}', which this version does not \
                 have. Your normal lighting is used instead."
            ),
            NoteKind::Warning,
        ),
        Note::Unreadable(reason) => (
            format!(
                "This design's saved lighting could not be read ({reason}). Your normal \
                 lighting is used instead."
            ),
            NoteKind::Warning,
        ),
    }
}

/// Whether a problem note is new for `design_uuid` in this session, and records it if so:
/// a design that cannot use its saved lighting says so once, not on every reopen.
#[must_use]
pub fn first_time_for<S: std::hash::BuildHasher>(
    told: &mut HashSet<String, S>,
    design_uuid: &str,
) -> bool {
    told.insert(design_uuid.to_string())
}

/// Whether the answer to an asked-for lookup or decode (`asked`: the opening it was started
/// for) still counts, given the number of the latest opening or reset (`latest`).
#[must_use]
pub const fn answer_is_current(asked: u64, latest: u64) -> bool {
    asked == latest
}
