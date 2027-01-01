//! Handling a `RemoteUpdate` from an in-flight chunk ([`handle_remote_update`]).
//!
//! Has the connection thread merge a chunk whose end arrived, then takes note on the event loop
//! and requests the next one, keeps a failed chunk's prefix and hands its remainder back, and
//! finishes the epoch. For `LiveComputeTarget::RemoteOnly` it turns the
//! epoch's merged remote sum into a displayed, denoised image
//! ([`redraw_from_epoch`](super::redraw::redraw_from_epoch)).

use super::{
    dispatch::dispatch_next_chunk,
    display_frame::submit_display_frame,
    poll::{apply_actions, live_remote_allowed, sync_served_by_to_ui},
    redraw::redraw_from_epoch,
    state::{DispatchKey, Notice, Orchestrator, lock},
    ui::{RemotePicture, Tick},
    wording::{cannot_help, full_data_instead},
};
use crate::{
    MainWindow,
    bridge::{
        pixel_buffer::Pixels,
        remote::{
            guard::RemoteRefusal,
            handoff::HandoffEvent,
            live_lane::{ChunkVerdict, DoneOutcome, LiveLane},
            remote_render::{Down, FailureCause, RemoteUpdate},
        },
        render_thread::{EnqueueError, RenderContext, retry_in_background},
        sample_cursor::LiveEpoch,
    },
    gui::{messages::MessageKind, remote::worker_callbacks::backend_label},
    settings::LiveComputeTarget,
};
use pleochroma_net::client::Accumulator;
use slint::Weak;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Minimum real-time gap between two gated remote redraws (`Frame`, `Preview`, `DisplayFrame`).
///
/// About 30 FPS. A redraw is a plain tonemap, which costs tens of milliseconds at 4K. The
/// epoch's final redraw is never subject to this gap: the settled image must always be shown.
const REMOTE_REDRAW_MIN_INTERVAL: Duration = Duration::from_millis(33);

/// Whether another remote redraw is due: `min_interval` has passed since `last_redraw_at`.
///
/// `None` means no redraw yet. `now` is a parameter so the function stays pure and testable.
#[must_use]
fn redraw_is_due(last_redraw_at: Option<Instant>, min_interval: Duration, now: Instant) -> bool {
    last_redraw_at.is_none_or(|t| now.duration_since(t) >= min_interval)
}

/// Whether the effective live target is `Both`, where the render thread draws the combined image.
///
/// Callers then skip their remote-only redraw. A final-picture epoch never combines.
pub(super) fn is_combining(render_ctx: &Arc<Mutex<RenderContext>>) -> bool {
    matches!(
        RenderContext::lock(render_ctx).effective_live_target(),
        LiveComputeTarget::Both
    )
}

/// One update on its way to the Slint event loop, with the chunk it belongs to. The gated
/// redraw's pending closure acts on the newest one (`Orchestrator::redraw_gate`).
pub(super) struct RemoteRedraw {
    pub(super) revision: u64,
    pub(super) update: RemoteUpdate,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) chunk_accumulator: Arc<Mutex<Accumulator>>,
}

