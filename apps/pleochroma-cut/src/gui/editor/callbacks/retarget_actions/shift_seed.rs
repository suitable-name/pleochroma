//! The Shift stage, retained independently of the selected Optimize check.
//!
//! This is view-only geometry. Apply still reads the selected proposal and its guarded
//! check; keeping a Shift reference must never make an unselected Optimize result apply.

use super::check_run::PrevalidatedEdit;
use pleochroma_cut_core::Design;
use pleochroma_editor::retarget::check::RetargetCheck;
use crate::gui::window_local::window_local;
use std::sync::Arc;

#[derive(Clone)]
struct ShiftSeed {
    source: Arc<Design>,
    preview: ShiftPreview,
}

window_local! {
    /// The Shift side of the comparison, for the design it was checked on.
    static SEED: Option<ShiftSeed>, holds: |_| false;
}

pub(super) fn clear() {
    SEED.set(None);
}

/// A certificate names valid geometry. An uncertified preview keeps its failing verdict
/// and can never authorize Apply; a check without geometry remains explicitly unavailable.
pub(super) fn install(
    source: &Arc<Design>,
    check: &RetargetCheck,
    edit: Option<&PrevalidatedEdit>,
) {
    let seed = ShiftSeed {
        source: Arc::clone(source),
        preview: ShiftPreview {
            candidate: check.candidate.clone(),
            validated: edit.is_some() && check.allows_apply() && check.candidate.is_some(),
            headline: check.validity.headline(),
        },
    };
    SEED.set(Some(seed));
}

/// Returns the Shift preview for this exact source design.
pub(super) fn preview(source: &Design) -> Option<ShiftPreview> {
    SEED.with(|seed| {
        seed.as_ref()
            .filter(|seed| seed.source.as_ref() == source)
            .map(|seed| seed.preview.clone())
    })
}

#[derive(Clone)]
pub(super) struct ShiftPreview {
    pub(super) candidate: Option<Design>,
    pub(super) validated: bool,
    pub(super) headline: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{ConstraintTier, Edit, PreformSpec, ScheduleMeta};
    use pleochroma_editor::retarget::{
        metrics::RetargetMetrics,
        validity::{InvalidReason, RetargetValidity, ValidityStatus},
    };

    fn design() -> Design {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    }

    fn check(candidate: Design) -> RetargetCheck {
        let mut validity = RetargetValidity::unchecked(&InvalidReason::NotClosed);
        validity.status = ValidityStatus::Valid;
        validity.reasons.clear();
        RetargetCheck {
            candidate: Some(candidate),
            baseline: None,
            validity,
            anchors: Vec::new(),
            metrics: RetargetMetrics::default(),
        }
    }

    #[test]
    fn picking_an_optimized_check_does_not_replace_the_shift_reference() {
        let source = Arc::new(design());
        let mut shifted = Design::clone(&source);
        shifted.tiers[0].angle_deg += 1.0;
        let certificate = (Arc::clone(&source), Edit::Batch(Vec::new()));
        install(&source, &check(shifted.clone()), Some(&certificate));

        let mut optimized = Design::clone(&source);
        optimized.tiers[0].angle_deg += 2.0;
        super::super::check_run::set_check_for_test(
            Some(pleochroma_editor::EditorSession::fresh().current_design_id()),
            Some(check(optimized)),
        );
        let shown = preview(&source).expect("Shift survives candidate selection");
        assert_eq!(shown.candidate, Some(shifted));
        assert!(shown.validated);
        clear();
    }

    #[test]
    fn a_changed_source_never_reuses_the_shift_side() {
        let source = Arc::new(design());
        let certificate = (Arc::clone(&source), Edit::Batch(Vec::new()));
        install(&source, &check(Design::clone(&source)), Some(&certificate));
        let mut changed = Design::clone(&source);
        changed.tiers[0].angle_deg += 1.0;
        assert!(preview(&changed).is_none());
        clear();
        assert!(preview(&source).is_none());
    }

    #[test]
    fn an_uncertified_shift_is_never_labeled_validated() {
        let source = Arc::new(design());
        let certificate = (Arc::clone(&source), Edit::Batch(Vec::new()));
        let mut failed = check(Design::clone(&source));
        failed.candidate = None;
        // Establish source identity as the worker does through its baseline, then
        // exercise a delivered check with no usable Shift geometry.
        install(&source, &failed, Some(&certificate));
        let shown = preview(&source).expect("source identified");
        assert!(shown.candidate.is_none());
        assert!(!shown.validated);
        // Buildable geometry without a certificate stays an unvalidated preview.
        install(&source, &check(Design::clone(&source)), None);
        let shown = preview(&source).expect("uncertified preview");
        assert!(!shown.validated);
        clear();
    }
}
