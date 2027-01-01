//! Where a library action of the Variants view started, and whether its answer may still apply.
//!
//! Saving, renaming, deleting, opening and comparing variants answer later. The design may have
//! been edited or replaced by then. Both apps judge the answer here: it may change the form, the
//! branch or the design only when it is [`Standing::Same`].

use super::texts;
use crate::EditorSession;

/// Where a design's history stands: the step and that step's revision (`None` at the oldest
/// design).
///
/// An edit, an undo or a jump changes it.
pub type EditStamp = (usize, Option<u64>);

/// The [`EditStamp`] of `session`.
#[must_use]
pub fn edit_stamp(session: &EditorSession) -> EditStamp {
    let position = session.history_position();
    let revision = position.checked_sub(1).and_then(|index| {
        session
            .history_entries()
            .get(index)
            .map(|entry| entry.revision)
    });
    (position, revision)
}

/// The open design at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenDesign {
    /// Its id in the library; `None` when no design is open.
    pub uuid: Option<String>,
    /// Its design epoch: another one means the design was opened again.
    pub epoch: u64,
    /// Its history step.
    pub stamp: EditStamp,
}

/// Where a library action was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The number of the Variants page at the click; a page that started over has another.
    pub ticket: u64,
    /// The open design at the click.
    pub design: OpenDesign,
}

/// How the window stands when an answer comes back, compared with its [`Origin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The page started over: the answer belongs to nothing on screen.
    PageGone,
    /// Another design (or the same file opened again) is open, the page not yet started over.
    OtherDesign,
    /// The same design, edited, undone or redone since the click.
    Edited,
    /// The design and history step of the click.
    Same,
}

impl Origin {
    /// How the page numbered `page_ticket` and the open design `now` stand to this origin.
    /// `now` is `None` while the editor state is in use; that counts as edited.
    #[must_use]
    pub fn standing(&self, page_ticket: u64, now: Option<&OpenDesign>) -> Standing {
        if page_ticket != self.ticket {
            return Standing::PageGone;
        }
        match now {
            None => Standing::Edited,
            Some(open) if open.uuid != self.design.uuid || open.epoch != self.design.epoch => {
                Standing::OtherDesign
            }
            Some(open) if open.stamp != self.design.stamp => Standing::Edited,
            Some(_) => Standing::Same,
        }
    }

    /// Why a variant asked for at this origin may not replace the open design any more.
    #[must_use]
    pub fn open_refusal(
        &self,
        page_ticket: u64,
        now: Option<&OpenDesign>,
    ) -> Option<&'static str> {
        match self.standing(page_ticket, now) {
            Standing::Same => None,
            Standing::Edited if now.is_some() => Some(texts::OPEN_DESIGN_EDITED_TEXT),
            Standing::Edited => Some(texts::EDITOR_BUSY_TEXT),
            Standing::OtherDesign | Standing::PageGone => Some(texts::OPEN_DESIGN_CHANGED_TEXT),
        }
    }
}

/// Whether a comparison is out of date: another design is open, or one of its sides is the
/// "Current Design" and that was edited since. Two saved variants do not change with the open
/// design's history.
#[must_use]
pub const fn comparison_is_stale(standing: Standing, shows_current: bool) -> bool {
    matches!(standing, Standing::OtherDesign)
        || (matches!(standing, Standing::Edited) && shows_current)
}

/// Whether the branch memory forgets a variant once its delete answered.
///
/// Whenever the library really deleted it and the page is still shown: an edit since the
/// click does not bring the variant back, and a later save naming it as parent is refused.
#[must_use]
pub const fn delete_forgets_branch(standing: Standing, deleted: bool) -> bool {
    deleted && !matches!(standing, Standing::PageGone)
}

#[cfg(test)]
mod tests {
    use super::{OpenDesign, Origin, Standing, comparison_is_stale, delete_forgets_branch};

    const UUID_A: &str = "6f1c2b7e-0a1d-4c8e-9b21-3d5e7f9a1c4b";
    const UUID_B: &str = "0f9e8d7c-6b5a-4938-8271-605f4e3d2c1b";

