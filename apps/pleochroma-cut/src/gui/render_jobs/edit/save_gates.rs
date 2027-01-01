//! Which of the edit dialog's two save actions are available, and when a long tilt video
//! needs a second, matching press.
//!
//! Save Changes writes the edits to the job, so it needs an edit. Save as New Job queues the
//! dialog's settings as another job and works on an unchanged job as well, but both refuse
//! under the same conditions: a setting the job cannot be built from, a curve measurement still
//! running, a material that cannot be used or an environment map still being checked.
//!
//! A tilt video above the direct export's confirmation threshold (`CONFIRM_FRAME_THRESHOLD`)
//! is a long run: the first press of Save Changes or Save as New Job only confirms that action
//! for the video settings on screen (their [`RunKey`]); the same action pressed again saves.
//! Changing any of those settings or pressing the other action drops the confirmation.

use crate::gui::tilt::video_export::params::CONFIRM_FRAME_THRESHOLD;
use pleochroma_render_jobs::{ComputeChoice, JobKind, RenderJobFile};

/// What the dialog's current state allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SaveGates {
    /// Save Changes.
    pub(super) save: bool,
    /// Save as New Job.
    pub(super) save_as_new: bool,
}

/// What stops both save actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Blocker {
    /// A save of the dialog is out; no sentence belongs to it.
    Saving,
    /// The settings cannot be turned into a job (a sentence says why).
    Refused,
    /// A curve measurement for the settings is pending or running.
    Measuring,
    /// The chosen material cannot be used for this job.
    MaterialBlocked,
    /// The environment map is still being checked.
    HdrChecking,
}

/// The save a press asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SaveAction {
    /// Save Changes: write the edits into the job.
    Save,
    /// Save as New Job: queue the settings as another job.
    SaveAsNew,
}

impl SaveAction {
    /// The action of the `save(as_new)` callback.
    pub(super) const fn of(as_new: bool) -> Self {
        if as_new { Self::SaveAsNew } else { Self::Save }
    }
}

/// What a press of a save action does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    /// The save runs now.
    Proceed,
    /// The video is a long run that this action is not yet confirmed for: the press confirms
    /// the action for the settings on screen, and the same action pressed again saves.
    Confirm,
    /// The action is unavailable: a blocker stops saving, or Save Changes has nothing to edit.
    Refuse,
}

/// The settings of a tilt video that a long-run confirmation is bound to: everything that
/// decides how long the run takes or what it renders. A confirmation armed for one key never
/// carries over to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RunKey {
    frames: u32,
    start_bits: u64,
    end_bits: u64,
    step_bits: u64,
    axes: Vec<u32>,
    fps: u32,
    width: u32,
    height: u32,
    keep_frames: bool,
    samples_per_pixel: u32,
    max_bounces: u32,
    compute: u8,
    material: String,
}

impl RunKey {
    /// The key of the tilt video `job`, or `None` for a still.
    pub(super) fn of(job: &RenderJobFile) -> Option<Self> {
        let JobKind::TiltVideo(video) = &job.kind else {
            return None;
        };
        Some(Self {
            frames: video.total_frames,
            start_bits: video.start_deg.to_bits(),
            end_bits: video.end_deg.to_bits(),
            step_bits: video.step_deg.to_bits(),
            axes: video.axes_iter().collect(),
            fps: video.fps,
            width: job.scene.width,
            height: job.scene.height,
            keep_frames: video.keep_frames,
            samples_per_pixel: job.samples_per_pixel(),
            max_bounces: job.scene.max_bounces,
            compute: match job.compute.target {
                ComputeChoice::Local => 0,
                ComputeChoice::Remote => 1,
                ComputeChoice::Both => 2,
            },
            material: job.scene.material.name.clone(),
        })
    }

    /// The frames the video has in all.
    pub(super) const fn frames(&self) -> u32 {
        self.frames
    }

    /// Whether the run has more frames than the direct video export confirms in one press.
    pub(super) fn is_long(&self) -> bool {
        usize::try_from(self.frames).is_ok_and(|frames| frames > CONFIRM_FRAME_THRESHOLD)
    }
}