/// The `on_update` callback of every chunk request: gates redraw-worthy events on the
/// connection thread, then carries the update out on the Slint event loop. `chunk` is
/// the orchestrator revision, the chunk's epoch and its own accumulator, whose latest display
/// frame (final-picture live transfer) is what a `DisplayFrame` shows. An update that ends the
/// chunk merges it into the epoch here, before anything is queued.
pub(super) fn handle_remote_update(
    ui_weak: &Weak<MainWindow>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &Arc<Mutex<Orchestrator>>,
    chunk: (u64, &Arc<LiveEpoch>, &Arc<Mutex<Accumulator>>),
    update: RemoteUpdate,
) {
    let (revision, epoch, chunk_accumulator) = chunk;
    let (width, height) = epoch.dimensions();
    if !lock(state).accepts_update(revision, update.request_id()) {
        return;
    }
    if ends_chunk(&update) {
        epoch.merge_chunk(chunk_accumulator);
    }

    // `Frame`/`Preview` events can arrive many times per second, each otherwise queuing a
    // UI-thread closure. They pass `REMOTE_REDRAW_MIN_INTERVAL` and `Orchestrator::redraw_gate`
    // (at most one pending closure, which carries out the newest of them) before anything is
    // enqueued. Dropping one inside the interval is safe: a redraw re-reads the epoch's current
    // sums when it runs. While combining, the render thread owns redraws, and a `Frame` then
    // only feeds the rate estimate.
    //
    // `Connected`/`Progress`/`Done`/`Failed` are never gated: each is a one-time state change
    // or a cheap bookkeeping update. `DisplayFrame` is gated the same way: its closure decodes
    // the accumulator's latest frame when it runs.
    let wants_gated_redraw = matches!(
        update,
        RemoteUpdate::Frame { .. }
            | RemoteUpdate::Preview { .. }
            | RemoteUpdate::DisplayFrame { .. }
    );
    if wants_gated_redraw && is_combining(render_ctx) {
        if let RemoteUpdate::Frame {
            request_id,
            samples_done,
        } = update
            && let mut orch = lock(state)
            && orch.accepts_update(revision, request_id)
            && let Some(lane) = orch.live_lane.as_mut()
        {
            lane.observe_progress(request_id, samples_done, Instant::now());
        }
        // The render thread draws the combined image and may be parked: tell it that the
        // remote half advanced.
        if matches!(update, RemoteUpdate::Frame { .. }) {
            RenderContext::lock(render_ctx).wake.notify();
        }
        return;
    }

    let job = RemoteRedraw {
        revision,
        update,
        width,
        height,
        chunk_accumulator: Arc::clone(chunk_accumulator),
    };
    if !wants_gated_redraw {
        // A refused one-time update is lost with its event loop; nothing is pending for it.
        let _queued = enqueue_on_ui(ui_weak, render_ctx, state, move || Some(job));
        return;
    }
    let gate = {
        let orch = lock(state);
        let due = redraw_is_due(
            orch.last_redraw_at,
            REMOTE_REDRAW_MIN_INTERVAL,
            Instant::now(),
        );
        if !due {
            return;
        }
        Arc::clone(&orch.redraw_gate)
    };
    let mut enqueue = {
        let gate = Arc::clone(&gate);
        let ui_weak = ui_weak.clone();
        let render_ctx = Arc::clone(render_ctx);
        let state = Arc::clone(state);
        move || {
            let closure_gate = Arc::clone(&gate);
            enqueue_on_ui(&ui_weak, &render_ctx, &state, move || closure_gate.take())
                .map_err(EnqueueError::from)
        }
    };
    if let Some(retry) = gate.post(job, &mut enqueue) {
        retry_in_background(&gate, retry, enqueue);
    }
}

/// Queues a closure on the Slint event loop that carries out the update `job` yields when it
/// runs.
fn enqueue_on_ui(
    ui_weak: &Weak<MainWindow>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &Arc<Mutex<Orchestrator>>,
    job: impl FnOnce() -> Option<RemoteRedraw> + Send + 'static,
) -> Result<(), slint::EventLoopError> {
    let render_ctx = Arc::clone(render_ctx);
    let state = Arc::clone(state);
    ui_weak.upgrade_in_event_loop(move |ui| {
        let Some(job) = job() else {
            return;
        };
        let tick = Tick {
            ui: &ui,
            render_ctx: &render_ctx,
            state: &state,
        };
        land(tick, job, Instant::now());
    })
}

/// The window half of an update: carries `update` out unless it is stale.
pub(super) fn land(tick: Tick<'_>, update: RemoteRedraw, now: Instant) {
    let RemoteRedraw {
        revision,
        update,
        width,
        height,
        chunk_accumulator,
    } = update;
    // By the time the queued closure runs, a later chunk or settle may already be current.
    // An update for anything else is stale and must never drive this orchestrator's state.
    if !lock(tick.state).accepts_update(revision, update.request_id()) {
        return;
    }
    apply_update(
        &UpdateCtx {
            tick,
            now,
            chunk_accumulator: &chunk_accumulator,
            width,
            height,
        },
        update,
    );
}

/// Everything [`apply_update`] needs on the Slint event loop, bundled.
struct UpdateCtx<'a> {
    tick: Tick<'a>,
    now: Instant,
    chunk_accumulator: &'a Arc<Mutex<Accumulator>>,
    width: u32,
    height: u32,
}

