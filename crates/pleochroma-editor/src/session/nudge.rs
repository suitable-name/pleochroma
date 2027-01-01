//! Direct angle limits and feedback shared by nudges and handle drags.

use super::EditChange;
use pleochroma_cut_core::Design;

/// A vertical facet makes a right angle with the girdle plane.
pub const MAX_FACET_ANGLE_DEG: f64 = 90.0;

/// Which boundary prevented a nudge from reaching the requested angle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngleStop {
    /// Crossing zero would switch the tier's block.
    Zero,
    /// The requested magnitude exceeded a right angle.
    Ninety,
}

/// A nudge or offset worked out against the design and not yet applied.
pub(super) struct NudgePlan {
    /// `(row, old angle, new angle)` of every requested tier, in row order.
    pub(super) changes: Vec<(usize, f64, f64)>,
    /// The tiers a boundary held.
    pub(super) stops: Vec<NudgeStop>,
}

impl NudgePlan {
    /// Whether any new angle differs from the old one, bit for bit.
    pub(super) fn moves(&self) -> bool {
        self.changes
            .iter()
            .any(|(_, old, new)| old.to_bits() != new.to_bits())
    }
}

/// A tier that reached a boundary or was already there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NudgeStop {
    /// The tier's one-based label from [`tier_nudge_label`].
    pub label: String,
    /// The boundary that held the angle.
    pub at: AngleStop,
}

/// The change and boundary feedback for a signed or displayed angle nudge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NudgeOutcome {
    /// Present exactly when the design changed and generation advanced.
    pub change: Option<EditChange>,
    /// One entry per stopped tier, in order of first appearance in the request.
    pub stops: Vec<NudgeStop>,
}

impl AngleStop {
    /// The explanation for one stopped tier or a comma-separated group of labels.
    #[must_use]
    pub fn message(self, labels: &str) -> String {
        match self {
            Self::Zero => format!(
                "{labels} stopped at 0° -- nudging further would move it into the other block. \
                 Type the angle directly (e.g. \"-0\") to cross blocks on purpose."
            ),
            Self::Ninety => format!("{labels} stopped at 90° -- a facet angle is at most 90°."),
        }
    }
}

/// Groups stops by boundary, zero first, preserving target order within each group.
#[must_use]
pub fn nudge_stop_message(outcome: &NudgeOutcome) -> Option<String> {
    let mut messages = Vec::new();
    for at in [AngleStop::Zero, AngleStop::Ninety] {
        let labels: Vec<_> = outcome
            .stops
            .iter()
            .filter(|stop| stop.at == at)
            .map(|stop| stop.label.as_str())
            .collect();
        if !labels.is_empty() {
            messages.push(at.message(&labels.join(", ")));
        }
    }
    (!messages.is_empty()).then(|| messages.join(" "))
}

/// Rejects invalid angles before consulting their sign bits. A valid request
/// stays in the original block, including its signed zero, up to 90 degrees.
pub const fn clamp_direct_angle(current: f64, wanted: f64) -> Option<(f64, Option<AngleStop>)> {
    if !current.is_finite() || !wanted.is_finite() {
        return None;
    }
    let same_side = clamp_nudge_to_side(current, wanted);
    if same_side.to_bits() != wanted.to_bits() {
        return Some((same_side, Some(AngleStop::Zero)));
    }
    if same_side.abs() > MAX_FACET_ANGLE_DEG {
        return Some((
            MAX_FACET_ANGLE_DEG.copysign(same_side),
            Some(AngleStop::Ninety),
        ));
    }
    Some((same_side, None))
}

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
/// through the same limits as a drag, from signed zero to 90 degrees in magnitude.
#[must_use]
pub const fn displayed_nudge_delta(current: f64, displayed_delta: f64) -> f64 {
    if current.is_sign_negative() {
        -displayed_delta
    } else {
        displayed_delta
    }
}

/// A tier's label for a clamped-nudge explanation: `tier 5 (shown name)`.
///
/// The position counts from one like the tier table's own `#` column, and the shown name is
/// the Name column's: the tier's own name, or its code when it is blank or an old-style
/// label. A missing position reads `tier 5`.
#[must_use]
pub fn tier_nudge_label(design: &Design, index: usize) -> String {
    crate::tier_label::numbered_tier_label(design, index)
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

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::{AngleStop, clamp_direct_angle, clamp_nudge_to_side};

    /// A crown tier asked for minus zero is clamped to plus zero, and a pavilion tier
    /// asked for plus zero to minus zero. The float comparison treats the two zeros as
    /// equal, so only the bit comparison reports the clamp; an in-side request reports
    /// no stop and keeps its bits.
    #[test]
    fn a_crown_nudge_onto_the_other_zero_is_a_real_clamp() {
        let wanted = -0.0_f64;
        let nudged = clamp_nudge_to_side(1.0, wanted);
        assert_eq!(nudged.to_bits(), 0.0_f64.to_bits());
        assert_ne!(nudged.to_bits(), wanted.to_bits());
        assert_eq!(
            nudged.partial_cmp(&wanted),
            Some(Ordering::Equal),
            "the float comparison sees the two zeros as equal"
        );
        let (new, stop) = clamp_direct_angle(1.0, wanted).expect("a finite request is answered");
        assert_eq!(new.to_bits(), 0.0_f64.to_bits());
        assert_eq!(stop, Some(AngleStop::Zero));
    }

    #[test]
    fn a_nudge_that_stays_on_its_side_is_no_clamp() {
        let nudged = clamp_nudge_to_side(-1.0, -0.5);
        assert_eq!(nudged.to_bits(), (-0.5_f64).to_bits());
        let (new, stop) = clamp_direct_angle(-1.0, -0.5).expect("a finite request is answered");
        assert_eq!(new.to_bits(), (-0.5_f64).to_bits());
        assert_eq!(stop, None);
    }
}