/// Which action a long run was confirmed for, and the settings it was confirmed for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Armed {
    /// The action the person pressed once.
    pub(super) action: SaveAction,
    /// The settings on screen at that press.
    pub(super) key: RunKey,
}

/// The facts the gates read from one refresh of the dialog.
#[derive(Debug, Clone)]
pub(super) struct SaveFacts {
    /// A control differs from the job as it was opened.
    pub(super) edited: bool,
    /// The first condition that stops both actions, if any.
    pub(super) blocker: Option<Blocker>,
    /// The job the dialog's settings would save; `None` for a still or when no job builds
    /// from them.
    pub(super) run: Option<RunKey>,
    /// The long-run confirmation the last press armed, if any.
    pub(super) armed: Option<Armed>,
}

impl SaveFacts {
    /// Both availability gates for these facts: whether the buttons can be pressed at all.
    pub(super) const fn gates(&self) -> SaveGates {
        let buildable = self.blocker.is_none();
        SaveGates {
            save: self.edited && buildable,
            save_as_new: buildable,
        }
    }

    /// What pressing `action` does. A long tilt video is saved only by a press repeated after
    /// the first one confirmed it for the same action and settings; any other press confirms
    /// the action for the settings on screen instead of saving.
    pub(super) fn press(&self, action: SaveAction) -> Press {
        let available = match action {
            SaveAction::Save => self.edited && self.blocker.is_none(),
            SaveAction::SaveAsNew => self.blocker.is_none(),
        };
        if !available {
            return Press::Refuse;
        }
        let Some(run) = self.run.as_ref().filter(|run| run.is_long()) else {
            return Press::Proceed;
        };
        if self.is_confirmed(action, run) {
            Press::Proceed
        } else {
            Press::Confirm
        }
    }

    /// Whether pressing `action` only confirms the long run instead of saving.
    pub(super) fn needs_confirmation(&self, action: SaveAction) -> bool {
        self.press(action) == Press::Confirm
    }

    /// The confirmation that stays armed when the dialog settles on these facts: one armed for
    /// any other settings, or for settings no job builds from, is dropped, so changing a
    /// setting and changing it back asks again.
    pub(super) fn settled(&self) -> Option<Armed> {
        self.armed
            .clone()
            .filter(|armed| self.run.as_ref() == Some(&armed.key))
    }

    /// The confirmation to keep after pressing `action`: a long run not yet confirmed arms the
    /// action for the current settings; a confirmed press stays armed until the save ends;
    /// otherwise nothing stays.
    pub(super) fn arming_after(&self, action: SaveAction) -> Option<Armed> {
        match self.press(action) {
            Press::Proceed | Press::Refuse => self.settled(),
            Press::Confirm => self.run.clone().map(|key| Armed { action, key }),
        }
    }

    /// Whether `action` was confirmed for exactly the settings `run`.
    fn is_confirmed(&self, action: SaveAction, run: &RunKey) -> bool {
        self.armed
            .as_ref()
            .is_some_and(|armed| armed.action == action && armed.key == *run)
    }
}

/// The sentence above the buttons about a long run: empty for a still, a short video or
/// blocked settings; otherwise it names the frames and asks for the first press, or says which
/// button saves on the next press.
pub(super) fn long_run_note(facts: &SaveFacts) -> String {
    let Some(run) = facts.run.as_ref().filter(|run| run.is_long()) else {
        return String::new();
    };
    if facts.blocker.is_some() {
        return String::new();
    }
    let frames = run.frames();
    match &facts.armed {
        Some(armed) if armed.key == *run => match armed.action {
            SaveAction::Save => format!(
                "Confirmed for {frames} frames: press Save Changes again to save these settings."
            ),
            SaveAction::SaveAsNew => format!(
                "Confirmed for {frames} frames: press Save as New Job again to queue this video."
            ),
        },
        _ => format!(
            "This is a long run: {frames} frames. Press Save Changes or Save as New Job once to confirm that action, then press it again."
        ),
    }
}

#[cfg(test)]
mod tests;