/// The handshake of a remote chunk completed: the handoff machine starts remote rendering, and
/// the worker's label, its transfer mode, its HDR-map support and its zoning capability are
/// remembered for the lane and the "served by" line.
fn on_remote_connected(tick: Tick<'_>, info: &pleochroma_net::client::ConnectionInfo) {
    // A no-op for every chunk after the epoch's first (the machine is
    // already `RemoteRendering`).
    let actions = lock(tick.state)
        .handoff
        .handle(HandoffEvent::RemoteStreamStarted);
    apply_actions(&actions, tick.render_ctx, tick.state);
    {
        let mut s = lock(tick.state);
        s.worker_label = backend_label(info.render.as_ref());
        if let Some(lane) = s.live_lane.as_mut() {
            let coordinator = info.render.as_ref().is_some_and(|render| {
                matches!(
                    render.backend,
                    pleochroma_net::messages::Backend::Coordinator { .. }
                )
            });
            lane.set_coordinator_transfer(coordinator);
        }
        s.remote_hdr = Some(info.render.as_ref().is_some_and(|r| r.hdr));
        s.remote_zoning = Some(info.services.zoning);
    }
    announce_answer(tick);
    sync_served_by_to_ui(tick);
}

/// The coordinator has taken the request of the lane's epoch: a Remote Only view stops tracing
/// here and the progress bar shows the coordinator's work. Once per epoch, since the connection
/// reports `Connected` for each chunk.
fn announce_answer(tick: Tick<'_>) {
    let Some(epoch) = lock(tick.state)
        .live_lane
        .as_ref()
        .map(|lane| Arc::clone(lane.epoch()))
    else {
        return;
    };
    {
        let mut ctx = RenderContext::lock(tick.render_ctx);
        let current = ctx
            .live_epoch
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &epoch));
        if !current || ctx.remote.answered {
            return;
        }
        ctx.remote.answered = true;
    }
    super::progress::preparing(tick, epoch.scene_generation(), epoch.target_samples());
}

/// The coordinator has delivered a sample or a picture: the next refusal is told again and the
/// pause after a failure ends.
fn note_delivery(tick: Tick<'_>) {
    let mut s = lock(tick.state);
    s.told_refusal = None;
    s.health.delivered();
}

/// Shows the live view's note of `refusal`, unless the cutter was told about it last.
pub(super) fn tell_refusal(tick: Tick<'_>, refusal: RemoteRefusal) {
    let previous = lock(tick.state).told_refusal.replace(refusal);
    if previous != Some(refusal) {
        tick.ui.message(&refusal.live_note(), MessageKind::Info);
    }
}

