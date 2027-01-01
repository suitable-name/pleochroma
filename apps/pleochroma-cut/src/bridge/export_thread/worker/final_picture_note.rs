//! What a transferred picture's export says: lost light, once, whether the viewer's own share
//! or the server's samples lost it, and why the viewer's own share was not rendered.

use crate::bridge::export_thread::remote;

/// Whether a transferred picture lost light: in the viewer's own share (`share_lost`) or in the
/// server's samples.
pub(super) const fn picture_lost_light(
    share_lost: bool,
    outcome: &remote::FinalPictureOutcome,
) -> bool {
    share_lost
        || matches!(
            outcome,
            remote::FinalPictureOutcome::Completed {
                lost_light: true,
                ..
            }
        )
}

/// What the cutter reads when this computer's share failed; nothing when the export was
/// cancelled.
pub(super) fn share_failure_note(
    failure: Option<&str>,
    outcome: &remote::FinalPictureOutcome,
) -> Option<String> {
    if matches!(outcome, remote::FinalPictureOutcome::Cancelled) {
        return None;
    }
    failure.map(|reason| {
        format!(
            "This computer's share was not rendered: {}.",
            reason.trim_end_matches('.')
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The note has exactly one full stop, and there is none without a failure or after a cancel.
    #[test]
    fn only_a_failed_share_is_told_and_never_after_a_cancel() {
        let done = remote::FinalPictureOutcome::Completed {
            rgba: Vec::new(),
            reclaimed_samples: 8,
            lost_light: false,
        };
        let told = |reason: &str| Some(format!("This computer's share was not rendered: {reason}."));
        assert_eq!(
            share_failure_note(Some("The render's camera is not valid: x"), &done),
            told("The render's camera is not valid: x")
        );
        assert_eq!(
            share_failure_note(
                Some("The export stopped: the CPU declined the scene (y)."),
                &done
            ),
            told("The export stopped: the CPU declined the scene (y)")
        );
        assert_eq!(share_failure_note(None, &done), None);
        assert_eq!(
            share_failure_note(Some("x"), &remote::FinalPictureOutcome::Cancelled),
            None
        );
        assert_eq!(
            share_failure_note(
                Some("x"),
                &remote::FinalPictureOutcome::Failed("z".to_owned())
            ),
            told("x")
        );
    }

    /// Fails when a transferred picture's loss is not said, whether the viewer's own share or
    /// the server's samples lost it.
    #[test]
    fn a_server_loss_and_a_local_one_are_said_once() {
        let outcome = |lost_light| remote::FinalPictureOutcome::Completed {
            rgba: Vec::new(),
            reclaimed_samples: 0,
            lost_light,
        };
        let cancelled = || remote::FinalPictureOutcome::Cancelled;
        for (share_lost, outcome, expected) in [
            (false, outcome(false), false),
            (false, outcome(true), true),
            (true, outcome(false), true),
            (true, outcome(true), true),
            (true, cancelled(), true),
            (false, cancelled(), false),
        ] {
            assert_eq!(picture_lost_light(share_lost, &outcome), expected);
        }
    }
}
