//! How far the build is, as the card, the status strip and the render stage read it.

use std::time::Duration;

/// How long the job runs before the card appears (and the status-strip activity starts). The card
/// also needs a step that compiles fresh ([`Progress::fresh`]): a start that only loads a
/// finished cache shows no card at all, however long it takes.
pub(super) const SHOW_AFTER: Duration = Duration::from_millis(600);
/// The Ray-Traced kernel's share of the status-strip activity.
const RAY_SHARE: f32 = 0.1;
/// The job's name: the card's title, the status-strip activity and the start of every render
/// stage.
pub(super) const JOB_NAME: &str = "Building the Shader Cache";

/// What one renderer's row on the card says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarState {
    /// Not started.
    #[default]
    Waiting,
    /// Compiling.
    Running,
    /// Every step done.
    Ready,
    /// Ended with steps left to build (the app closed, a device was lost, a shader was refused).
    Stopped,
    /// No graphics card renderer: the device could not be acquired, or it was lost.
    Unavailable,
}

/// One renderer's progress: `done` of `total` steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    /// Where the renderer is.
    pub state: BarState,
    /// Steps done.
    pub done: u32,
    /// Steps in all; `0` while unknown.
    pub total: u32,
}

impl Bar {
    pub(super) const UNAVAILABLE: Self = Self {
        state: BarState::Unavailable,
        done: 0,
        total: 0,
    };

    pub(super) const fn running(done: u32, total: u32) -> Self {
        Self {
            state: BarState::Running,
            done,
            total,
        }
    }

    pub(super) const fn ready(total: u32) -> Self {
        Self {
            state: BarState::Ready,
            done: total,
            total,
        }
    }

    pub(super) const fn stopped(done: u32, total: u32) -> Self {
        Self {
            state: BarState::Stopped,
            done,
            total,
        }
    }

    /// The filled share of the bar.
    #[must_use]
    pub const fn fraction(self) -> f32 {
        match self.state {
            BarState::Ready => 1.0,
            BarState::Running | BarState::Stopped if self.total > 0 => {
                self.done as f32 / self.total as f32
            }
            _ => 0.0,
        }
    }
}

/// The job's progress, as the card and the render stage read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// The job runs.
    pub running: bool,
    /// The Ray-Traced kernel.
    pub ray: Bar,
    /// The Path-Traced steps.
    pub path: Bar,
    /// Whether the Path-Traced device keeps compiled kernels between starts; `None` until known,
    /// and without a usable device.
    pub persistent: Option<bool>,
    /// Some step compiled a kernel from source instead of loading it from the disk cache, or the
    /// device keeps no cache at all. Only a build with this set puts the card up.
    pub fresh: bool,
}

impl Progress {
    /// Whether the card shows while the job runs: a step is known to compile fresh, and the job
    /// has run [`SHOW_AFTER`]. A start that only loads a finished cache never gets here; a start
    /// that turns fresh partway shows the card from that step on.
    #[must_use]
    pub fn card_due(&self, elapsed: Duration) -> bool {
        self.running && self.fresh && elapsed >= SHOW_AFTER
    }

    /// Whether the card shows after the job, though it never came up: a fresh step ran, and the
    /// build ended with steps left to build, which the user should hear about.
    #[must_use]
    pub fn stopped_fresh(&self) -> bool {
        !self.running && self.fresh && self.path.state == BarState::Stopped
    }

    /// The render stage while the job builds: the renderer and the step it is on.
    #[must_use]
    pub fn stage_text(&self) -> Option<String> {
        if !self.running {
            return None;
        }
        Some(match (self.ray.state, self.path) {
            (BarState::Waiting | BarState::Running, _) => format!("{JOB_NAME}: Ray-Traced"),
            (
                _,
                Bar {
                    state: BarState::Running,
                    done,
                    total,
                },
            ) if total > 0 => format!(
                "{JOB_NAME}: Path-Traced {} of {total}",
                (done + 1).min(total)
            ),
            _ => JOB_NAME.to_owned(),
        })
    }

    /// The share of the build done, for the status-strip activity: the Ray-Traced kernel is its
    /// first [`RAY_SHARE`], the Path-Traced steps the rest. It never falls back when the
    /// Path-Traced total becomes known.
    #[must_use]
    pub fn fraction(&self) -> f32 {
        RAY_SHARE.mul_add(
            self.ray.fraction(),
            (1.0 - RAY_SHARE) * self.path.fraction(),
        )
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn the_stage_names_the_renderer_and_the_step_in_progress() {
        let mut progress = Progress {
            running: true,
            ray: Bar::running(0, 1),
            ..Progress::default()
        };
        assert_eq!(
            progress.stage_text().as_deref(),
            Some("Building the Shader Cache: Ray-Traced")
        );
        progress.ray = Bar::ready(1);
        progress.path = Bar::running(2, 9);
        assert_eq!(
            progress.stage_text().as_deref(),
            Some("Building the Shader Cache: Path-Traced 3 of 9")
        );
        progress.path = Bar::running(0, 0);
        assert_eq!(
            progress.stage_text().as_deref(),
            Some("Building the Shader Cache")
        );
        progress.running = false;
        assert_eq!(progress.stage_text(), None);
    }

    #[test]
    fn the_activity_share_never_falls_back_while_the_steps_are_counted() {
        let mut progress = Progress {
            running: true,
            ray: Bar::ready(1),
            path: Bar::running(0, 0),
            persistent: None,
            fresh: false,
        };
        let before = progress.fraction();
        assert!((before - RAY_SHARE).abs() < 1e-6, "Ray-Traced is done");
        progress.path = Bar::running(0, 9);
        assert!(
            progress.fraction() >= before,
            "the total arriving takes nothing back"
        );
        progress.path = Bar::running(1, 9);
        assert!(
            (progress.fraction() - 0.2).abs() < 1e-6,
            "one tenth plus one ninth of the rest"
        );
    }

    /// The job at `done` of 9 Path-Traced steps, `fresh` once a step compiled from source.
    pub(in super::super) fn job(fresh: bool, done: u32) -> Progress {
        Progress {
            running: true,
            ray: Bar::ready(1),
            path: Bar::running(done, 9),
            persistent: Some(true),
            fresh,
        }
    }

    #[test]
    fn a_start_that_loads_the_cache_never_shows_the_card() {
        let late = SHOW_AFTER * 10;
        for done in 0..9 {
            assert!(!job(false, done).card_due(late));
        }
        let finished = Progress {
            running: false,
            path: Bar::ready(9),
            ..job(false, 9)
        };
        assert!(!finished.card_due(late));
        assert!(!finished.stopped_fresh());
    }

    #[test]
    fn a_fresh_build_shows_the_card_after_the_delay() {
        assert!(!job(true, 0).card_due(SHOW_AFTER / 2), "not before 600 ms");
        assert!(job(true, 0).card_due(SHOW_AFTER));
        assert!(job(true, 4).card_due(SHOW_AFTER * 5));
    }

    #[test]
    fn a_stopped_build_shows_the_card_only_if_a_fresh_step_ran() {
        let stopped = |fresh| Progress {
            running: false,
            path: Bar::stopped(4, 9),
            ..job(fresh, 4)
        };
        assert!(stopped(true).stopped_fresh());
        assert!(
            !stopped(false).stopped_fresh(),
            "an all-cached stop is silent"
        );
        assert!(!job(true, 4).stopped_fresh(), "not while it still runs");
    }
}
