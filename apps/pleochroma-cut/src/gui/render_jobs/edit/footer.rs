//! The footer line of the edit dialog: one sentence that says what Save will do, with real counts.

use super::seed::Controls;
use crate::gui::tilt::video_export::params;
use pleochroma_render_jobs::{edit::EditRefusal, state::JobState};

/// The sentence of a paused still picture, edited or not.
const PAUSED_STILL: &str = "Paused job: Save changes it in place. A still picture renders from the start when you resume it.";

/// How far the edit in progress goes.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct EditKind {
    /// Whether anything was edited yet.
    pub(super) edited: bool,
    /// The edit holds only a label or an output name.
    pub(super) only_label: bool,
    /// The edit resets the progress (the picture changes, or a video's frame folder moves).
    pub(super) resets: bool,
}

/// Which of a video's sweep and axes changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Motion {
    /// Neither.
    #[default]
    Kept,
    /// The sweep.
    Sweep,
    /// The axes.
    Axes,
    /// The sweep and the axes.
    Both,
}

impl Motion {
    /// The change that `sweep` and `axes` changing or not amounts to.
    pub(super) const fn of(sweep: bool, axes: bool) -> Self {
        match (sweep, axes) {
            (false, false) => Self::Kept,
            (true, false) => Self::Sweep,
            (false, true) => Self::Axes,
            (true, true) => Self::Both,
        }
    }
}

/// What changed in a tilt video.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct VideoChanges {
    /// A video's samples moved.
    pub(super) samples_moved: bool,
    /// Which of a video's sweep and axes changed.
    pub(super) motion: Motion,
    /// A video's output folder or name changed.
    pub(super) folder_changed: bool,
}

/// What the footer needs to know about the edit in progress.
#[derive(Debug, Clone, Copy)]
pub(super) struct FooterFacts {
    /// The state the job had when the dialog opened.
    pub(super) state: JobState,
    /// A tilt video.
    pub(super) is_video: bool,
    /// The finished frames the row had when the dialog opened.
    pub(super) frames_done: u32,
    /// What kind of edit is in progress.
    pub(super) edit: EditKind,
    /// The first changed field that changes the picture, if any.
    pub(super) field: Option<&'static str>,
    /// What changed in a video.
    pub(super) video: VideoChanges,
    /// The tilt curves are being measured.
    pub(super) measuring: bool,
    /// The frames the video will have after the edit.
    pub(super) total_frames: u32,
}

/// The name of the first control that changes the picture, in the order of the dialog.
#[must_use]
pub(super) fn first_picture_field(
    seeded: &Controls,
    now: &Controls,
    material_changed: bool,
    is_video: bool,
) -> Option<&'static str> {
    let size_changed = (now.size_preset, now.custom_width, now.custom_height)
        != (
            seeded.size_preset,
            seeded.custom_width,
            seeded.custom_height,
        );
    let sweep_changed = (now.start_deg, now.end_deg) != (seeded.start_deg, seeded.end_deg)
        || !params::same_step(&now.step_text, &seeded.step_text);
    // A video's frames are in a folder named after it: another folder or name moves them.
    let folder_changed = is_video
        && (now.output_folder != seeded.output_folder || now.video_name != seeded.video_name);
    [
        (size_changed, "size"),
        (
            now.sample_exponent != seeded.sample_exponent
                || now.picked.samples != seeded.picked.samples,
            "samples",
        ),
        (
            now.bounce_index != seeded.bounce_index || now.picked.bounces != seeded.picked.bounces,
            "bounces",
        ),
        (
            now.color_space_index != seeded.color_space_index,
            "color space",
        ),
        (material_changed, "material"),
        (now.ray_taps_index != seeded.ray_taps_index, "taps"),
        (now.ray_fire != seeded.ray_fire, "fire"),
        (sweep_changed, "sweep"),
        (now.axes != seeded.axes, "axes"),
        (now.overlay != seeded.overlay, "overlay"),
        (folder_changed, "folder"),
    ]
    .into_iter()
    .find_map(|(changed, name)| changed.then_some(name))
}

/// The sentence above the buttons.
#[must_use]
pub(super) fn footer_text(facts: &FooterFacts) -> String {
    if facts.measuring {
        return "Measuring the tilt curves of this job's stone...".to_string();
    }
    if facts.edit.edited {
        edited(facts)
    } else {
        unedited(facts)
    }
}

/// The sentence while nothing is edited yet.
fn unedited(facts: &FooterFacts) -> String {
    let done = facts.frames_done;
    match facts.state {
        JobState::Queued if facts.is_video && done > 0 => format!(
            "Waiting video: Save keeps its {done} finished frames unless the picture changes."
        ),
        JobState::Queued => "Waiting job: Save changes it in place.".to_string(),
        JobState::Running => EditRefusal::RUNNING_SENTENCE.to_string(),
        JobState::Paused if facts.is_video => {
            "Paused job: Save keeps its finished frames unless the picture changes.".to_string()
        }
        JobState::Paused => PAUSED_STILL.to_string(),
        JobState::Failed => {
            "Failed job: a new compute, transfer or HDR map puts it back in the queue.".to_string()
        }
        JobState::Done => {
            "Done job: a new label or name keeps it done; other changes render it again."
                .to_string()
        }
        JobState::Cancelled => {
            "Cancelled job: a new label or name keeps it cancelled; other changes can put it back in the queue."
                .to_string()
        }
    }
}

