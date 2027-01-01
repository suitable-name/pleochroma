//! What the render jobs lessons are credited for: the job the lesson saw being paused, and the
//! one run that its Start Queue begins.

use pleochroma_render_jobs::state::JobState;
use pleochroma_web_core::still_queue::queue::StillQueue;

use super::Jobs;
use crate::editor::guide::LessonStep;

/// A job one run of a lesson saw being paused.
#[derive(Debug, Clone, Copy)]
struct Paused {
    run: u64,
    id: i64,
    attempt: u32,
}

#[derive(Default)]
pub(super) struct Credit {
    paused: Option<Paused>,
    /// The step whose Start Queue still waits for its first run.
    start: Option<LessonStep>,
}

impl Credit {
    pub(super) const fn start_asked(&mut self, asked: Option<LessonStep>) {
        self.start = asked;
    }

    pub(super) const fn take_start(&mut self) -> Option<LessonStep> {
        self.start.take()
    }

    /// The job this run of the lesson paused, while it is still paused from that attempt.
    fn owned(&self, queue: &StillQueue, run: u64) -> Option<i64> {
        self.paused
            .filter(|paused| paused.run == run)
            .filter(|paused| {
                queue.row(paused.id).is_some_and(|row| {
                    row.attempt == paused.attempt && row.job_state() == JobState::Paused
                })
            })
            .map(|paused| paused.id)
    }

    /// Whether resuming job `id` is the lesson's resume: of the job it saw being paused, or,
    /// where it saw none (after a reload), of the only paused job.
    pub(super) fn may_resume(&self, queue: &StillQueue, asked: LessonStep, id: i64) -> bool {
        if let Some(owned) = self.owned(queue, asked.run) {
            return owned == id;
        }
        let mut paused = queue
            .rows()
            .iter()
            .filter(|row| row.job_state() == JobState::Paused);
        paused.next().is_some_and(|row| row.id == id) && paused.next().is_none()
    }

    /// The lesson's job was resumed: nothing is owed for it any more.
    pub(super) const fn resumed(&mut self) {
        self.paused = None;
    }
}

/// Job `id` was paused while `asked` was open. Pause Queue (`by_queue`) names the lesson's job;
/// a row's own Pause does so only while no other job is paused, so that pausing a second one
/// never takes the lesson over.
pub(super) fn paused(jobs: &Jobs, asked: Option<LessonStep>, id: i64, by_queue: bool) {
    let Some(asked) = asked else {
        return;
    };
    let mut state = jobs.borrow_mut();
    let another_is_paused = state
        .queue
        .rows()
        .iter()
        .any(|row| row.id != id && row.job_state() == JobState::Paused);
    if !by_queue && another_is_paused {
        return;
    }
    let attempt = state.queue.row(id).map(|row| row.attempt);
    state.lesson.paused = attempt.map(|attempt| Paused {
        run: asked.run,
        id,
        attempt,
    });
}
