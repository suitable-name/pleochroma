//! The window-free part of Apply's second look at a finished check.
//!
//! A check is made for one target and one source design. Apply compares both with what is live
//! now; the decision is this pure function, so it is tested without a window.

use super::checked_target::{CheckedTarget, DRIFT_SENTENCE};
use crate::gui::messages::MessageKind;
use pleochroma_cut_core::{Design, EditError};
use std::sync::Arc;

/// Why Apply committed nothing, and whether the change has to be worked out again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Refusal {
    /// The message the cutter reads.
    pub(super) text: String,
    /// How the message is shown.
    pub(super) kind: MessageKind,
    /// Whether an input moved, so the change is rebuilt in place.
    pub(super) rebuild: bool,
}

impl Refusal {
    fn new(text: impl Into<String>, kind: MessageKind, rebuild: bool) -> Self {
        Self {
            text: text.into(),
            kind,
            rebuild,
        }
    }

    /// The stage holds no proposal.
    pub(super) fn nothing_held(optimize_stage: bool) -> Self {
        let text = if optimize_stage {
            "Search for candidates first, then pick one to apply."
        } else {
            "Nothing is ready to apply. Change a setting to work out a new change."
        };
        Self::new(text, MessageKind::Info, false)
    }

    /// No check of the change is held; it is made again.
    pub(super) fn not_checked() -> Self {
        Self::new(
            "This change has not been checked yet. Checking it now.",
            MessageKind::Info,
            true,
        )
    }

    /// The check has not reported yet.
    pub(super) fn still_checking() -> Self {
        Self::new(
            "Still checking this change -- try again in a moment.",
            MessageKind::Info,
            false,
        )
    }

    /// The check found the change not valid; `headline` is its verdict line.
    pub(super) fn blocked(headline: &str) -> Self {
        Self::new(
            format!("{headline} Change a setting, or look at the comparison to see what is wrong."),
            MessageKind::Error,
            false,
        )
    }

    /// The picked target cannot be used; `message` is the resolver's own sentence.
    pub(super) fn unusable_target(message: String) -> Self {
        Self::new(message, MessageKind::Error, false)
    }

    /// Another target than the one the check was made for.
    pub(super) fn target_drifted() -> Self {
        Self::new(DRIFT_SENTENCE, MessageKind::Error, true)
    }

    /// Another design than the one the check was made for.
    pub(super) fn other_design() -> Self {
        Self::new(
            "The design is not the one this change was checked against. Checking it again.",
            MessageKind::Error,
            true,
        )
    }

    /// The check's edit cannot be used.
    pub(super) fn cannot_be_used(reason: &str) -> Self {
        Self::new(
            format!("The change could not be applied: {reason}"),
            MessageKind::Error,
            false,
        )
    }

    /// The design refused the edit, a tier relation that cannot be satisfied for one.
    pub(super) fn edit_refused(error: &EditError) -> Self {
        Self::cannot_be_used(&error.to_string())
    }
}

impl From<ApplyRefusal> for Refusal {
    fn from(refusal: ApplyRefusal) -> Self {
        match refusal {
            ApplyRefusal::TargetDrifted => Self::target_drifted(),
            ApplyRefusal::DesignDiffers => Self::other_design(),
        }
    }
}

/// What a finished check was made for, held by the check slot.
#[derive(Default)]
pub(super) struct HeldInputs {
    /// The target material the request was made for.
    pub(super) target: Option<CheckedTarget>,
    /// The exact source design the check ran against. The generation alone does not say that
    /// the design is the same one.
    pub(super) source: Option<Arc<Design>>,
}

/// Why Apply must not commit a checked change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ApplyRefusal {
    /// Another target than the one the check was made for.
    TargetDrifted,
    /// A design that differs from the one the check ran against.
    DesignDiffers,
}

