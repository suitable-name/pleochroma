//! Editor wording for edit refusals.
//!
//! The core's [`EditError`] writes tier positions from zero and names no tier. Editor text
//! counts every tier position from one, with `tier N (shown name)` for a tier the design has
//! (the tier table's Name column rule) and `tier N` for a position it does not have. The
//! typed [`EditError`] itself, its zero-based index and any detail stay as returned, so a
//! caller can still inspect the refusal; call [`edit_error_text`] for the words to show.

use crate::{
    manipulate::dependents::MeetPlanError,
    session::SessionEditError,
    tier_label::{concave_reference, flat_labels, flat_reference_in},
};
use pleochroma_cut_core::{
    Design, EditError, EditRefusal, TierLabelInfo, optimize::MaterializeError,
};

#[cfg(test)]
mod tests;

/// `error` worded for the cutter against `design`.
///
/// Tier positions count from one, and an existing tier is named as the tier table names it.
/// Relation and whole-design sentences keep their own detail unchanged.
#[must_use]
pub fn edit_error_text(design: &Design, error: &EditError) -> String {
    let labels = if names_flat_tier(error.reason) {
        flat_labels(&design.tiers)
    } else {
        Vec::new()
    };
    render(Some((design, &labels)), error)
}

/// [`edit_error_text`] when no design is at hand: positions count from one and no tier is
/// named (`tier N`).
#[must_use]
pub fn edit_error_text_without_design(error: &EditError) -> String {
    render(None, error)
}

/// [`edit_error_text`] for any refusal a session edit returns.
#[must_use]
pub fn session_edit_error_text(design: &Design, error: &SessionEditError) -> String {
    match error {
        SessionEditError::Edit(cause) => edit_error_text(design, cause),
        other => other.to_string(),
    }
}

/// [`edit_error_text`] for a tier-save or copy plan refusal.
#[must_use]
pub fn meet_plan_error_text(design: &Design, error: &MeetPlanError) -> String {
    match error {
        MeetPlanError::Edit(cause) => edit_error_text(design, cause),
        other => other.to_string(),
    }
}

/// [`edit_error_text`] for an Optimize or Retarget materialization refusal.
#[must_use]
pub fn materialize_error_text(design: &Design, error: &MaterializeError) -> String {
    match error {
        MaterializeError::Edit(cause) => edit_error_text(design, cause),
        _ => error.to_string(),
    }
}

/// Whether the refusal names a flat tier position or tier name.
const fn names_flat_tier(reason: EditRefusal) -> bool {
    matches!(
        reason,
        EditRefusal::OutOfRange
            | EditRefusal::InvalidValue
            | EditRefusal::NameClash
            | EditRefusal::PositionNotInTier
            | EditRefusal::FollowsRelation
            | EditRefusal::LastFixedDepth
    )
}

fn render(design: Option<(&Design, &[TierLabelInfo])>, error: &EditError) -> String {
    match error.reason {
        EditRefusal::OutOfRange => format!(
            "Tier {} is out of range: the design has {}.",
            flat_ref(design, error),
            tier_count(error.tier_count)
        ),
        EditRefusal::InvalidValue => format!(
            "The value given for tier {} cannot be used.",
            flat_ref(design, error)
        ),
        EditRefusal::NameClash => format!(
            "The name of tier {} clashes with a tier of the other kind.",
            clash_ref(design, error)
        ),
        EditRefusal::ConcaveTier => {
            let phrase = concave_count(error.tier_count);
            let reference = concave_ref(design, error);
            error.detail.as_ref().map_or_else(
                || {
                    format!(
                        "Concave tier {reference} would not be valid (the design has {phrase})."
                    )
                },
                |detail| {
                    format!(
                        "Concave tier {reference} would not be valid: {detail} (the design has \
                         {phrase})."
                    )
                },
            )
        }
        EditRefusal::ConcaveOutOfRange => format!(
            "Concave tier {} is out of range: the design has {}.",
            concave_ref(design, error),
            concave_count(error.tier_count)
        ),
        EditRefusal::PositionNotInTier => format!(
            "Tier {} has no facet at that index-wheel position.",
            flat_ref(design, error)
        ),
        EditRefusal::FollowsRelation => error.detail.clone().unwrap_or_else(|| {
            format!(
                "Tier {} follows a relation, so its angle cannot be set directly.",
                flat_ref(design, error)
            )
        }),
        EditRefusal::RelationUnsatisfied => error.detail.clone().unwrap_or_else(|| {
            "The relations between the tiers cannot be satisfied after this edit.".to_string()
        }),
        EditRefusal::LastFixedDepth => error.detail.clone().unwrap_or_else(|| {
            format!(
                "Tier {} is the only fixed depth of its block, so it stays pinned.",
                flat_ref(design, error)
            )
        }),
        EditRefusal::InconsistentSchedule => format!(
            "The replacement design does not hold together: refused at position {}.",
            error.index.saturating_add(1)
        ),
        EditRefusal::WholeDesign => error.detail.clone().unwrap_or_else(|| error.to_string()),
        _ => error.to_string(),
    }
}

/// `N (shown name)` for the flat tier `error` names, or `N` alone when the design does not
/// have that tier or is not the design the refusal was raised against.
fn flat_ref(design: Option<(&Design, &[TierLabelInfo])>, error: &EditError) -> String {
    match design {
        Some((design, labels))
            if design.tiers.len() == error.tier_count
                && design.tiers.get(error.index).is_some() =>
        {
            flat_reference_in(design, labels, error.index)
        }
        _ => position_number(error.index),
    }
}

/// `N (shown name)` for the concave tier `ConcaveTier` or `ConcaveOutOfRange` names.
fn concave_ref(design: Option<(&Design, &[TierLabelInfo])>, error: &EditError) -> String {
    match design {
        Some((design, _))
            if design.concave_tiers.len() == error.tier_count
                && design.concave_tiers.get(error.index).is_some() =>
        {
            concave_reference(design, error.index)
        }
        _ => position_number(error.index),
    }
}

/// `N (shown name)` for a `NameClash`, whose position may be a flat tier or a concave one:
/// the list whose length matches the refusal's count names the tier, and when both could,
/// only the number is shown.
fn clash_ref(design: Option<(&Design, &[TierLabelInfo])>, error: &EditError) -> String {
    let Some((design, labels)) = design else {
        return position_number(error.index);
    };
    let flat = design.tiers.len() == error.tier_count && design.tiers.get(error.index).is_some();
    let concave = design.concave_tiers.len() == error.tier_count
        && design.concave_tiers.get(error.index).is_some();
    match (flat, concave) {
        (true, false) => flat_reference_in(design, labels, error.index),
        (false, true) => concave_reference(design, error.index),
        _ => position_number(error.index),
    }
}

/// The one-based number of position `index` without overflow.
fn position_number(index: usize) -> String {
    index.saturating_add(1).to_string()
}

fn tier_count(count: usize) -> String {
    format!("{count} {}", if count == 1 { "tier" } else { "tiers" })
}

fn concave_count(count: usize) -> String {
    format!(
        "{count} concave {}",
        if count == 1 { "tier" } else { "tiers" }
    )
}
