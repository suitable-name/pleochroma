//! The footer line of the edit dialog, state by state.

use super::{
    footer::{EditKind, FooterFacts, footer_text},
    tests_save::facts,
};
use pleochroma_render_jobs::{edit::EditRefusal, state::JobState};

const RESETS: EditKind = EditKind {
    edited: true,
    only_label: false,
    resets: true,
};
const LABEL: EditKind = EditKind {
    edited: true,
    only_label: true,
    resets: false,
};
const OTHER: EditKind = EditKind {
    edited: true,
    only_label: false,
    resets: false,
};
const PAUSED_STILL: &str = "Paused job: Save changes it in place. A still picture renders from the start when you resume it.";
const IN_PLACE: &str = "Waiting job: Save changes it in place.";
const STATES: [JobState; 6] = [
    JobState::Queued,
    JobState::Running,
    JobState::Paused,
    JobState::Failed,
    JobState::Done,
    JobState::Cancelled,
];

fn video(state: JobState, frames_done: u32) -> FooterFacts {
    FooterFacts {
        is_video: true,
        frames_done,
        ..facts(state)
    }
}

/// `base` with the edit `edit` of the size.
fn with(base: FooterFacts, edit: EditKind) -> FooterFacts {
    FooterFacts {
        edit,
        field: Some("size"),
        ..base
    }
}

fn unedited_rows() -> Vec<(FooterFacts, &'static str)> {
    vec![
        (facts(JobState::Queued), IN_PLACE),
        (
            video(JobState::Queued, 36),
            "Waiting video: Save keeps its 36 finished frames unless the picture changes.",
        ),
        (video(JobState::Queued, 0), IN_PLACE),
        (facts(JobState::Running), EditRefusal::RUNNING_SENTENCE),
        (facts(JobState::Paused), PAUSED_STILL),
        (
            video(JobState::Paused, 36),
            "Paused job: Save keeps its finished frames unless the picture changes.",
        ),
        (
            facts(JobState::Failed),
            "Failed job: a new compute, transfer or HDR map puts it back in the queue.",
        ),
        (
            facts(JobState::Done),
            "Done job: a new label or name keeps it done; other changes render it again.",
        ),
        (
            facts(JobState::Cancelled),
            "Cancelled job: a new label or name keeps it cancelled; other changes can put it back in the queue.",
        ),
    ]
}

fn reset_rows() -> Vec<(FooterFacts, &'static str)> {
    vec![
        (
            with(video(JobState::Queued, 36), RESETS),
            "Waiting job: the size changed, so it renders from the start.",
        ),
        (with(facts(JobState::Queued), RESETS), IN_PLACE),
        (
            with(video(JobState::Paused, 36), RESETS),
            "Paused job: the size changed, so it renders from the start.",
        ),
        (
            with(facts(JobState::Failed), RESETS),
            "Failed job: Save puts it back in the queue. The size changed, so it renders from the start.",
        ),
        (
            with(facts(JobState::Done), RESETS),
            "Done job: Save puts it back in the queue and renders it again. The old file stays on disk.",
        ),
        (
            with(video(JobState::Done, 36), RESETS),
            "Done job: Save puts it back in the queue and renders it again. The old video stays on disk, PNG frames kept with it are deleted.",
        ),
        (
            with(facts(JobState::Cancelled), RESETS),
            "Cancelled job: Save puts it back in the queue and renders it from the start.",
        ),
    ]
}

fn kept_rows() -> Vec<(FooterFacts, &'static str)> {
    vec![
        (
            with(video(JobState::Queued, 36), LABEL),
            "Waiting video: Save keeps its 36 finished frames unless the picture changes.",
        ),
        (
            with(video(JobState::Paused, 36), LABEL),
            "Paused job: Save keeps its finished frames.",
        ),
        (
            with(facts(JobState::Failed), LABEL),
            "Failed job: a new label or name keeps it failed.",
        ),
        (
            with(facts(JobState::Done), LABEL),
            "Done job: a new label or name keeps it done.",
        ),
        (
            with(facts(JobState::Cancelled), LABEL),
            "Cancelled job: a new label or name keeps it cancelled.",
        ),
        (
            with(facts(JobState::Failed), OTHER),
            "Failed job: Save puts it back in the queue.",
        ),
        (
            with(facts(JobState::Done), OTHER),
            "Done job: Save asks whether to render it again.",
        ),
        (
            with(facts(JobState::Cancelled), OTHER),
            "Cancelled job: Save asks whether to render it again.",
        ),
        (
            with(facts(JobState::Running), OTHER),
            EditRefusal::RUNNING_SENTENCE,
        ),
        (with(facts(JobState::Paused), RESETS), PAUSED_STILL),
    ]
}

#[test]
fn every_state_has_its_own_true_sentence() {
    for (shown, expected) in unedited_rows()
        .into_iter()
        .chain(reset_rows())
        .chain(kept_rows())
    {
        assert_eq!(footer_text(&shown), expected, "{shown:?}");
    }
    for state in STATES {
        let measuring = FooterFacts {
            measuring: true,
            ..facts(state)
        };
        assert_eq!(
            footer_text(&measuring),
            "Measuring the tilt curves of this job's stone...",
            "{state:?}"
        );
    }
}