/// The reason Apply must refuse, or `None` when the live target and design are the ones the
/// check was made for. An input the slot does not hold (no check installed) refuses nothing:
/// the validity gate answers for that case.
pub(super) fn apply_refusal(
    held: &HeldInputs,
    live_target: &CheckedTarget,
    live_design: &Design,
) -> Option<ApplyRefusal> {
    if held
        .target
        .as_ref()
        .is_some_and(|checked| checked.drifted_from(live_target))
    {
        return Some(ApplyRefusal::TargetDrifted);
    }
    if held
        .source
        .as_ref()
        .is_some_and(|source| source.as_ref() != live_design)
    {
        return Some(ApplyRefusal::DesignDiffers);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{EditRefusal, MaterialSelection};

    fn target(name: Option<&str>) -> CheckedTarget {
        let selection = MaterialSelection {
            name: name.map(str::to_owned),
            ..MaterialSelection::default()
        };
        CheckedTarget::of(&selection, &[])
    }

    fn design() -> Design {
        Design::fresh(
            pleochroma_cut_core::PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
            96,
            8,
            1.54,
        )
    }

    fn held(design: &Design) -> HeldInputs {
        HeldInputs {
            target: Some(target(Some("Quartz"))),
            source: Some(Arc::new(design.clone())),
        }
    }

    /// The inputs the check was made for are accepted.
    #[test]
    fn the_inputs_the_check_was_made_for_are_not_refused() {
        let design = design();
        assert_eq!(
            apply_refusal(&held(&design), &target(Some("Quartz")), &design),
            None
        );
    }

    /// Another target is refused, even on an equal design.
    #[test]
    fn a_target_picked_after_the_check_is_refused() {
        let design = design();
        assert_eq!(
            apply_refusal(&held(&design), &target(Some("Sapphire")), &design),
            Some(ApplyRefusal::TargetDrifted)
        );
    }

    /// A design that differs from the checked source is refused though
    /// the generation is the same: the generation alone proves nothing.
    #[test]
    fn a_design_that_differs_from_the_checked_source_is_refused() {
        let design = design();
        let mut live = design.clone();
        live.meta.refractive_index += 0.01;
        assert_eq!(
            apply_refusal(&held(&design), &target(Some("Quartz")), &live),
            Some(ApplyRefusal::DesignDiffers)
        );
    }

    #[test]
    fn apply_names_only_what_is_on_the_screen() {
        let reworded = [
            Refusal::nothing_held(true),
            Refusal::nothing_held(false),
            Refusal::blocked("Not valid: the girdle is gone."),
            Refusal::not_checked(),
            Refusal::cannot_be_used("it has not been checked."),
        ];
        for refusal in reworded {
            assert!(!refusal.text.contains("Recompute"), "{}", refusal.text);
            assert!(!refusal.text.contains("Compare"), "{}", refusal.text);
        }
    }

    #[test]
    fn each_refusal_says_its_own_reason_and_only_moved_inputs_rebuild() {
        let table = [
            (
                Refusal::nothing_held(true),
                "Search for candidates first, then pick one to apply.",
                MessageKind::Info,
                false,
            ),
            (
                Refusal::nothing_held(false),
                "Nothing is ready to apply. Change a setting to work out a new change.",
                MessageKind::Info,
                false,
            ),
            (
                Refusal::still_checking(),
                "Still checking this change -- try again in a moment.",
                MessageKind::Info,
                false,
            ),
            (
                Refusal::blocked("Not valid: the girdle is gone."),
                "Not valid: the girdle is gone. Change a setting, or look at the comparison to \
                 see what is wrong.",
                MessageKind::Error,
                false,
            ),
            (
                Refusal::not_checked(),
                "This change has not been checked yet. Checking it now.",
                MessageKind::Info,
                true,
            ),
            (
                Refusal::cannot_be_used("it has not been checked."),
                "The change could not be applied: it has not been checked.",
                MessageKind::Error,
                false,
            ),
            (
                Refusal::unusable_target(
                    "The material list has changed. Pick a target material again.".into(),
                ),
                "The material list has changed. Pick a target material again.",
                MessageKind::Error,
                false,
            ),
            (
                Refusal::target_drifted(),
                DRIFT_SENTENCE,
                MessageKind::Error,
                true,
            ),
            (
                Refusal::other_design(),
                "The design is not the one this change was checked against. Checking it again.",
                MessageKind::Error,
                true,
            ),
            (
                Refusal::cannot_be_used("it does not close"),
                "The change could not be applied: it does not close",
                MessageKind::Error,
                false,
            ),
        ];
        for (refusal, text, kind, rebuild) in table {
            assert_eq!(
                (refusal.text.as_str(), refusal.kind, refusal.rebuild),
                (text, kind, rebuild)
            );
        }
        assert_eq!(
            Refusal::from(ApplyRefusal::DesignDiffers),
            Refusal::other_design()
        );
        assert_eq!(
            Refusal::from(ApplyRefusal::TargetDrifted),
            Refusal::target_drifted()
        );
    }

    #[test]
    fn an_apply_refused_by_a_relation_says_the_relations_sentence() {
        let error = EditError::whole_design(3)
            .because(EditRefusal::RelationUnsatisfied)
            .with_detail("P2 follows P1 - 3");
        let reason = error.to_string();
        let refusal = Refusal::edit_refused(&error);
        assert_eq!(
            refusal.text,
            format!("The change could not be applied: {reason}")
        );
        assert!(refusal.text.contains("P2 follows P1 - 3"), "{}", refusal.text);
        assert_eq!(refusal.kind, MessageKind::Error);
        assert!(!refusal.rebuild);
    }

    /// With no check held there is nothing to compare; the validity gate refuses instead.
    #[test]
    fn an_empty_slot_refuses_nothing() {
        let design = design();
        assert_eq!(
            apply_refusal(&HeldInputs::default(), &target(None), &design),
            None
        );
    }
}