/// Carries one current (not stale) update out on the Slint event loop.
fn apply_update(c: &UpdateCtx<'_>, update: RemoteUpdate) {
    let tick = c.tick;
    let (render_ctx, state) = (tick.render_ctx, tick.state);
    if let RemoteUpdate::Frame { samples_done, .. }
    | RemoteUpdate::Progress { samples_done, .. }
    | RemoteUpdate::DisplayFrame { samples_done, .. } = &update
    {
        super::progress::samples(tick, *samples_done);
    }
    let chunk_ended = ends_chunk(&update);

    match update {
        RemoteUpdate::Connected { info, .. } => on_remote_connected(tick, &info),
        RemoteUpdate::Frame {
            request_id,
            samples_done,
        } => {
            tracing::trace!("remote chunk {request_id}: {samples_done} samples done");
            if let Some(lane) = lock(state).live_lane.as_mut() {
                lane.observe_progress(request_id, samples_done, c.now);
            }
            if samples_done > 0 {
                note_delivery(tick);
            }
            // Under Remote Only the render loop reads the epoch too, for its note line.
            RenderContext::lock(render_ctx).wake.notify();
            redraw_from_epoch(tick, c.width, c.height, None, c.now);
        }
        RemoteUpdate::Preview { .. } => {
            let preview = Arc::clone(c.chunk_accumulator);
            redraw_from_epoch(tick, c.width, c.height, Some(preview), c.now);
        }
        RemoteUpdate::Progress {
            request_id,
            samples_done,
            ..
        } => {
            if let Some(lane) = lock(state).live_lane.as_mut() {
                lane.observe_progress(request_id, samples_done, c.now);
            }
        }
        // The remote's graphics card is building its shader cache: show it as the stage.
        // Liveness is already handled by the connection thread (any event restarts its
        // silence clock).
        RemoteUpdate::Preparing { done, total, .. } => {
            super::progress::remote_preparing(tick, done, total);
        }
        RemoteUpdate::Done {
            request_id,
            cancelled,
        } => on_remote_done(c, request_id, cancelled),
        RemoteUpdate::Failed {
            request_id,
            cause,
            message,
        } => on_chunk_failed(tick, request_id, cause, &message, c.now),
        RemoteUpdate::Unsupported {
            request_id,
            message,
        } => {
            if lane_is_display_only(state) {
                on_display_only_refused(tick, &message);
            } else {
                let cause = FailureCause::Down(Down::Request);
                on_chunk_failed(tick, request_id, cause, &message, c.now);
            }
        }
        RemoteUpdate::DisplayFrame {
            request_id,
            samples_done,
        } => {
            tracing::trace!("remote display frame {request_id}: {samples_done} samples");
            if samples_done > 0 {
                note_delivery(tick);
            }
            // Decoded off the UI thread, the latest frame winning.
            submit_display_frame(tick, c.chunk_accumulator, (c.width, c.height), None);
        }
        RemoteUpdate::CapabilityChanged { render, .. } => {
            // A coordinator gained or lost joined workers: keep "served by" true, and
            // its HDR-map support current for the next settle.
            {
                let mut s = lock(state);
                s.worker_label = backend_label(render.as_ref());
                s.remote_hdr = Some(render.as_ref().is_some_and(|r| r.hdr));
                // Only a coordinator re-advertises capacity, and a coordinator never
                // advertises the zoning capability.
                {
                    s.remote_zoning = Some(false);
                }
            }
            sync_served_by_to_ui(tick);
        }
        // Only a `FinalImageRequest` produces one, and the live view never sends it.
        RemoteUpdate::FinalImage { .. } => {}
    }
    // The lane has merged the chunk and may request no other: a parked render loop must
    // see that no further frame comes.
    if chunk_ended {
        RenderContext::lock(render_ctx).wake.notify();
    }
}

/// Whether `update` ends its chunk.
const fn ends_chunk(update: &RemoteUpdate) -> bool {
    matches!(
        update,
        RemoteUpdate::Done { .. } | RemoteUpdate::Failed { .. } | RemoteUpdate::Unsupported { .. }
    )
}

fn lane_is_display_only(state: &Arc<Mutex<Orchestrator>>) -> bool {
    lock(state)
        .live_lane
        .as_ref()
        .is_some_and(LiveLane::is_display_only)
}

/// A chunk's `DONE`. A cancelled one confirms a suspend: a drag or
/// scene-change cancel already abandoned the lane, so `chunk_paused` finds no matching chunk,
/// while a suspend cancel (`poll::suspend_live_remote`) keeps the lane and waits for this
/// confirmation to merge the chunk's valid prefix.
///
/// Otherwise the final display frame may have been coalesced away by the gate. A display-only
/// request needs a valid decoded picture to count as done even if a sample count was reported:
/// without one it is a failed attempt, retried within the bounded budget, and at the end a
/// visible failure that releases the stale hold.
fn on_remote_done(c: &UpdateCtx<'_>, request_id: u32, cancelled: bool) {
    let tick = c.tick;
    if cancelled {
        on_chunk_paused(tick.state, request_id);
        return;
    }
    super::progress::finished(tick, c.chunk_accumulator);
    if lane_is_display_only(tick.state) {
        // The verdict on the last picture comes from the display worker (`land_picture`); the
        // chunk stays in flight until then, so nothing else is requested.
        let size = (c.width, c.height);
        submit_display_frame(tick, c.chunk_accumulator, size, Some(request_id));
        return;
    }
    on_chunk_done(tick, request_id, c.now);
}

/// The remote refused a display-only request (`UNSUPPORTED_REQUEST`: a plain worker).
/// Remember it for this connection, drop the epoch, and let the next poll tick
/// re-dispatch the settled view with full data, with one note.
fn on_display_only_refused(tick: Tick<'_>, message: &str) {
    let (render_ctx, state) = (tick.render_ctx, tick.state);
    let name = {
        let mut s = lock(state);
        s.notices.set(Notice::DisplayOnlyRefused, true);
        s.remote_handle = None;
        s.drop_lane();
        s.coordinator_name()
    };
    RenderContext::lock(render_ctx).release_remote();
    let actions = lock(state).handoff.handle(HandoffEvent::RemoteFailed);
    apply_actions(&actions, render_ctx, state);
    tracing::warn!("the coordinator cannot send finished live frames: {message}");
    tick.ui
        .message(&full_data_instead(&name), MessageKind::Info);
}

