//! The selection hint a newly selected facet gets.
//!
//! It says what the three handles do (with Larger
//! Handles on, for touch screens and pens that have no hover), or why a tier whose angle
//! follows a relation has no angle handle.

use super::{handles::HandleAvailability, text};

/// What the handles sit on, for noticing a new selection: the tier's index and whether it
/// is the provisional slice tier.
pub type SelectionKey = (usize, bool);

/// Whether the handles just landed on a new committed selection whose angle follows a relation.
///
/// That is the moment to say why it has no angle handle (a hidden handle cannot be hovered to
/// ask). Never for the provisional slice tier, and never for a frame that merely re-places the
/// handles already on screen.
#[must_use]
pub fn driven_hint_due(previous: Option<SelectionKey>, now: SelectionKey) -> bool {
    !now.1 && previous != Some(now)
}

/// Whether the handles just landed on a new committed selection while "Larger Handles" is on.
///
/// That is the moment to word what the three handles do, because a touch screen or pen has no
/// hover to show it. Never for the provisional slice tier (its own hint is showing), and never
/// for a frame that merely re-places the handles already on screen.
#[must_use]
pub fn selection_hint_due(
    large_handles: bool,
    previous: Option<SelectionKey>,
    now: SelectionKey,
) -> bool {
    large_handles && !now.1 && previous != Some(now)
}

/// The hint a newly selected facet gets, if any.
///
/// A tier whose angle follows a relation says why it has no angle handle, whatever the handle
/// size; any other tier gets the selection hint only with "Larger Handles" on. `label` opens
/// the sentence, so an unnamed tier reads `"Tier 5"`; `driven_by` is the relation as a cutter
/// reads it (`"P1 - 2"`), or `None` for a free angle. `previous` is the selection the handles
/// sat on before this frame, and `now` the tier and provisional flag they sit on now.
#[must_use]
pub fn selection_hint_text(
    label: &str,
    driven_by: Option<&str>,
    large_handles: bool,
    previous: Option<SelectionKey>,
    now: SelectionKey,
) -> Option<String> {
    if let Some(relation) = driven_by {
        return driven_hint_due(previous, now)
            .then(|| text::angle_follows_relation_hint(label, relation));
    }
    selection_hint_due(large_handles, previous, now).then(|| text::handle_select_hint(label))
}

/// Everything the selection hint of the handles on screen depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionContext {
    /// What the handles sit on.
    pub key: SelectionKey,
    /// The tier's name, which opens the sentence.
    pub label: String,
    /// The relation its angle follows, as a cutter reads it, or `None` for a free angle.
    pub driven_by: Option<String>,
    /// Whether "Larger Handles" is on.
    pub large_handles: bool,
    /// The handles on screen: the selection hint names only these.
    pub shown: HandleAvailability,
}

/// What the hint line does when the handles are on `now`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HintChange {
    /// Nothing changed since the last context: the line stays as it is, so a selection is
    /// explained once and not on every frame.
    Keep,
    /// Show this sentence.
    Show(String),
    /// The new context has no sentence: an earlier selection hint leaves the line.
    Clear,
}

/// The hint line's change from the context `previous` last handled to `now`.
///
/// A front end that keeps the whole context treats every change as a fresh selection, so an
/// edited relation, a renamed tier or a "Larger Handles" switch on the same tier words the
/// line anew (see [`selection_hint_text`] for the sentence).
#[must_use]
pub fn hint_change(previous: Option<&SelectionContext>, now: &SelectionContext) -> HintChange {
    if previous == Some(now) {
        return HintChange::Keep;
    }
    selection_hint_text(
        &now.label,
        now.driven_by.as_deref(),
        now.large_handles,
        None,
        now.key,
    )
    .map(|sentence| {
        // A relation's explanation stays; the free hint names the handles on screen.
        if now.driven_by.is_none() {
            text::handle_select_hint_for(&now.label, now.shown)
        } else {
            sentence
        }
    })
    .map_or(HintChange::Clear, HintChange::Show)
}

#[cfg(test)]
mod tests;
