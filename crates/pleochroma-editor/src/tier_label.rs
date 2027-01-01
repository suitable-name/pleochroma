//! The name the tier table shows in its Name column, and the tier names editor messages use.
//!
//! A flat tier with an ordinary stored name (a trimmed name that is neither empty nor an
//! old-style `123-ABC` label) is shown by that stored spelling. A blank or old-style tier is
//! shown by its standard code from [`compute_tier_labels`]. A message that gives a tier's
//! position writes `tier N (shown name)`, counted from one; a missing position is `tier N`,
//! counted safely from one.
//!
//! Bulk callers compute the code list once with [`flat_labels`] and pass it to the `*_in`
//! helpers, so a row list or a message list never recomputes codes for each row, partner or
//! notice.

pub use pleochroma_cut_core::design::labelling::shows_code;
use pleochroma_cut_core::{ConstraintTier, Design, TierLabelInfo, compute_tier_labels};

/// Counts flat code-list computations for tests that pin one computation for a bulk display.
#[cfg(test)]
pub mod probe {
    use std::cell::Cell;

    thread_local! {
        static COMPUTATIONS: Cell<usize> = const { Cell::new(0) };
    }

    /// Runs `run` and returns its result with how many flat code lists were computed.
    pub fn count_computations<T>(run: impl FnOnce() -> T) -> (T, usize) {
        let before = COMPUTATIONS.with(Cell::get);
        let result = run();
        (result, COMPUTATIONS.with(Cell::get) - before)
    }

    pub(super) fn record() {
        COMPUTATIONS.with(|count| count.set(count.get() + 1));
    }
}

#[cfg(test)]
mod tests;

/// The standard codes of `tiers`, computed once per call.
#[must_use]
pub fn flat_labels(tiers: &[ConstraintTier]) -> Vec<TierLabelInfo> {
    #[cfg(test)]
    probe::record();
    compute_tier_labels(tiers)
}

/// `tier N` for the 0-based position `index`, counted from one without overflow.
#[must_use]
pub fn position_label(index: usize) -> String {
    format!("tier {}", index.saturating_add(1))
}

/// `N (shown name)` for flat tier `index`, or `N` alone for a missing position.
#[must_use]
pub fn flat_reference_in(design: &Design, labels: &[TierLabelInfo], index: usize) -> String {
    let number = index.saturating_add(1);
    design
        .flat_name_with(labels, index)
        .map_or_else(|| number.to_string(), |shown| format!("{number} ({shown})"))
}

/// `N (shown name)` for concave tier `index`, or `N` alone for a missing position.
#[must_use]
pub fn concave_reference(design: &Design, index: usize) -> String {
    let number = index.saturating_add(1);
    match design.concave_tiers.get(index) {
        Some(_) => format!("{number} ({})", shown_concave_name(design, index)),
        None => number.to_string(),
    }
}

/// The Name column text of flat tier `index`, given a code list from [`flat_labels`].
///
/// An ordinary stored name is kept intact, padding included. A blank or old-style name reads
/// as `labels[index].code`; a missing position reads `tier N`.
#[must_use]
pub fn shown_name_in(design: &Design, labels: &[TierLabelInfo], index: usize) -> String {
    design.shown_tier_name_in(labels, index)
}

/// The Name column text of flat tier `index`, computing the codes once for the call.
#[must_use]
pub fn shown_tier_name(design: &Design, index: usize) -> String {
    shown_name_in(design, &flat_labels(&design.tiers), index)
}

/// The Name column text of every flat tier, in stored order, from one code list.
#[must_use]
pub fn shown_names_in(design: &Design, labels: &[TierLabelInfo]) -> Vec<String> {
    (0..design.tiers.len())
        .map(|index| shown_name_in(design, labels, index))
        .collect()
}

/// The Name column text of every flat tier, in stored order, computing the codes once.
#[must_use]
pub fn shown_tier_names(design: &Design) -> Vec<String> {
    shown_names_in(design, &flat_labels(&design.tiers))
}

/// `tier N (shown name)` for flat tier `index`, or `tier N` for a missing position.
#[must_use]
pub fn numbered_label_in(design: &Design, labels: &[TierLabelInfo], index: usize) -> String {
    design.flat_tier_in_sentence_with(labels, index)
}

/// `tier N (shown name)` for flat tier `index`, computing the codes once for the call.
#[must_use]
pub fn numbered_tier_label(design: &Design, index: usize) -> String {
    numbered_label_in(design, &flat_labels(&design.tiers), index)
}

/// The name a message uses for flat tier `index`: its own stored name when it has an ordinary
/// one, else `tier N (code)` from the Name column rule; `tier N` when the position is missing.
#[must_use]
pub fn message_label_in(design: &Design, labels: &[TierLabelInfo], index: usize) -> String {
    match design.tiers.get(index) {
        Some(tier) if !shows_code(tier) => tier.name.clone(),
        Some(_) => numbered_label_in(design, labels, index),
        None => position_label(index),
    }
}

/// [`message_label_in`] computing the codes once for the call.
#[must_use]
pub fn message_tier_label(design: &Design, index: usize) -> String {
    message_label_in(design, &flat_labels(&design.tiers), index)
}

/// The Name column text of concave tier `index`: its literal stored name (a slash in it is
/// part of the name), or its code when the name is blank; `tier N` for a missing position.
#[must_use]
pub fn shown_concave_name(design: &Design, index: usize) -> String {
    match design.concave_tiers.get(index) {
        Some(tier) if !tier.name.trim().is_empty() => tier.name.clone(),
        Some(_) => design
            .tier_codes()
            .concave
            .get(index)
            .map_or_else(|| position_label(index), |label| label.code.clone()),
        None => position_label(index),
    }
}
