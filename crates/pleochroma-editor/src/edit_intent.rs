//! Edits queued by a caller between refreshes.
//!
//! [`EditIntentQueue`] keeps one pending edit. Compatible edits coalesce, and a
//! post that cannot coalesce returns the previous pending edit for immediate
//! delivery. The caller chooses when to drain the queue.

use crate::manipulate::DragValue;
use std::{mem::discriminant, time::Duration};

/// The usual drain interval while an intent is pending.
pub const DRAIN_INTERVAL: Duration = Duration::from_millis(16);

/// One coalescable edit request.
#[derive(Debug, Clone, PartialEq)]
pub enum EditIntent {
    /// An angle nudge (Up/Down key or scroll wheel) on `targets`.
    ///
    /// The target list represents one selection. Its order must match for
    /// nudges to coalesce. Deltas are summed when both and their sum are finite.
    NudgeAngle { targets: Vec<usize>, delta_deg: f64 },
    /// A step of the Cut slider, carrying the latest tier cutoff.
    CutOff { count: i32 },
    /// A request to apply the current crown shift from the Retarget controls.
    RetargetCrown,
    /// A handle drag of tier `tier` at the value the pointer requests.
    ///
    /// Only the same `tier` and [`DragValue`] kind merge.
    DragTier { tier: usize, value: DragValue },
}

impl EditIntent {
    /// Coalesces a compatible `incoming` edit into this one.
    ///
    /// Matching nudges sum their deltas. Matching Cut slider steps and tier
    /// drags keep the newest value, and repeated crown-shift requests coalesce.
    ///
    /// # Errors
    ///
    /// For incompatible edits, including nudges with a nonfinite delta or sum,
    /// this returns `incoming` and leaves the pending edit intact. The session
    /// validates each separately delivered nudge.
    pub fn merge(&mut self, incoming: Self) -> Result<(), Self> {
        match (self, &incoming) {
            (
                Self::NudgeAngle { targets, delta_deg },
                Self::NudgeAngle {
                    targets: other_targets,
                    delta_deg: other_delta,
                },
            ) if targets == other_targets => {
                if !delta_deg.is_finite() || !other_delta.is_finite() {
                    return Err(incoming);
                }
                let sum = *delta_deg + *other_delta;
                if !sum.is_finite() {
                    return Err(incoming);
                }
                *delta_deg = sum;
            }
            (Self::CutOff { count }, Self::CutOff { count: other_count }) => {
                *count = *other_count;
            }
            (Self::RetargetCrown, Self::RetargetCrown) => {}
            (
                Self::DragTier { tier, value },
                Self::DragTier {
                    tier: other_tier,
                    value: other_value,
                },
            ) if tier == other_tier && discriminant(value) == discriminant(other_value) => {
                *value = *other_value;
            }
            _ => return Err(incoming),
        }
        Ok(())
    }
}

/// A deterministic single-slot queue for edits between caller-driven drains.
#[derive(Debug, Default)]
pub struct EditIntentQueue {
    pending: Option<EditIntent>,
}

impl EditIntentQueue {
    /// Posts an edit, returning an older incompatible edit for immediate delivery.
    ///
    /// The incoming edit stays pending if it cannot merge. Apply any returned
    /// edit before posting or draining again to preserve posting order. End
    /// any borrow of the queue or its containing UI state before applying it.
    #[must_use]
    pub fn post(&mut self, incoming: EditIntent) -> Option<EditIntent> {
        let Some(pending) = &mut self.pending else {
            self.pending = Some(incoming);
            return None;
        };
        let incoming = pending.merge(incoming).err()?;
        self.pending.replace(incoming)
    }

    /// Whether no edit is pending.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.pending.is_none()
    }

    /// Takes the remaining pending edit. Release any UI borrow before applying it.
    #[must_use]
    pub const fn drain(&mut self) -> Option<EditIntent> {
        self.pending.take()
    }
}

#[cfg(test)]
mod tests;
