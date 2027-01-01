//! What a scenario must see of an action that is one undo step.

/// Whether the value shows, and whether there is a step to undo.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// Whether the value that the action sets is there.
    pub shown: bool,
    /// Whether there is a step to undo.
    pub can_undo: bool,
}

/// What was seen around one action that must be one undo step.
#[derive(Clone, Copy, Debug)]
pub struct UndoStep {
    /// Whether the value showed before the action.
    pub shown_before: bool,
    /// What was seen after the action.
    pub after: Seen,
    /// What was seen after one Undo.
    pub undone: Seen,
}

impl UndoStep {
    /// The first thing that keeps the action `name` from being one undo step.
    #[must_use]
    pub fn problem(&self, name: &str) -> Option<String> {
        let why = if self.shown_before {
            "the value was there before the action, the check proves nothing"
        } else if !self.after.shown {
            "the action changed nothing"
        } else if !self.after.can_undo {
            "the action left nothing to undo"
        } else if self.undone.shown {
            "one Undo did not take it back"
        } else if self.undone.can_undo {
            "one Undo was not enough"
        } else {
            return None;
        };
        Some(format!("{name}: {why}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{Seen, UndoStep};

    const fn seen(shown: bool, can_undo: bool) -> Seen {
        Seen { shown, can_undo }
    }

    const fn step(shown_before: bool, after: Seen, undone: Seen) -> UndoStep {
        UndoStep {
            shown_before,
            after,
            undone,
        }
    }

    #[test]
    fn an_action_is_one_undo_step_or_the_reason_is_named() {
        const UNCHANGED: &str = "scale_mode_changed: the action changed nothing";
        let done = seen(true, true);
        let back = seen(false, false);
        let cases = [
            (step(false, done, back), None),
            (
                step(true, done, back),
                Some(
                    "scale_mode_changed: the value was there before the action, the check proves \
                     nothing",
                ),
            ),
            (step(false, seen(false, true), back), Some(UNCHANGED)),
            (
                step(false, seen(true, false), back),
                Some("scale_mode_changed: the action left nothing to undo"),
            ),
            (
                step(false, done, seen(true, false)),
                Some("scale_mode_changed: one Undo did not take it back"),
            ),
            (
                step(false, done, seen(false, true)),
                Some("scale_mode_changed: one Undo was not enough"),
            ),
            (step(false, back, back), Some(UNCHANGED)),
        ];
        for (case, wanted) in cases {
            assert_eq!(
                case.problem("scale_mode_changed").as_deref(),
                wanted,
                "{case:?}"
            );
        }
    }
}