/// Requests the epoch's next chunk if [`live_remote_allowed`] (a hidden viewport, a
/// Pause, or a running export just pauses the lane between chunks; `poll::
/// resume_idle_lane` picks it up again once allowed), and finishes the epoch once the
/// lane has nothing left to claim.
pub(super) fn continue_lane(tick: Tick<'_>, now: Instant) {
    if live_remote_allowed(tick.render_ctx) && dispatch_next_chunk(tick, now) {
        return;
    }
    let finished = lock(tick.state)
        .live_lane
        .as_ref()
        .is_some_and(LiveLane::is_finished);
    if finished {
        finish_epoch(tick, now);
    }
}

/// A chunk's `DONE` (not cancelled), already merged into the epoch by the connection thread:
/// take note of it, then continue the lane.
pub(super) fn on_chunk_done(tick: Tick<'_>, request_id: u32, now: Instant) {
    let outcome = {
        let mut s = lock(tick.state);
        let Some(lane) = s.live_lane.as_mut() else {
            return;
        };
        let outcome = lane.chunk_done(request_id, now);
        drop(s);
        outcome
    };
    let Some(outcome) = outcome else {
        return;
    };
    lock(tick.state).remote_handle = None;
    match outcome {
        // A DONE that merged no sample was counted as a failed attempt by the lane.
        DoneOutcome::Empty(verdict) => apply_failure_verdict(
            tick,
            verdict,
            request_id,
            FailureCause::Down(Down::Request),
            "the remote finished without a sample",
            now,
        ),
        DoneOutcome::Merged(end) => {
            if end.done > 0 {
                note_delivery(tick);
            }
            continue_lane(tick, now);
        }
    }
}

/// Confirms the cancellation of the in-flight chunk `request_id` after a suspend.
///
/// The cancellation is `RemoteUpdate::Done{cancelled: true}`, requested by
/// `poll::suspend_live_remote`. Merges the chunk's valid
/// prefix via `LiveLane::chunk_paused`, counting neither a failure nor a rate sample: the
/// worker was cut off, not slow or broken. Does not call [`continue_lane`]: the lane stays
/// idle until `poll::resume_idle_lane` sees `live_remote_allowed` again. A no-op when
/// `request_id` is not the lane's in-flight chunk.
fn on_chunk_paused(state: &Arc<Mutex<Orchestrator>>, request_id: u32) {
    let merged = lock(state)
        .live_lane
        .as_mut()
        .and_then(|lane| lane.chunk_paused(request_id));
    if merged.is_none() {
        return;
    }
    lock(state).remote_handle = None;
}

/// Handles a failed chunk: worker error, transport error or liveness timeout.
///
/// A refusal, or a coordinator without a computer that renders, ends the lane at once; any other
/// failure is tried again as often as the lane allows. [`give_up`] says what is left behind.
pub(super) fn on_chunk_failed(
    tick: Tick<'_>,
    request_id: u32,
    cause: FailureCause,
    message: &str,
    now: Instant,
) {
    match cause {
        FailureCause::Refused(_) | FailureCause::Down(Down::NoCapacity) => {
            let refused = lock(tick.state)
                .live_lane
                .as_mut()
                .is_some_and(|lane| lane.refuse(request_id));
            lock(tick.state).remote_handle = None;
            if refused {
                tracing::warn!("remote chunk {request_id} was refused ({message})");
                give_up(tick, cause, now);
            }
        }
        FailureCause::Down(Down::NoAnswer | Down::Request) => {
            let verdict = lock(tick.state)
                .live_lane
                .as_mut()
                .and_then(|lane| lane.chunk_failed(request_id));
            lock(tick.state).remote_handle = None;
            if let Some(verdict) = verdict {
                apply_failure_verdict(tick, verdict, request_id, cause, message, now);
            }
        }
    }
    // The chunk's samples went back to the local tracer, also when this runs outside
    // `apply_update`.
    RenderContext::lock(tick.render_ctx).wake.notify();
}

