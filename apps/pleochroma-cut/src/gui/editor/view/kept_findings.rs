//! The plan worker's manufacturability findings of the last solved generation, kept for a
//! finish-only edit.
//!
//! The findings (vanishing and undersized facets, off-gear indices, cut order, concave-tool
//! checks) are a function of the geometry alone. A haze, frosting, surface or material edit
//! moves no mast and no plane, so the findings the worker computed for the solve a finish-only
//! edit keeps are still the findings of the edited design. Reusing them spares the UI thread the
//! whole pass, whose concave-tool check builds the stone's solid.
//!
//! UI thread only: the two writers ([`remember`]) run from `push_solved_panel` and
//! `apply_late_findings`, and the reader ([`carry_forward`]) from the finish-only refresh.

use pleochroma_cut_core::ManufacturabilityWarning;
use std::sync::Arc;

/// The findings and the generation they were computed for.
type Kept = (u64, Arc<[ManufacturabilityWarning]>);

crate::gui::window_local::window_local! {
    static KEPT: Option<Kept>, holds: |_| false;
}

/// Keeps the worker's `findings` for `generation`, replacing an older copy. A copy for a newer
/// generation is left alone: a late frame must not move the stamp backwards.
pub(in crate::gui::editor) fn remember(generation: u64, findings: &[ManufacturabilityWarning]) {
    KEPT.with_mut(|kept| {
        if may_replace(kept.as_ref().map(|(stored, _)| *stored), generation) {
            *kept = Some((generation, Arc::from(findings)));
        }
    });
}

/// The findings kept for generation `from`, re-stamped to `to` (the generation a finish-only edit
/// produced), or `None` when the kept copy describes another generation. Re-stamping lets the
/// next finish-only edit find them again.
pub(in crate::gui::editor) fn carry_forward(
    from: u64,
    to: u64,
) -> Option<Arc<[ManufacturabilityWarning]>> {
    KEPT.with_mut(|kept| {
        let (stored, findings) = kept.as_mut()?;
        if *stored != from {
            return None;
        }
        *stored = to;
        Some(Arc::clone(findings))
    })
}

/// The findings kept for `generation`.
#[cfg(test)]
pub(super) fn of(generation: u64) -> Option<Arc<[ManufacturabilityWarning]>> {
    KEPT.with_mut(|kept| {
        kept.as_ref()
            .filter(|(stored, _)| *stored == generation)
            .map(|(_, findings)| Arc::clone(findings))
    })
}

/// Whether findings for `generation` may replace a kept copy stamped `stored`: any copy that is
/// not newer.
const fn may_replace(stored: Option<u64>, generation: u64) -> bool {
    match stored {
        None => true,
        Some(stored) => stored <= generation,
    }
}

#[cfg(test)]
mod tests {
    use super::{carry_forward, may_replace, remember};
    use pleochroma_cut_core::ManufacturabilityWarning;

    #[test]
    fn a_kept_copy_is_never_replaced_by_an_older_generation() {
        assert!(may_replace(None, 3));
        assert!(may_replace(Some(3), 3));
        assert!(may_replace(Some(3), 4));
        assert!(!may_replace(Some(4), 3));
    }

    #[test]
    fn a_kept_copy_is_carried_to_the_next_generation_only() {
        let finding = ManufacturabilityWarning::ToolsOverlap { a: 0, b: 1 };
        remember(7, std::slice::from_ref(&finding));
        let carried = carry_forward(7, 8).expect("the copy of the generation before");
        assert_eq!(carried.as_ref(), [finding].as_slice());
        assert!(carry_forward(7, 8).is_none(), "the copy moved on");
        assert!(carry_forward(5, 6).is_none(), "another generation");
    }

    #[test]
    fn findings_follow_a_finish_only_edit_one_generation_at_a_time() {
        let finding = ManufacturabilityWarning::ToolsOverlap { a: 0, b: 1 };
        remember(7, std::slice::from_ref(&finding));
        assert!(carry_forward(6, 7).is_none(), "another generation's copy");
        let carried = carry_forward(7, 8).expect("the copy of generation 7");
        assert_eq!(carried.as_ref(), [finding].as_slice());
        // The stamp moved with the edit, so the next finish-only edit finds it again.
        assert!(carry_forward(8, 9).is_some());
        assert!(carry_forward(8, 9).is_none(), "the copy is now stamped 9");
        // A late frame of an older generation cannot move the stamp back.
        remember(5, &[]);
        assert!(carry_forward(9, 10).is_some());
    }
}