/// The sentence for the edit in progress.
fn edited(facts: &FooterFacts) -> String {
    let done = facts.frames_done;
    if facts.is_video
        && matches!(facts.state, JobState::Queued | JobState::Paused)
        && let Some(sentence) = video_sentence(facts)
    {
        return sentence;
    }
    let field = facts.field.unwrap_or("picture");
    match facts.state {
        JobState::Running => EditRefusal::RUNNING_SENTENCE.to_string(),
        JobState::Queued => {
            if facts.edit.resets && done > 0 {
                format!("Waiting job: the {field} changed, so it renders from the start.")
            } else if facts.is_video && done > 0 {
                format!(
                    "Waiting video: Save keeps its {done} finished frames unless the picture changes."
                )
            } else {
                "Waiting job: Save changes it in place.".to_string()
            }
        }
        JobState::Paused if !facts.is_video => PAUSED_STILL.to_string(),
        JobState::Paused => {
            if facts.edit.resets {
                format!("Paused job: the {field} changed, so it renders from the start.")
            } else {
                "Paused job: Save keeps its finished frames.".to_string()
            }
        }
        JobState::Failed => {
            if facts.edit.resets {
                format!(
                    "Failed job: Save puts it back in the queue. The {field} changed, so it renders from the start."
                )
            } else if facts.edit.only_label {
                "Failed job: a new label or name keeps it failed.".to_string()
            } else {
                "Failed job: Save puts it back in the queue.".to_string()
            }
        }
        JobState::Cancelled => {
            if facts.edit.resets {
                "Cancelled job: Save puts it back in the queue and renders it from the start."
                    .to_string()
            } else if facts.edit.only_label {
                "Cancelled job: a new label or name keeps it cancelled.".to_string()
            } else {
                "Cancelled job: Save asks whether to render it again.".to_string()
            }
        }
        JobState::Done => {
            // With another folder the old frames are in the old one and stay there.
            if facts.edit.resets && facts.is_video && !facts.video.folder_changed {
                "Done job: Save puts it back in the queue and renders it again. The old video stays on disk, PNG frames kept with it are deleted."
                    .to_string()
            } else if facts.edit.resets {
                "Done job: Save puts it back in the queue and renders it again. The old file stays on disk."
                    .to_string()
            } else if facts.edit.only_label {
                "Done job: a new label or name keeps it done.".to_string()
            } else {
                "Done job: Save asks whether to render it again.".to_string()
            }
        }
    }
}

/// The sentences special to a waiting or paused video.
fn video_sentence(facts: &FooterFacts) -> Option<String> {
    if facts.video.folder_changed {
        return Some(
            "The folder changed, so the video renders from the start. Its finished frames stay in the old folder."
                .to_string(),
        );
    }
    let moved = match facts.video.motion {
        Motion::Kept => None,
        Motion::Sweep => Some("The sweep changed"),
        Motion::Axes => Some("The axes changed"),
        Motion::Both => Some("The sweep and the axes changed"),
    };
    if let Some(moved) = moved {
        return Some(format!(
            "{moved}, so the video renders from the start ({} frames).",
            facts.total_frames
        ));
    }
    if facts.video.samples_moved && facts.frames_done > 0 {
        return Some(format!(
            "Changing the samples renders the {} finished frames again.",
            facts.frames_done
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests_save::facts, EditKind, FooterFacts, VideoChanges, footer_text,
    };
    use pleochroma_cut_test_support::markdown::Page;
    use pleochroma_render_jobs::state::JobState;

    #[test]
    fn the_footer_table_quotes_the_program() {
        let kind = |only_label, resets| EditKind {
            edited: true,
            only_label,
            resets,
        };
        let video = |state| FooterFacts {
            is_video: true,
            frames_done: 36,
            ..facts(state)
        };
        let size = |base| FooterFacts {
            edit: kind(false, true),
            field: Some("size"),
            ..base
        };
        let label = |state| FooterFacts {
            edit: kind(true, false),
            ..facts(state)
        };
        let other = |state| FooterFacts {
            edit: kind(false, false),
            ..facts(state)
        };
        let changes = |video_changes| FooterFacts {
            edit: kind(false, true),
            video: video_changes,
            ..video(JobState::Queued)
        };
        let cases = [
            ("Queued job", facts(JobState::Queued)),
            ("Paused tilt video, nothing edited", video(JobState::Paused)),
            ("Paused tilt video, the size changed", size(video(JobState::Paused))),
            (
                "Failed job, new compute, transfer or HDR map",
                other(JobState::Failed),
            ),
            ("Done job, new label or name", label(JobState::Done)),
            ("Done job, new compute", other(JobState::Done)),
            ("Done job, the picture changes", size(facts(JobState::Done))),
            (
                "Done tilt video, the picture changes",
                size(video(JobState::Done)),
            ),
            (
                "Tilt video, new samples",
                changes(VideoChanges {
                    samples_moved: true,
                    ..VideoChanges::default()
                }),
            ),
            (
                "Tilt video, new folder or video name",
                changes(VideoChanges {
                    folder_changed: true,
                    ..VideoChanges::default()
                }),
            ),
            ("Cancelled job, new label or name", label(JobState::Cancelled)),
        ];
        let section = Page::topic("23-render-jobs#the-buttons");
        for (case, shown) in &cases {
            let row = format!("| {case} | \"{}\" |", footer_text(shown));
            assert!(section.contains(&row), "{row}: {section}");
        }
        let table = Page::open("docs/manual/23-render-jobs.md").table_headed("Case");
        // The first row is the header.
        assert_eq!(table.len(), cases.len() + 1);
    }
}