    fn open(uuid: &str, epoch: u64, stamp: (usize, Option<u64>)) -> OpenDesign {
        OpenDesign {
            uuid: Some(uuid.to_owned()),
            epoch,
            stamp,
        }
    }

    /// How a late answer stands. The design and history step of the click
    /// are `Same` (the answer applies); an edit, an undo to an older step or an unreadable
    /// editor is `Edited`, another design or the same file opened again is `OtherDesign`, a
    /// page that started over is `PageGone`. Fails if a continuation's judgement checks only
    /// the page's number (every case but the last would read `Same`).
    #[test]
    fn a_late_answer_is_judged_by_page_design_and_history_step() {
        let origin = Origin {
            ticket: 3,
            design: open(UUID_A, 4, (2, Some(7))),
        };
        let judge = |ticket: u64, now: &OpenDesign| origin.standing(ticket, Some(now));
        assert_eq!(judge(3, &open(UUID_A, 4, (2, Some(7)))), Standing::Same);
        assert_eq!(judge(3, &open(UUID_A, 4, (3, Some(8)))), Standing::Edited);
        assert_eq!(judge(3, &open(UUID_A, 4, (1, Some(6)))), Standing::Edited);
        // The same step number holding another edit (undo, then a different edit).
        assert_eq!(judge(3, &open(UUID_A, 4, (2, Some(9)))), Standing::Edited);
        assert_eq!(origin.standing(3, None), Standing::Edited);
        assert_eq!(
            judge(3, &open(UUID_B, 4, (2, Some(7)))),
            Standing::OtherDesign
        );
        assert_eq!(
            judge(3, &open(UUID_A, 5, (2, Some(7)))),
            Standing::OtherDesign
        );
        assert_eq!(judge(4, &open(UUID_A, 4, (2, Some(7)))), Standing::PageGone);
    }

    #[test]
    fn a_late_open_says_whether_the_design_was_edited_or_replaced() {
        let origin = Origin {
            ticket: 3,
            design: open(UUID_A, 4, (2, Some(7))),
        };
        let judge = |ticket: u64, now: &OpenDesign| origin.open_refusal(ticket, Some(now));
        let same = open(UUID_A, 4, (2, Some(7)));
        let changed = Some("The design changed while the variant was loading. Open the variant again.");
        assert_eq!(judge(3, &same), None);
        assert_eq!(
            judge(3, &open(UUID_A, 4, (3, Some(8)))),
            Some("The design was edited while the variant was loading. Open the variant again.")
        );
        assert_eq!(
            origin.open_refusal(3, None),
            Some("The editor is busy. Try again in a moment.")
        );
        assert_eq!(judge(3, &open(UUID_B, 4, (2, Some(7)))), changed);
        assert_eq!(judge(3, &open(UUID_A, 5, (2, Some(7)))), changed);
        assert_eq!(judge(4, &same), changed);
    }

    /// A delete that answers after an edit still forgets the branch (the
    /// variant is gone; saving with it as parent is refused). A failed delete and a page that
    /// started over keep it. Fails if only an unchanged design forgets.
    #[test]
    fn a_delete_that_answers_after_an_edit_still_forgets_the_branch() {
        for standing in [Standing::Same, Standing::Edited, Standing::OtherDesign] {
            assert!(delete_forgets_branch(standing, true));
            assert!(!delete_forgets_branch(standing, false));
        }
        assert!(!delete_forgets_branch(Standing::PageGone, true));
    }

    /// A late comparison is dropped after a switch, and after an edit when
    /// one side is the current design; a comparison of two saved variants survives an edit,
    /// and a current one opens. Fails if the edit or the switch is not looked at.
    #[test]
    fn a_late_comparison_of_an_edited_current_design_is_stale() {
        for shows_current in [false, true] {
            assert!(!comparison_is_stale(Standing::Same, shows_current));
            assert!(comparison_is_stale(Standing::OtherDesign, shows_current));
        }
        assert!(comparison_is_stale(Standing::Edited, true));
        assert!(!comparison_is_stale(Standing::Edited, false));
    }
}
