//! The helpers behind the angle nudges of [`EditorSession`](super::EditorSession): the side
//! clamp, the displayed delta, the labels of a clamped tier, the stale test and the coalescing
//! key.

use pleochroma_cut_core::ConstraintTier;

/// Clamps a nudged angle to the ORIGINAL tier's crown/pavilion side instead of letting it
/// cross zero.
///
/// The meet solver's side rule (negative is pavilion, non-negative crown, `-0.0` forces
/// pavilion) means a nudge that crosses zero would silently reclassify the tier into the
/// other block.
///
/// `-0.0`/`0.0` are the two
/// boundary values, so the clamped result still carries the correct side.
#[must_use]
pub const fn clamp_nudge_to_side(current: f64, nudged: f64) -> f64 {
    if current.is_sign_negative() == nudged.is_sign_negative() {
        return nudged;
    }
    if current.is_sign_negative() {
        -0.0
    } else {
        0.0
    }
}

/// The signed change that moves the number a tier's row SHOWS by `displayed_delta`
/// degrees.
///
/// The tier table prints the angle's magnitude (a pavilion tier's `-40` reads `40`, the
/// side being the label), so "up" has to make that number bigger. A crown tier's stored
/// angle is positive and takes the delta as it is; a pavilion tier's is negative (a `-0.0`
/// culet included), so its stored value moves the other way. The result still goes
/// through [`clamp_nudge_to_side`], which stops a tier at zero.
#[must_use]
pub const fn displayed_nudge_delta(current: f64, displayed_delta: f64) -> f64 {
    if current.is_sign_negative() {
        -displayed_delta
    } else {
        displayed_delta
    }
}

/// A tier's short label for a clamped-nudge explanation -- `"tier 5 (Girdle)"` when
/// named, else `"tier 5"` (1-based, matching the tier table's own `#` column).
#[must_use]
pub fn tier_nudge_label(tier: &ConstraintTier, index: usize) -> String {
    if tier.name.is_empty() {
        format!("tier {}", index + 1)
    } else {
        format!("tier {} ({})", index + 1, tier.name)
    }
}

/// Whether an analysis result stamped with `result_generation` is stale against
/// `current_generation`, i.e. the design moved on since it was computed.
///
/// `None` (no
/// result yet) is never stale -- there is nothing to badge.
#[must_use]
pub const fn result_is_stale(result_generation: Option<u64>, current_generation: u64) -> bool {
    match result_generation {
        Some(g) => g != current_generation,
        None => false,
    }
}

/// The coalescing key for an angle nudge targeting exactly `targets` (a single row,
/// or every row in a multi-select group).
///
/// Order-independent (sorted and deduplicated
/// first), so nudging `{3, 4}` hashes the same whichever row the event fired on, but
/// distinct from nudging `3` alone: a different target SET never coalesces.
#[must_use]
pub fn angle_nudge_coalesce_key(targets: &[usize]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut sorted = targets.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    // Hashes each element via an explicit loop, not `sorted.hash(&mut hasher)` on the
    // whole `Vec` -- clippy::nursery's `collection_is_never_read` does not recognize
    // a `Hash` call on the whole collection as "reading" it and flags it as dead.
    sorted.len().hash(&mut hasher);
    for value in &sorted {
        value.hash(&mut hasher);
    }
    hasher.finish()
}
