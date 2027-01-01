//! The row commands that are being done, and those that wait for them.

use pleochroma_render_jobs::state::JobCommand;
use std::collections::{HashMap, VecDeque};

/// The commands that are being done, and those that wait for them.
#[derive(Default)]
pub(super) struct UnderWay {
    doing: HashMap<i64, (JobCommand, &'static str)>,
    waiting: VecDeque<(i64, JobCommand, &'static str)>,
}

/// What becomes of a command that is asked for.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Turn {
    /// It is done now.
    Now,
    /// It is kept and done when its job is free.
    Later,
    /// The same command is the newest of its job already.
    Already,
}

impl UnderWay {
    /// Whether `command` on `id` may be done now.
    ///
    /// `held`: the row waits for the start of the next job. Only the newest command of a job
    /// counts as "the same": Pause, Resume, Pause are three wishes.
    pub(super) fn ask(
        &mut self,
        id: i64,
        command: JobCommand,
        words: &'static str,
        held: bool,
    ) -> Turn {
        let kept = self.waiting.iter().rev().find(|(job, ..)| *job == id);
        let newest = kept
            .map(|&(_, command, _)| command)
            .or_else(|| self.doing.get(&id).map(|&(command, _)| command));
        if newest == Some(command) {
            return Turn::Already;
        }
        if held || kept.is_some() || self.doing.contains_key(&id) {
            self.waiting.push_back((id, command, words));
            return Turn::Later;
        }
        self.doing.insert(id, (command, words));
        Turn::Now
    }

    /// Marks job `id` as busy with work of the controller's own, so kept commands wait for it.
    pub(super) fn hold(&mut self, id: i64) {
        self.doing.insert(id, (JobCommand::Pause, ""));
    }

    /// The command of job `id` is over.
    pub(super) fn done(&mut self, id: i64) {
        self.doing.remove(&id);
    }

    /// The next waiting command whose job is free; `held(id)` as for [`Self::ask`].
    ///
    /// It is under way from then on.
    pub(super) fn next(&mut self, held: impl Fn(i64) -> bool) -> Option<(i64, JobCommand)> {
        let at = self
            .waiting
            .iter()
            .position(|&(id, ..)| !self.doing.contains_key(&id) && !held(id))?;
        let (id, command, words) = self.waiting.remove(at)?;
        self.doing.insert(id, (command, words));
        Some((id, command))
    }

    /// What the row of job `id` shows while its command is done; empty for nothing.
    pub(super) fn words(&self, id: i64) -> &'static str {
        self.doing.get(&id).map_or("", |&(_, words)| words)
    }
}

#[cfg(test)]
mod tests {
    use super::{Turn, UnderWay};
    use pleochroma_render_jobs::state::JobCommand::{Cancel, Delete, Pause, Resume};

    #[test]
    fn a_command_waits_for_the_one_before_it_and_the_newest_counts_once() {
        let mut queue = UnderWay::default();
        let asked = [
            queue.ask(1, Pause, "", false),
            queue.ask(1, Pause, "", false),
            queue.ask(1, Cancel, "", false),
            queue.ask(1, Cancel, "", false),
            queue.ask(2, Cancel, "", true),
            queue.ask(3, Delete, "x", false),
        ];
        assert_eq!(
            asked,
            [
                Turn::Now,
                Turn::Already,
                Turn::Later,
                Turn::Already,
                Turn::Later,
                Turn::Now
            ]
        );
        assert_eq!(queue.next(|id| id == 2), None, "job 1 is busy, job 2 is held");
        queue.done(1);
        assert_eq!(queue.next(|id| id == 2), Some((1, Cancel)));
        assert_eq!(queue.next(|id| id == 2), None);
        assert_eq!(queue.next(|_| false), Some((2, Cancel)));
        assert_eq!(queue.next(|_| false), None);
        assert_eq!((queue.words(3), queue.words(1)), ("x", ""));

        let mut queue = UnderWay::default();
        let asked = [
            queue.ask(4, Pause, "", false),
            queue.ask(4, Resume, "", false),
            queue.ask(4, Pause, "", false),
            queue.ask(4, Resume, "", false),
        ];
        assert_eq!(asked, [Turn::Now, Turn::Later, Turn::Later, Turn::Later]);
        for command in [Resume, Pause, Resume] {
            queue.done(4);
            assert_eq!(queue.next(|_| false), Some((4, command)));
            assert_eq!(queue.next(|_| false), None, "job 4 is busy");
        }
    }
}
