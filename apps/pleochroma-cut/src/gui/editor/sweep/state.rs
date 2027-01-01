//! What the desktop keeps for the Angle Sweep dialog's two modes: the shared dialog state
//! (`pleochroma_editor::sweep`) with the job of a running sweep.
//!
//! The rows, the selection, the lines and what "Use" offers are the editor crate's, which the
//! browser uses too.

use std::ops::{Deref, DerefMut};

use crate::gui::{background::PolledJob, long_jobs::JobTicket};
use pleochroma_editor::sweep::{
    Sweep2dOutcome, SweepDialog, SweepOutcome, TwoTierDialog,
};

/// The One Tier mode's state.
pub(super) struct OneTier {
    /// The shared dialog state.
    view: SweepDialog,
    /// The sweep that is running, if one is.
    pub run: Option<PolledJob<SweepOutcome>>,
    /// The job of that sweep in the window's list of long jobs.
    pub ticket: Option<JobTicket>,
}

impl OneTier {
    pub(super) fn new() -> Self {
        Self {
            view: SweepDialog::new(),
            run: None,
            ticket: None,
        }
    }
}

impl Deref for OneTier {
    type Target = SweepDialog;

    fn deref(&self) -> &SweepDialog {
        &self.view
    }
}

impl DerefMut for OneTier {
    fn deref_mut(&mut self) -> &mut SweepDialog {
        &mut self.view
    }
}

/// The Two Tiers mode's state.
pub(super) struct TwoTier {
    /// The shared dialog state.
    view: TwoTierDialog,
    /// The sweep that is running, if one is.
    pub run: Option<PolledJob<Sweep2dOutcome>>,
    /// The job of that sweep in the window's list of long jobs.
    pub ticket: Option<JobTicket>,
    /// Whether Two Tiers is the mode the form was last switched to.
    pub shown: bool,
}

impl TwoTier {
    pub(super) const fn new() -> Self {
        Self {
            view: TwoTierDialog::new(),
            run: None,
            ticket: None,
            shown: false,
        }
    }

    /// Everything a new dialog session starts without; dropping the run handle stops its sweep.
    pub(super) fn reset(&mut self) {
        *self = Self::new();
    }
}

impl Deref for TwoTier {
    type Target = TwoTierDialog;

    fn deref(&self) -> &TwoTierDialog {
        &self.view
    }
}

impl DerefMut for TwoTier {
    fn deref_mut(&mut self) -> &mut TwoTierDialog {
        &mut self.view
    }
}

/// Whether the two tiers at the swept positions still carry the names the Two Tiers sweep ran
/// for.
pub(super) fn is_swept_pair(swept: Option<(&str, &str)>, now: (&str, &str)) -> bool {
    swept == Some(now)
}

/// Whether the tier at the swept position is still the tier the sweep varied, by the tier's
/// own name: the design's identity says it did not change, this says the tier behind the
/// shown rows is the one `Use` is about to edit.
pub(super) fn is_swept_tier(swept_name: Option<&str>, name_now: &str) -> bool {
    swept_name == Some(name_now)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Two Tiers pair is the pair of names the sweep ran for, both of them, in that order.
    #[test]
    fn the_swept_pair_is_both_names_in_order() {
        let swept = Some(("Crown Main", "Pavilion Main"));
        assert!(is_swept_pair(swept, ("Crown Main", "Pavilion Main")));
        assert!(
            !is_swept_pair(swept, ("Crown Main", "Pavilion Girdle")),
            "the down tier changed"
        );
        assert!(
            !is_swept_pair(swept, ("Pavilion Main", "Crown Main")),
            "reordered"
        );
        assert!(
            !is_swept_pair(None, ("Crown Main", "Pavilion Main")),
            "no cells"
        );
    }

    /// Use edits only the tier the rows were swept for: the tier at the swept position must
    /// still carry the swept name.
    #[test]
    fn use_edits_only_the_tier_the_rows_were_swept_for() {
        assert!(is_swept_tier(Some("Pavilion Main"), "Pavilion Main"));
        assert!(
            !is_swept_tier(Some("Pavilion Main"), "Crown Main"),
            "another tier moved in"
        );
        assert!(!is_swept_tier(None, "Pavilion Main"), "no rows");
    }
}
