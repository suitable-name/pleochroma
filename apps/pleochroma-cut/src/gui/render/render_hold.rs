//! The render hold: while a long run on the design works, the live render of the main picture is
//! paused, so that the run has the machine to itself.
//!
//! The jobs that pause it are those of [`holds_render`]: Deep Solve, Optimize, Design Paths, the
//! Angle Sweep and the tilt curves of the open design. A run holds the picture through its
//! `JobTicket` (`gui::long_jobs`), which lets go of it when the last run of that kind ends.
//! While the picture is held, [`is_held`] is `true`, `render_visibility`
//! treats it as not visible, and `ViewportModel.render_hold_reason` carries the sentence of the
//! first job. The hold touches neither the Optimize comparison's own pictures nor an export.
//!
//! Everything runs on the UI thread; the state is thread-local.

use crate::{
    MainWindow, ViewportModel, bridge::render_thread::RenderContext,
    gui::render::render_visibility::recompute_tab_visible,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::ComponentHandle;
use std::{
    sync::{Arc, Mutex},
};

/// Whether `job` pauses the live render while it runs.
#[must_use]
pub(in crate::gui) const fn holds_render(job: LongJob) -> bool {
    matches!(
        job,
        LongJob::DeepSolve
            | LongJob::Optimize
            | LongJob::DesignPaths
            | LongJob::AngleSweep
            | LongJob::TiltCurves
    )
}

/// The jobs that hold the render now, in the order they began.
#[derive(Debug, Default)]
struct HoldSet {
    jobs: Vec<LongJob>,
}

impl HoldSet {
    /// Adds `job`; `true` when the set changed.
    fn begin(&mut self, job: LongJob) -> bool {
        if self.jobs.contains(&job) {
            return false;
        }
        self.jobs.push(job);
        true
    }

    /// Removes `job`; `true` when the set changed.
    fn end(&mut self, job: LongJob) -> bool {
        let before = self.jobs.len();
        self.jobs.retain(|held| *held != job);
        self.jobs.len() != before
    }

    /// Whether any job holds the render.
    const fn is_held(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// The sentence of the first job, or `""` when nothing holds the render.
    fn text(&self) -> String {
        self.jobs.first().map_or_else(String::new, |job| {
            format!("Paused while {} runs", job.name())
        })
    }
}

crate::gui::window_local::window_local! {
    /// The jobs that hold the render now.
    static HOLD: HoldSet, holds: HoldSet::is_held;

    /// The render context of the last [`install`] or [`begin`], for the sites that have no
    /// context of their own ([`begin_installed`], [`end_installed`]).
    static CONTEXT: Option<Arc<Mutex<RenderContext>>>, holds: Option::is_some;
}

/// Whether a run holds the render of the main picture. UI thread only.
#[must_use]
pub(in crate::gui) fn is_held() -> bool {
    HOLD.peek(HoldSet::is_held)
}

/// Remembers `render_ctx` for [`begin_installed`] and [`end_installed`].
pub(in crate::gui) fn install(render_ctx: &Arc<Mutex<RenderContext>>) {
    CONTEXT.set(Some(Arc::clone(render_ctx)));
}

/// The context [`install`] or [`begin`] remembered.
fn installed() -> Option<Arc<Mutex<RenderContext>>> {
    CONTEXT.peek(Clone::clone)
}

/// Pushes the hold's sentence to the picture and recomputes whether the render is visible.
fn publish(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let text = HOLD.with(HoldSet::text);
    ui.global::<ViewportModel>()
        .set_render_hold_reason(text.into());
    recompute_tab_visible(ui, render_ctx);
}

/// Holds the render for `job`. Beginning a job that is held already changes nothing.
pub(in crate::gui) fn begin(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    job: LongJob,
) {
    install(render_ctx);
    if HOLD.with_mut(|hold| hold.begin(job)) {
        publish(ui, render_ctx);
    }
}

/// Lets go of `job`. Ending a job that is not held changes nothing, so every way a run
/// finishes may call it.
pub(in crate::gui) fn end(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, job: LongJob) {
    if HOLD.with_mut(|hold| hold.end(job)) {
        publish(ui, render_ctx);
    }
}

/// [`begin`] with the context [`install`] remembered.
pub(in crate::gui) fn begin_installed(ui: &MainWindow, job: LongJob) {
    match installed() {
        Some(render_ctx) => begin(ui, &render_ctx, job),
        None => {
            tracing::warn!("render hold of {job:?} began before a render context was installed");
        }
    }
}

/// [`end`] with the context [`install`] or [`begin`] remembered. With none remembered nothing
/// began, so nothing is held.
pub(in crate::gui) fn end_installed(ui: &MainWindow, job: LongJob) {
    if let Some(render_ctx) = installed() {
        end(ui, &render_ctx, job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_set_holds_nothing_and_says_nothing() {
        let set = HoldSet::default();
        assert!(!set.is_held());
        assert_eq!(set.text(), "");
    }

    #[test]
    fn a_reason_holds_until_it_ends() {
        let mut set = HoldSet::default();
        assert!(set.begin(LongJob::Optimize));
        assert!(set.is_held());
        assert!(set.end(LongJob::Optimize));
        assert!(!set.is_held());
    }

    #[test]
    fn beginning_or_ending_twice_changes_nothing() {
        let mut set = HoldSet::default();
        assert!(set.begin(LongJob::DeepSolve));
        assert!(!set.begin(LongJob::DeepSolve), "already held");
        assert!(set.end(LongJob::DeepSolve));
        assert!(!set.end(LongJob::DeepSolve), "already let go");
        assert!(!set.end(LongJob::AngleSweep), "never held");
    }

    #[test]
    fn the_first_reason_to_begin_names_the_hold() {
        let mut set = HoldSet::default();
        set.begin(LongJob::AngleSweep);
        set.begin(LongJob::Optimize);
        assert_eq!(set.text(), "Paused while the Angle Sweep runs");
        set.end(LongJob::AngleSweep);
        assert_eq!(set.text(), "Paused while Optimize runs");
        assert!(set.is_held());
    }

    /// Pins which jobs pause the picture and that the hold carries the job's own name.
    #[test]
    fn a_run_holds_the_picture_under_its_own_name() {
        use LongJob::{AngleSweep, DeepSolve, DesignPaths, Optimize, TiltCurves};
        let holding: Vec<LongJob> = LongJob::ALL
            .into_iter()
            .filter(|&job| holds_render(job))
            .collect();
        assert_eq!(
            holding,
            [DeepSolve, Optimize, DesignPaths, AngleSweep, TiltCurves]
        );
        let mut set = HoldSet::default();
        assert_eq!(set.text(), "");
        assert!(set.begin(DesignPaths));
        assert_eq!(set.text(), "Paused while Design Paths runs");
        assert!(!set.begin(DesignPaths));
        assert!(set.begin(TiltCurves));
        assert!(set.end(DesignPaths));
        assert_eq!(set.text(), "Paused while the Tilt Batch runs");
        assert!(!set.end(Optimize));
    }

    /// A window closed while a run holds the render, and opened again: the
    /// new view's picture is traced. Fails if the teardown keeps the hold.
    #[test]
    fn a_view_reopened_during_a_held_render_traces_again() {
        use crate::gui::render::render_visibility::render_is_visible;

        // The Design place in Path-Traced mode, no comparison open.
        let traces = || render_is_visible(0, 1, false, is_held());
        install(&Arc::new(Mutex::new(RenderContext::default())));
        assert!(traces(), "control: an idle view traces");
        assert!(HOLD.with_mut(|hold| hold.begin(LongJob::DeepSolve)));
        assert!(!traces(), "the held view does not");

        crate::gui::window_local::release_all();
        install(&Arc::new(Mutex::new(RenderContext::default())));

        assert!(traces(), "the reopened view traces");
        crate::gui::window_local::release_all();
    }

    #[test]
    fn the_thread_local_hold_starts_empty() {
        assert!(!is_held());
    }

    /// A window torn down while a run holds the render leaves no hold
    /// and no render context behind, so the next window's views are not paused. Fails on a
    /// teardown that leaves the thread-locals alone.
    #[test]
    fn releasing_the_window_state_drops_a_held_render() {
        let context = Arc::new(Mutex::new(RenderContext::default()));
        install(&context);
        assert!(HOLD.with_mut(|hold| hold.begin(LongJob::Optimize)));
        assert!(is_held());
        assert_eq!(
            Arc::strong_count(&context),
            2,
            "the hold module keeps the context"
        );

        crate::gui::window_local::release_all();

        assert!(!is_held(), "no reason holds the render");
        assert_eq!(HOLD.peek(HoldSet::text), "");
        assert!(installed().is_none());
        assert_eq!(
            Arc::strong_count(&context),
            1,
            "the old context is released"
        );
        // The jobs begin and end again as in a fresh window.
        assert!(HOLD.with_mut(|hold| hold.begin(LongJob::Optimize)));
        crate::gui::window_local::release_all();
    }
}
