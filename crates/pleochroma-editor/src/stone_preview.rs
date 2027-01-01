//! One preview request and the stone it can show.

use crate::{HistoryDesignId, trials};
use pleochroma_cut_core::explore::PathId;

/// The action that owns a preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewOwner {
    /// A trial selected in the trial list.
    Trial {
        /// The trial's displayed number.
        number: u32,
    },
    /// A candidate from a Design Paths run.
    Path {
        /// The run that owns the path.
        run: u64,
        /// The path identifier within the run.
        path: PathId,
    },
    /// The selected Optimize candidate.
    OptimizeCandidate,
    /// The candidate for an open tier command.
    TierCommand,
}

impl PreviewOwner {
    /// The notice when this owner's design cannot be shown.
    #[must_use]
    pub fn failed_text(&self, reason: &str) -> String {
        match self {
            Self::Trial { number } => trials::preview_failed_text(*number, reason),
            Self::Path { .. } => format!("This path cannot be shown. {reason}"),
            Self::OptimizeCandidate => format!("This candidate cannot be shown. {reason}"),
            Self::TierCommand => format!("This change cannot be shown. {reason}"),
        }
    }
}

/// How far the newest preview request has progressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewStage {
    /// The request is waiting for its own stone.
    Solving,
    /// The request's stone has landed.
    Ready,
}

enum Stone<S> {
    Solving { drawn_before: Option<(u64, S)> },
    Ready(S),
}

struct Held<S> {
    owner: PreviewOwner,
    base: HistoryDesignId,
    stone: Stone<S>,
}

/// Tracks the preview owner, requests in flight and the stone available to draw.
pub struct PreviewSlot<S> {
    ticket: u64,
    held: Option<Held<S>>,
    last_failure: Option<(PreviewOwner, String)>,
}

