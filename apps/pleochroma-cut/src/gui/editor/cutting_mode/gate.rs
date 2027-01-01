//! The decisions that bind cutting mode's steps and marks to the design they were built for,
//! without a window: what the screen sees, what it does about it, whether an action may run,
//! which step to stay on after a rebuild, and how often a failing rebuild is tried.

use super::Watch;

/// How many times a rebuild of the steps for one and the same design may fail before the
/// screen stops trying it (the design changing again starts the count afresh).
pub(super) const MAX_REBUILD_ATTEMPTS: u8 = 3;

/// Whether trying the same design again can help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Again {
    /// The failure may pass by itself: try again.
    Later,
    /// The design itself is the reason: wait until it is another one.
    WhenTheDesignChanges,
}

/// What the screen does about the design it sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Tick {
    /// The steps stand, or nothing can be built.
    Nothing,
    /// It cannot be told now: look once more.
    Later,
    /// The design of the steps went away.
    Gone,
    /// Build the steps of this design.
    Rebuild(Watch),
}

/// [`Tick`] for steps `built_from` while the design is `seen`.
pub(super) fn tick(built_from: Option<&Watch>, seen: Observed, gate: &RetryGate) -> Tick {
    match seen {
        Observed::Busy => Tick::Later,
        Observed::Absent if built_from.is_some() => Tick::Gone,
        Observed::Absent => Tick::Nothing,
        Observed::Now(now) if built_from == Some(&now) || !gate.allows(&now) => Tick::Nothing,
        Observed::Now(now) => Tick::Rebuild(now),
    }
}

/// What the screen sees of the design now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Observed {
    /// The editor state is in use: nothing can be said now.
    Busy,
    /// No design is open, or the design has no library identity: the steps describe nothing.
    Absent,
    /// The design as it stands.
    Now(Watch),
}

/// Whether an action on the steps (a mark, a reset) may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    /// The open design is the one the steps were built from.
    Go,
    /// It is another design, another revision, or none: the steps are out of date.
    Stale,
    /// The editor state is in use, so it cannot be told: the action waits.
    Unknown,
}

/// [`Verdict`] of an action on steps `built_from` while the design is `now`.
pub(super) fn judge(built_from: Option<&Watch>, now: &Observed) -> Verdict {
    match (built_from, now) {
        (None, _) | (Some(_), Observed::Absent) => Verdict::Stale,
        (Some(_), Observed::Busy) => Verdict::Unknown,
        (Some(built), Observed::Now(now)) => {
            if built == now {
                Verdict::Go
            } else {
                Verdict::Stale
            }
        }
    }
}

/// The step key a rebuild for design `now` may stay on: the key of the step showing, but only
/// when the steps came from the same document (same UUID and epoch). Another design's key is
/// never reused.
pub(super) fn resume_key_for(
    built_from: Option<&Watch>,
    now: &Watch,
    key: Option<String>,
) -> Option<String> {
    let built = built_from?;
    if built.uuid == now.uuid && built.epoch == now.epoch {
        key
    } else {
        None
    }
}

/// Counts failed rebuilds of the steps for one design.
#[derive(Debug, Default)]
pub(super) struct RetryGate {
    failed: Option<(Watch, u8)>,
}

impl RetryGate {
    /// Whether a rebuild for `now` may start: not after [`MAX_REBUILD_ATTEMPTS`] failures for
    /// exactly this design.
    pub(super) fn allows(&self, now: &Watch) -> bool {
        self.failed
            .as_ref()
            .is_none_or(|(watch, attempts)| watch != now || *attempts < MAX_REBUILD_ATTEMPTS)
    }

    /// A rebuild for `watch` failed; `again` says whether another try can end differently.
    pub(super) fn note_failure(&mut self, watch: &Watch, again: Again) {
        let attempts = match (&self.failed, again) {
            (_, Again::WhenTheDesignChanges) => MAX_REBUILD_ATTEMPTS,
            (Some((failed, attempts)), Again::Later) if failed == watch => {
                attempts.saturating_add(1)
            }
            (_, Again::Later) => 1,
        };
        self.failed = Some((watch.clone(), attempts));
    }

    /// The steps were built (or the screen closed): nothing is failing.
    pub(super) fn reset(&mut self) {
        self.failed = None;
    }
}

#[cfg(test)]
mod tests;
