//! Remote-only progress shares the local image's UI and ETA estimator.
use super::{
    state::lock,
    ui::{LiveState, Tick},
    wording::preparing_card,
};
use crate::{
    bridge::render_thread::{RenderContext, progress::Stage},
    settings::LiveComputeTarget,
};
use std::sync::{Arc, Mutex};

/// Runs before early returns in the poll tick, including for local-only rendering.
/// `worker_configured` says whether a remote is set up.
pub(super) fn sync_availability(tick: Tick<'_>, worker_configured: bool) {
    let down = lock(tick.state).health.cause();
    let state = {
        let mut ctx = RenderContext::lock(tick.render_ctx);
        let live = (
            ctx.live_compute_target,
            crate::gui::remote::effective_live_compute(
                ctx.live_compute_target,
                ctx.remote.display_only,
                worker_configured,
                down,
            ),
        );
        let suspension = if ctx.effective_paused() {
            Some("Paused")
        } else if ctx.export_active() {
            Some("Paused for export")
        } else if !ctx.suspend.tab_visible {
            Some("Suspended")
        } else {
            None
        };
        LiveState {
            generation: ctx.scene_generation(),
            suspension,
            visible: ctx.suspend.tab_visible,
            has_geometry: !ctx.active_planes.is_empty(),
            configured: live.0,
            effective: live.1,
            down,
        }
    };
    tick.ui.live_state(&state);
}

/// Announce setup before network/device preparation can take time. Both mode's
/// combined progress is published by the local display path instead.
pub(super) fn preparing(tick: Tick<'_>, generation: u64, target: u32) {
    if RenderContext::lock(tick.render_ctx).effective_live_target()
        == LiveComputeTarget::RemoteOnly
    {
        tick.ui
            .progress(&Stage::PreparingRemote, generation, 0, target);
    }
}

/// The samples the header shows: what the epoch has committed for a
/// full-data lane (`committed`, never the remote's own `reported` count, which may run ahead
/// of or repeat what was merged); for a display-only lane, which owns no sum, the count of the
/// image it holds. Never above `target`.
#[must_use]
fn completed_samples(display_only: bool, reported: u32, committed: u32, target: u32) -> u32 {
    let shown = if display_only { reported } else { committed };
    shown.min(target)
}

/// What a DONE reports as its samples: the count of the last image it delivered, and nothing
/// when it delivered none. A completion without an image never counts the remote's progress
/// number as finished work.
#[must_use]
fn finished_report(last_image_samples: Option<u32>) -> u32 {
    last_image_samples.unwrap_or_default()
}

/// Reports only full-size committed frames or full-size tracing progress. Preview snapshots
/// never call this helper, so they never advance the final sample budget.
pub(super) fn samples(tick: Tick<'_>, reported: u32) {
    let epoch = lock(tick.state)
        .live_lane
        .as_ref()
        .map(|lane| (Arc::clone(lane.epoch()), lane.is_display_only()));
    let Some((epoch, display_only)) = epoch else {
        return;
    };
    if !is_current_remote_only(tick.render_ctx, &epoch) {
        return;
    }
    // Full-data counts come from one consistent epoch read, including transmitted
    // in-flight samples. Heartbeats never double-count a prefix racing a FRAME.
    // A display-only epoch owns no radiance sum, so its header reports the count.
    let completed = completed_samples(
        display_only,
        reported,
        epoch.remote_done(),
        epoch.target_samples(),
    );
    tick.ui.progress(
        &Stage::RemoteRendering,
        epoch.scene_generation(),
        completed,
        epoch.target_samples(),
    );
}

/// Whether `epoch` is the live epoch of a Remote Only view of the scene as it is.
fn is_current_remote_only(
    render_ctx: &Arc<Mutex<RenderContext>>,
    epoch: &Arc<crate::bridge::sample_cursor::LiveEpoch>,
) -> bool {
    let mut ctx = RenderContext::lock(render_ctx);
    ctx.effective_live_target() == LiveComputeTarget::RemoteOnly
        && ctx.scene_generation() == epoch.scene_generation()
        && ctx
            .live_epoch
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, epoch))
}

/// Shows [`preparing_card`] as the picture's render stage while the remote has traced
/// nothing yet. The bar stays indeterminate (no samples). Stale or foreign epochs are ignored
/// exactly as in [`samples`].
pub(super) fn remote_preparing(tick: Tick<'_>, done: u32, total: u32) {
    let (epoch, name) = {
        let s = lock(tick.state);
        let Some(lane) = s.live_lane.as_ref() else {
            return;
        };
        (Arc::clone(lane.epoch()), s.coordinator_name())
    };
    // Samples that already arrived mean the remote is tracing: the normal stage applies.
    if !is_current_remote_only(tick.render_ctx, &epoch) || epoch.remote_done() > 0 {
        return;
    }
    tick.ui.progress(
        &Stage::RemoteCard(preparing_card(&name, done, total)),
        epoch.scene_generation(),
        0,
        epoch.target_samples(),
    );
}

/// Read the actual last frame at DONE, since its `DisplayFrame` callback may have
/// been coalesced away. A completion without an image never fabricates samples.
pub(super) fn finished(
    tick: Tick<'_>,
    accumulator: &Mutex<pleochroma_net::client::Accumulator>,
) {
    let samples_done = finished_report(
        accumulator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_display_frame()
            .map(|frame| frame.samples_done),
    );
    samples(tick, samples_done);
}

#[cfg(test)]
mod tests {
    use super::{Stage, completed_samples, finished_report, preparing_card};

    /// The name of a remote computer does not decide what a report means.
    #[test]
    fn a_remote_computer_called_preview_is_no_preview() {
        let text = preparing_card("preview box", 1, 4);
        assert_eq!(
            text,
            "Preparing preview box's graphics card... 1 of 4"
        );
        let stage = Stage::RemoteCard(text.clone());
        assert!(!stage.is_preview());
        assert_eq!(stage.text(), text);
    }

    /// A full-data lane shows what the epoch committed, however far the
    /// remote's own report runs ahead; a display-only lane shows its image's count; both stay
    /// within the target.
    #[test]
    fn the_header_shows_committed_samples_not_the_remote_report() {
        assert_eq!(completed_samples(false, 90, 32, 128), 32);
        assert_eq!(completed_samples(false, 0, 32, 128), 32);
        assert_eq!(completed_samples(true, 48, 0, 128), 48);
        assert_eq!(completed_samples(true, 500, 0, 128), 128);
        assert_eq!(completed_samples(false, 0, 500, 128), 128);
    }

    /// A completion without an image never fabricates samples.
    #[test]
    fn a_completion_without_an_image_reports_no_samples() {
        assert_eq!(finished_report(None), 0);
        assert_eq!(finished_report(Some(64)), 64);
    }
}