/// Carries out the lane's verdict on a failed attempt (a failed chunk or an empty `DONE`).
fn apply_failure_verdict(
    tick: Tick<'_>,
    verdict: ChunkVerdict,
    request_id: u32,
    cause: FailureCause,
    message: &str,
    now: Instant,
) {
    match verdict {
        ChunkVerdict::Continue => {
            tracing::warn!("remote chunk {request_id} failed ({message}); retrying");
            continue_lane(tick, now);
        }
        ChunkVerdict::GaveUp => {
            tracing::warn!("remote chunk {request_id} failed ({message})");
            give_up(tick, cause, now);
        }
    }
}

/// Ends the remote work of the lane's epoch. The scene is recorded as staying on this computer
/// (see `decisions::should_redispatch`), so only a change of scene, mode or endpoint starts an
/// epoch that may try again. While combining, the lane and epoch stay and this computer finishes
/// the picture; otherwise the epoch is released. A refusal is told as such; an outage pauses the
/// coordinator and is told when it is news.
pub(super) fn give_up(tick: Tick<'_>, cause: FailureCause, now: Instant) {
    let (render_ctx, state) = (tick.render_ctx, tick.state);
    let mode = RenderContext::lock(render_ctx).live_compute_target;
    {
        let mut s = lock(state);
        let key = s.live_lane.as_ref().map(|lane| DispatchKey {
            endpoint_revision: s.endpoint_revision,
            scene_generation: lane.epoch().scene_generation(),
            mode,
        });
        s.local_for = key;
    }
    let actions = lock(state).handoff.handle(HandoffEvent::RemoteFailed);
    apply_actions(&actions, render_ctx, state);
    let news = match cause {
        FailureCause::Down(down) => lock(state).health.gave_up(down, now),
        FailureCause::Refused(_) => false,
    };
    let combining = is_combining(render_ctx);
    if !combining {
        lock(state).drop_lane();
        RenderContext::lock(render_ctx).release_failed_remote();
    }
    match cause {
        FailureCause::Refused(refusal) => tell_refusal(tick, refusal),
        FailureCause::Down(down) if news => {
            let name = lock(state).coordinator_name();
            let kind = if combining {
                MessageKind::Info
            } else {
                MessageKind::Warning
            };
            tick.ui.message(&cannot_help(&name, down), kind);
        }
        FailureCause::Down(_) => {}
    }
}

/// The lane claimed and finished everything it could: show the final remote image
/// (`RemoteOnly`) and tell the handoff machine the remote render is done.
/// `ctx.remote.active` is deliberately NOT cleared -- the settled image keeps
/// combining (and, in `RemoteOnly`, local stays paused) until a real invalidation.
fn finish_epoch(tick: Tick<'_>, now: Instant) {
    let (render_ctx, state) = (tick.render_ctx, tick.state);
    let Some((width, height)) = lock(state)
        .live_lane
        .as_ref()
        .map(|lane| lane.epoch().dimensions())
    else {
        return;
    };
    redraw_from_epoch(tick, width, height, None, now);
    let actions = lock(state).handoff.handle(HandoffEvent::RemoteDone);
    apply_actions(&actions, render_ctx, state);
    sync_served_by_to_ui(tick);
    lock(state).remote_handle = None;
}

/// The scene generation a remote image of `epoch` is presented for: the one the epoch was
/// dispatched with, stamped at submission. The remote path records its frame as the traced
/// picture on screen under this number ([`push_image`]), the same arrangement lookup the local
/// path uses, so it never labels an old image with newer geometry.
pub(super) const fn remote_frame_generation(epoch: &LiveEpoch) -> u64 {
    epoch.scene_generation()
}

/// Shows `pixels` as the viewport's rendered image, through
/// [`TickUi::picture`](super::ui::TickUi::picture).
///
/// `generation` is the scene generation the frame was produced for. The optical overlay gates
/// itself on the recorded stamp (`optical_overlay::displayed`).
///
/// The frame is also recorded as the traced picture on screen, with the arrangement of its own
/// scene generation, exactly as the local path does (`solid_sink::note_traced_frame`):
/// a remote frame shown while the local tracer is off no longer leaves the traced record of an
/// older image behind.
pub(super) fn push_image(tick: Tick<'_>, generation: u64, pixels: Pixels) {
    // A frame older than the newest one on screen, from either path, is not shown.
    tick.ui
        .picture(tick.render_ctx, RemotePicture { generation, pixels });
}

#[cfg(test)]
mod tests;
