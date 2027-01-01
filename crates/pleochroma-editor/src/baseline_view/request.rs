//! Whether a "Set as Baseline" that had to wait for a solve may still set it.
//!
//! A front end that solves on another thread notes a [`SetRequest`] when the cutter asks and
//! compares it with the one it would note when the solve answers ([`SetRequest::fate`]).

/// What the Baseline says when the design was edited before the solve it waited for ended.
pub const SET_BASELINE_EDITED: &str =
    "The design changed before its solve finished, so no Baseline was set.";

/// What "Set as Baseline" was asked over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetRequest {
    /// The design epoch: another one is another design.
    pub design_epoch: u64,
    /// The design's edit generation.
    pub generation: Option<u64>,
    /// The epoch of the Baseline held, which every new Baseline and every release moves.
    pub baseline_epoch: u64,
    /// Counts the presses of "Set as Baseline": a newer one replaces the older.
    pub intent: u64,
}

/// What becomes of a request once its solve has answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetFate {
    /// Nothing moved: set the Baseline.
    Install,
    /// The same design was edited meanwhile: set nothing and say so.
    DesignEdited,
    /// Another design opened, another Baseline was set or the cutter asked again: set nothing
    /// and say nothing.
    Superseded,
}

impl SetRequest {
    /// The fate of this request when the state reads `now`.
    #[must_use]
    pub fn fate(self, now: Self) -> SetFate {
        if self.design_epoch != now.design_epoch
            || self.baseline_epoch != now.baseline_epoch
            || self.intent != now.intent
        {
            SetFate::Superseded
        } else if self.generation != now.generation {
            SetFate::DesignEdited
        } else {
            SetFate::Install
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each thing that may move while the solve runs ends the
    /// request. Fails when one of them is not looked at.
    #[test]
    fn only_an_untouched_request_sets_the_baseline() {
        let asked = SetRequest {
            design_epoch: 2,
            generation: Some(7),
            baseline_epoch: 3,
            intent: 1,
        };
        assert_eq!(asked.fate(asked), SetFate::Install);
        let replaced = SetRequest {
            design_epoch: 3,
            generation: Some(8),
            ..asked
        };
        assert_eq!(asked.fate(replaced), SetFate::Superseded);
        let newer_baseline = SetRequest {
            baseline_epoch: 4,
            ..asked
        };
        assert_eq!(asked.fate(newer_baseline), SetFate::Superseded);
        let asked_again = SetRequest { intent: 2, ..asked };
        assert_eq!(asked.fate(asked_again), SetFate::Superseded);
        let edited = SetRequest {
            generation: Some(8),
            ..asked
        };
        assert_eq!(asked.fate(edited), SetFate::DesignEdited);
    }
}