impl<S> Default for PreviewSlot<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> PreviewSlot<S> {
    /// An empty preview slot.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ticket: 0,
            held: None,
            last_failure: None,
        }
    }

    /// Starts a request under a new ticket, keeping the previous stone until it lands.
    pub fn begin(&mut self, owner: PreviewOwner, base: HistoryDesignId) -> u64 {
        let drawn_before = self.held.take().and_then(|held| match held.stone {
            Stone::Solving { drawn_before } => drawn_before,
            Stone::Ready(stone) => Some((self.ticket, stone)),
        });
        self.ticket = self.ticket.wrapping_add(1);
        self.held = Some(Held {
            owner,
            base,
            stone: Stone::Solving { drawn_before },
        });
        self.ticket
    }

    /// Accepts the newest request's stone once.
    pub fn land(&mut self, ticket: u64, stone: S) -> bool {
        let Some(held) = self.held.as_mut().filter(|held| {
            ticket == self.ticket && matches!(held.stone, Stone::Solving { .. })
        }) else {
            return false;
        };
        held.stone = Stone::Ready(stone);
        self.last_failure = None;
        true
    }

    /// Ends the current request on failure. Repeated failures of the same owner
    /// for the same reason return a notice only once between successful landings.
    pub fn fail(
        &mut self,
        ticket: u64,
        reason: &str,
    ) -> Option<(PreviewOwner, Option<String>)> {
        if ticket != self.ticket {
            return None;
        }
        let owner = self.end_any()?;
        let repeated = self
            .last_failure
            .as_ref()
            .is_some_and(|(previous, why)| previous == &owner && why == reason);
        let text = (!repeated).then(|| owner.failed_text(reason));
        if !repeated {
            self.last_failure = Some((owner.clone(), reason.to_owned()));
        }
        Some((owner, text))
    }

    /// Ends the owner's preview if it still owns the slot.
    pub fn end(&mut self, owner: &PreviewOwner) -> bool {
        if self.held.as_ref().is_some_and(|held| &held.owner == owner) {
            self.held = None;
            true
        } else {
            false
        }
    }

    /// Ends any preview and returns its owner.
    pub fn end_any(&mut self) -> Option<PreviewOwner> {
        self.held.take().map(|held| held.owner)
    }

    /// Ends the preview if the open design has moved from its base.
    pub fn end_if_moved(&mut self, now: &HistoryDesignId) -> Option<PreviewOwner> {
        if self.held.as_ref().is_some_and(|held| &held.base != now) {
            self.end_any()
        } else {
            None
        }
    }

    /// The newest request's owner and stage.
    #[must_use]
    pub fn holder(&self) -> Option<(&PreviewOwner, PreviewStage)> {
        self.held.as_ref().map(|held| {
            let stage = match held.stone {
                Stone::Solving { .. } => PreviewStage::Solving,
                Stone::Ready(_) => PreviewStage::Ready,
            };
            (&held.owner, stage)
        })
    }

    /// The last ticket issued.
    #[must_use]
    pub const fn ticket(&self) -> u64 {
        self.ticket
    }

    /// The stone available to draw and the ticket under which it landed.
    #[must_use]
    pub fn stone(&self) -> Option<(u64, &S)> {
        match &self.held.as_ref()?.stone {
            Stone::Ready(stone) => Some((self.ticket, stone)),
            Stone::Solving { drawn_before } => {
                drawn_before.as_ref().map(|(ticket, stone)| (*ticket, stone))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{one_tier, push_step};

    const FIRST: PreviewOwner = PreviewOwner::Trial { number: 1 };
    const SECOND: PreviewOwner = PreviewOwner::Trial { number: 2 };

    #[test]
    fn the_slot_answers_only_its_newest_request_and_names_its_holder() {
        let base = one_tier().current_design_id();
        let mut slot = PreviewSlot::<&str>::new();
        assert_eq!(slot.holder(), None);
        assert_eq!(slot.stone(), None);
        assert!(!slot.end(&FIRST));
        assert_eq!(slot.end_any(), None);

        let ended = slot.begin(FIRST, base.clone());
        assert!(slot.end(&FIRST));
        assert!(!slot.land(ended, "x"));
        assert_eq!(slot.holder(), None);
        assert_eq!(slot.stone(), None);

        let first = slot.begin(FIRST, base.clone());
        assert_eq!(slot.ticket(), first);
        assert_eq!(slot.holder(), Some((&FIRST, PreviewStage::Solving)));
        assert_eq!(slot.stone(), None);
        assert!(slot.land(first, "s"));
        assert!(!slot.land(first, "x"));
        assert_eq!(slot.holder(), Some((&FIRST, PreviewStage::Ready)));
        assert_eq!(slot.stone(), Some((first, &"s")));

        let second = slot.begin(SECOND, base.clone());
        assert_ne!(first, second);
        assert_eq!(slot.holder(), Some((&SECOND, PreviewStage::Solving)));
        assert_eq!(slot.stone(), Some((first, &"s")));
        assert!(!slot.land(first, "x"));
        assert_eq!(slot.fail(first, "old"), None);
        assert_eq!(slot.holder(), Some((&SECOND, PreviewStage::Solving)));
        assert!(slot.land(second, "u"));
        assert_eq!(slot.holder(), Some((&SECOND, PreviewStage::Ready)));
        assert_eq!(slot.stone(), Some((second, &"u")));

        assert!(!slot.end(&FIRST));
        assert!(slot.end(&SECOND));
        assert!(!slot.land(second, "x"));
        assert_eq!(slot.stone(), None);

        let first = slot.begin(FIRST, base.clone());
        let second = slot.begin(SECOND, base.clone());
        assert!(!slot.land(first, "x"));
        assert!(slot.land(second, "u"));
        assert_eq!(slot.end_any(), Some(SECOND));
        assert_eq!(slot.end_any(), None);
        assert_eq!(slot.stone(), None);

        let first = slot.begin(FIRST, base.clone());
        assert!(slot.land(first, "s"));
        let second = slot.begin(SECOND, base.clone());
        assert_eq!(slot.stone(), Some((first, &"s")));
        let third = slot.begin(FIRST, base);
        assert_eq!(slot.stone(), Some((first, &"s")));
        assert!(!slot.land(second, "x"));
        assert!(slot.fail(third, "no meet").is_some());
        assert_eq!(slot.holder(), None);
        assert_eq!(slot.stone(), None);
    }

    #[test]
    fn a_failed_preview_ends_and_reports_each_owner_and_reason_once_until_success() {
        let base = one_tier().current_design_id();
        let mut slot = PreviewSlot::<&str>::new();
        let ticket = slot.begin(FIRST, base.clone());
        assert_eq!(
            slot.fail(ticket, "no meet"),
            Some((FIRST, Some("Trial 1 cannot be shown. no meet".into())))
        );
        assert_eq!(slot.fail(ticket, "no meet"), None);
        assert_eq!(slot.holder(), None);

        let ticket = slot.begin(FIRST, base.clone());
        assert_eq!(slot.fail(ticket, "no meet"), Some((FIRST, None)));
        let ticket = slot.begin(FIRST, base.clone());
        assert!(matches!(slot.fail(ticket, "other"), Some((FIRST, Some(_)))));
        let ticket = slot.begin(SECOND, base.clone());
        assert!(matches!(slot.fail(ticket, "other"), Some((SECOND, Some(_)))));
        let ticket = slot.begin(SECOND, base.clone());
        assert!(slot.land(ticket, "u"));
        assert!(matches!(slot.fail(ticket, "other"), Some((SECOND, Some(_)))));
        assert_eq!(slot.holder(), None);
        assert_eq!(slot.stone(), None);

        let ticket = slot.begin(SECOND, base);
        assert!(slot.land(ticket, "u"));
        let other = slot.begin(SECOND, one_tier().current_design_id());
        assert!(matches!(slot.fail(other, "other"), Some((SECOND, Some(_)))));
        assert_eq!(slot.stone(), None);
    }

    #[test]
    fn a_second_candidate_that_fails_does_not_leave_the_first_on_the_stone() {
        let base = one_tier().current_design_id();
        let mut slot = PreviewSlot::<&str>::new();
        let a = slot.begin(PreviewOwner::OptimizeCandidate, base.clone());
        assert!(slot.land(a, "A"));
        let b = slot.begin(PreviewOwner::OptimizeCandidate, base);
        assert_eq!(slot.stone(), Some((a, &"A")));
        assert_eq!(
            slot.fail(b, "The solve was stopped."),
            Some((
                PreviewOwner::OptimizeCandidate,
                Some("This candidate cannot be shown. The solve was stopped.".into())
            ))
        );
        assert_eq!(slot.holder(), None);
        assert_eq!(slot.stone(), None);
        assert!(!slot.land(a, "A"));
        assert_eq!(slot.holder(), None);
        assert_eq!(slot.stone(), None);
    }

    #[test]
    fn a_preview_ends_when_the_open_design_differs() {
        let mut session = one_tier();
        let base = session.current_design_id();
        let mut slot = PreviewSlot::<&str>::new();
        let ticket = slot.begin(FIRST, base.clone());
        assert!(slot.land(ticket, "s"));
        assert_eq!(slot.end_if_moved(&base), None);
        push_step(&mut session);
        session.undo().unwrap().unwrap();
        assert_eq!(slot.end_if_moved(&session.current_design_id()), None);
        assert_eq!(slot.stone(), Some((ticket, &"s")));
        push_step(&mut session);
        assert_eq!(slot.end_if_moved(&session.current_design_id()), Some(FIRST));
        assert_eq!(slot.stone(), None);
    }

    #[test]
    fn each_owner_names_its_failure() {
        let path = PreviewOwner::Path { run: 6, path: PathId(2) };
        let other_path = PreviewOwner::Path { run: 6, path: PathId(3) };
        assert_eq!(PreviewOwner::Trial { number: 3 }.failed_text("r"), "Trial 3 cannot be shown. r");
        assert_eq!(path.failed_text("r"), "This path cannot be shown. r");
        assert_eq!(PreviewOwner::OptimizeCandidate.failed_text("r"), "This candidate cannot be shown. r");
        assert_eq!(PreviewOwner::TierCommand.failed_text("r"), "This change cannot be shown. r");

        let base = one_tier().current_design_id();
        let mut slot = PreviewSlot::<&str>::new();
        let first = slot.begin(path, base.clone());
        assert!(slot.fail(first, "r").is_some_and(|(_, text)| text.is_some()));
        let second = slot.begin(other_path, base);
        assert!(slot.fail(second, "r").is_some_and(|(_, text)| text.is_some()));
    }
}
