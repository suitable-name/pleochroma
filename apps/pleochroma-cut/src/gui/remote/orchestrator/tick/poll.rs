//! The repeating timer tick ([`setup_remote_rendering`]/[`poll_tick`]) of the orchestrator.
//!
//! It watches `RenderContext`'s camera/light pose, feeds `bridge::remote::handoff::HandoffMachine`,
//! and carries out the actions it returns ([`apply_actions`]). A settle first reads the scene
//! (`super::settle`), and `super::dispatch::dispatch_or_recover` starts the epoch when it has
//! landed. See this group's own `mod.rs` doc comment.

use super::{
    health::CoordinatorHealth,
    decisions::{
        LiveRemoteAllowedInputs, RedispatchCondition, RedispatchInputs, drag_held_effective,
        live_remote_may_run, pose_settle_due, served_by_label, should_redispatch,
    },
    dispatch::{prepare_connection, start_guide_prepass},
    display_frame::hand_decode,
    redraw::{hand_redraw, redraw_from_epoch},
    settle::{ask_for_scene, asks_coordinator, present_key, stay_local},
    state::{DispatchKey, Orchestrator, current_drag_held, current_pose, lock},
    ui::Tick,
    update::{continue_lane, give_up},
};
use crate::{
    MainWindow,
    bridge::{
        remote::{
            handoff::{HandoffAction, HandoffEvent, HandoffMachine, HandoffState},
            live_lane::{ChunkVerdict, LiveLane},
            remote_render::{Down, FailureCause, RemoteConnectionHandle},
        },
        render_thread::RenderContext,
    },
    gui::messages::MessageKind,
    settings::{LiveComputeTarget, RemoteEndpoint, SettingsPersister},
};
use slint::ComponentHandle;
use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

/// How long the scene must stay unchanged before `maybe_redispatch` starts a fresh
/// epoch (the edit-burst debounce). NOT the pose settle -- that is
/// [`POSE_SETTLE_DEBOUNCE`]; see `bridge::remote::handoff`'s module docs on what
/// "settled" means.
pub(super) const SETTLE_DEBOUNCE: Duration = Duration::from_millis(600);
/// How long the pose must stay unchanged after the last change or button release before
/// the view settles (full resolution, remote handoff). A held button blocks the settle
/// outright (`decisions::pose_settle_due`), so this can be short. Counts from the release
/// edge ([`observe_drag_edge`]) or, for a wheel zoom, from the last tick.
const POSE_SETTLE_DEBOUNCE: Duration = Duration::from_millis(250);
/// A held-button flag with no pose change for this long is treated as released --
/// bounds the cost of a release event that never reached the viewport
/// (`decisions::drag_held_effective`).
const DRAG_HELD_WATCHDOG: Duration = Duration::from_secs(20);
/// How often the orchestrator timer below polls `RenderContext`'s camera/light pose
/// for a change. Independent of the debounces -- this is a poll granularity, not
/// a debounce itself.
const POLL_INTERVAL_MS: u64 = 100;

/// Handle to the orchestrator's live state, returned by [`setup_remote_rendering`] with its timer.
///
/// `gui::remote::worker_callbacks`' denoise toggle uses it to force a `RemoteOnly` redisplay
/// ([`Self::request_redisplay`]) without exposing `Orchestrator` itself.
#[derive(Clone)]
pub struct RemoteOrchestratorHandle(pub(super) Arc<Mutex<Orchestrator>>);

impl RemoteOrchestratorHandle {
    /// Redraws the settled epoch's accumulated image. This is the `RemoteOnly` counterpart of
    /// `RenderContext::redisplay_requested`: `RemoteOnly` suspends the render thread's loop,
    /// so the redraw must reach the display directly. Safe to call in any mode; it does
    /// nothing while combining or with no live lane.
    pub fn request_redisplay(&self, ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
        let Some((width, height)) = lock(&self.0)
            .live_lane
            .as_ref()
            .map(|lane| lane.epoch().dimensions())
        else {
            return;
        };
        let tick = Tick {
            ui,
            render_ctx,
            state: &self.0,
        };
        redraw_from_epoch(tick, width, height, None, Instant::now());
    }

    /// The coordinator at `address` with the certificates in `cert_dir` answered outside the
    /// live view; `renders` says whether it can render now. Ignored unless it is the configured
    /// one.
    pub(in crate::gui::remote) fn reached(&self, address: &str, cert_dir: &str, renders: bool) {
        let mut s = lock(&self.0);
        let configured = s.settings.remote_snapshot().1.is_some_and(|endpoint| {
            endpoint.connection.address == address && endpoint.connection.cert_dir == cert_dir
        });
        if configured {
            s.health.reached(renders);
        }
    }

    pub(in crate::gui::remote) fn sync_endpoint(
        &self,
        ui: &MainWindow,
        render_ctx: &Arc<Mutex<RenderContext>>,
    ) {
        let settings = Arc::clone(&lock(&self.0).settings);
        let (revision, endpoint) = settings.remote_snapshot();
        let tick = Tick {
            ui,
            render_ctx,
            state: &self.0,
        };
        sync_endpoint(tick, revision, endpoint.as_ref());
    }
}

/// Wires up the preview-then-handoff orchestrator.
///
/// A repeating `slint::Timer` polls
/// `render_ctx`'s camera/light pose, feeds `bridge::remote::handoff::HandoffMachine`, and
/// dispatches to `bridge::remote::remote_render` when the machine decides to hand off.
/// Returns the `slint::Timer`, which the caller (`build_main_window`) must keep alive for the
/// life of the window: a dropped `Timer` stops firing. Also returns a
/// [`RemoteOrchestratorHandle`] onto the same state, for `gui::remote::worker_callbacks`.
#[must_use]
pub fn setup_remote_rendering(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) -> (slint::Timer, RemoteOrchestratorHandle) {
    let state = Arc::new(Mutex::new(Orchestrator::new(render_ctx, settings_store)));
    let handle = RemoteOrchestratorHandle(state.clone());
    let timer = slint::Timer::default();
    let ui_weak = ui.as_weak();
    let render_ctx_poll = render_ctx.clone();
    let settings_store_poll = settings_store.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(POLL_INTERVAL_MS),
        move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let tick = Tick {
                ui: &ui,
                render_ctx: &render_ctx_poll,
                state: &state,
            };
            poll_tick(tick, &settings_store_poll, Instant::now());
        },
    );
    (timer, handle)
}

pub(super) fn poll_tick(tick: Tick<'_>, settings_store: &Arc<SettingsPersister>, now: Instant) {
    let (render_ctx, state) = (tick.render_ctx, tick.state);
    let (revision, endpoint) = settings_store.remote_snapshot();
    sync_endpoint(tick, revision, endpoint.as_ref());
    replace_dead_connection(tick, endpoint.as_ref(), now);
    // Checked first, before the drag branch below can `return` early -- a Pause or an
    // export starting mid-drag must suspend the live remote lane right away rather than
    // wait for the drag to end. See `update_live_remote_suspension`'s own doc comment.
    super::progress::sync_availability(tick, endpoint.is_some());
    let remote_allowed = update_live_remote_suspension(render_ctx, state);

    let pose = current_pose(render_ctx);
    let held_raw = observe_drag_edge(render_ctx, state, now);
    let changed = pose != lock(state).last_pose;

    if changed {
        lock(state).last_pose = pose;
        lock(state).last_change_at = now;
        let actions = lock(state).handoff.handle(HandoffEvent::OrientationChanged);
        apply_actions(&actions, render_ctx, state);
        // Also on a moving tick: a released epoch takes its lane with it at once.
        reconcile_lane_with_ctx(render_ctx, state);
        // A moved camera ends with a local picture, a kept one included.
        super::target::let_picture_go(tick);
        sync_served_by_to_ui(tick);
        sync_camera_moving_to_ctx(render_ctx, state);
        tell_refused_thread(tick);
        return;
    }

    // `Cancelled` settles like `Previewing`: one discrete wheel step or click while a dispatch
    // was pending leaves it there with no further pose event to restart from.
    let (previewing, quiet_for) = {
        let s = lock(state);
        (
            matches!(
                s.handoff.state(),
                HandoffState::Previewing | HandoffState::Cancelled
            ),
            now.saturating_duration_since(s.last_change_at),
        )
    };
    // A held button keeps the machine in `Previewing` (so `holds.camera_moving` and the reduced
    // preview resolution persist however long the pointer rests), unless the flag has
    // outlived `DRAG_HELD_WATCHDOG` with no pose change -- a lost release.
    let held = drag_held_effective(held_raw, quiet_for, DRAG_HELD_WATCHDOG);
    // The settle ends the camera motion for the whole app, also while Pause, an export or a
    // hidden picture keeps the coordinator out. `maybe_redispatch` starts the epoch when it is
    // allowed again.
    if pose_settle_due(previewing, held, quiet_for, POSE_SETTLE_DEBOUNCE) {
        settle(tick, endpoint.as_ref(), remote_allowed, now);
    }
    // Synced every tick: `Previewing` can persist unchanged while a drag continues.
    sync_camera_moving_to_ctx(render_ctx, state);
    super::target::sync_target(tick, remote_allowed, now);
    reconcile_lane_with_ctx(render_ctx, state);
    retry_owed(tick, now);
    if remote_allowed {
        resume_idle_lane(tick, now);
    }
    maybe_redispatch(tick, endpoint.as_ref(), held, now);
    reconcile_served_by_after_release(tick);
    // The "served by" indicator also depends on state no handoff event reports (the
    // live epoch's remote contribution in `Both`), so it is refreshed every tick.
    sync_served_by_to_ui(tick);
    tell_refused_thread(tick);
}

/// Hands what was refused a thread to its door again, and tries a refused denoise pass once
/// its wait is over. What is refused again is kept again.
pub(super) fn retry_owed(tick: Tick<'_>, now: Instant) {
    let (redraw, decode, denoise_due) = {
        let mut s = lock(tick.state);
        let due = s.denoise_after.is_some_and(|after| now >= after);
        if due {
            s.denoise_after = None;
        }
        (s.owed_redraw.take(), s.owed_decode.take(), due)
    };
    if let Some(mut job) = redraw {
        job.at = now;
        hand_redraw(tick, job);
    }
    if let Some(job) = decode {
        hand_decode(tick, job);
    }
    if denoise_due {
        retry_denoise(tick, now);
    }
}

/// Starts the guide prepass of the lane's view again when its guides are neither there nor
/// coming, and redraws the epoch once, which starts the pass that is due.
fn retry_denoise(tick: Tick<'_>, now: Instant) {
    let (size, unguided) = {
        let s = lock(tick.state);
        let Some(size) = s.live_lane.as_ref().map(|lane| lane.epoch().dimensions()) else {
            return;
        };
        let unguided = s.lane_view.clone().filter(|view| {
            s.pending_guide_gen.is_none()
                && s.ready_guides
                    .as_ref()
                    .is_none_or(|ready| ready.key != view.picture().key)
        });
        drop(s);
        (size, unguided)
    };
    if let Some(view) = unguided {
        start_guide_prepass(tick, &view, now);
    }
    redraw_from_epoch(tick, size.0, size.1, None, now);
}

/// Shows the sentence about a refused thread, once for the epoch of the present lane. Without
/// a lane it is dropped.
pub(super) fn tell_refused_thread(tick: Tick<'_>) {
    let sentence = {
        let mut s = lock(tick.state);
        let Some(sentence) = s.refused_thread.take() else {
            return;
        };
        let Some(epoch) = s
            .live_lane
            .as_ref()
            .map(|lane| Arc::downgrade(lane.epoch()))
        else {
            return;
        };
        s.told_for = epoch;
        sentence
    };
    tick.ui.message(&sentence, MessageKind::Warning);
}

/// Settles the view and, when the live remote may run, decides whether the coordinator is
/// asked for it.
fn settle(tick: Tick<'_>, endpoint: Option<&RemoteEndpoint>, remote_allowed: bool, now: Instant) {
    // `LocalOnly`, no configured worker, a paused coordinator and a scene remote may not render
    // all count as "no worker" here, the one place `HandoffMachine` learns whether a worker is
    // available. A settle that is not allowed decides nothing about the scene.
    let answer = remote_allowed.then(|| asks_coordinator(tick, endpoint, now));
    let actions = lock(tick.state)
        .handoff
        .handle(HandoffEvent::SettleElapsed {
            worker_available: matches!(answer, Some(Ok(_))),
        });
    apply_actions(&actions, tick.render_ctx, tick.state);
    match answer {
        Some(Ok(endpoint)) => ask_for_scene(tick, endpoint, now),
        Some(Err(stay)) => stay_local(tick, present_key(tick), stay),
        None => {}
    }
}

/// Reads `Holds::view_held` and tracks its held-to-released edge: on that
/// edge `last_change_at` restarts, so the settle debounce
/// ([`POSE_SETTLE_DEBOUNCE`]) counts from the release rather than from the last pose
/// change made while the button was down. Returns the raw flag (the watchdog is applied
/// by the caller via `decisions::drag_held_effective`).
fn observe_drag_edge(
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &Arc<Mutex<Orchestrator>>,
    now: Instant,
) -> bool {
    let held_raw = current_drag_held(render_ctx);
    let was_held = std::mem::replace(&mut lock(state).drag_was_held, held_raw);
    if was_held && !held_raw {
        lock(state).last_change_at = now;
    }
    held_raw
}

/// Whether the live remote lane may transmit anything right now -- the lock-reading
/// wrapper around the pure `decisions::live_remote_may_run`. Read fresh every poll
/// tick and by `update::continue_lane` (gating the next chunk), so a Pause, an export
/// starting/finishing, or a tab-visibility change always applies on the very next
/// check, never stale by more than one [`POLL_INTERVAL_MS`].
#[must_use]
pub(super) fn live_remote_allowed(render_ctx: &Arc<Mutex<RenderContext>>) -> bool {
    let ctx = RenderContext::lock(render_ctx);
    crate::bridge::render_thread::remote_allowed(ctx.engine)
        && live_remote_may_run(LiveRemoteAllowedInputs {
            tab_visible: ctx.suspend.tab_visible,
            paused: ctx.effective_paused(),
            export_active: ctx.export_active(),
        })
}

/// Tracks the `true -> false` edge of [`live_remote_allowed`] and suspends the live
/// remote lane exactly on that edge (see [`suspend_live_remote`]) -- called once at the
/// very top of every tick, before [`poll_tick`]'s drag/settle branches, so a Pause or an
/// export starting mid-drag is still caught immediately rather than only once the drag
/// ends. Returns the freshly computed value, so callers needn't lock `render_ctx` again
/// for the same tick.
///
/// The reverse edge (`false -> true`) needs no action here: [`resume_idle_lane`] and
/// [`maybe_redispatch`] already re-evaluate on every tick and pick things back up on
/// their own once this is true again.
#[must_use]
fn update_live_remote_suspension(
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &Arc<Mutex<Orchestrator>>,
) -> bool {
    let allowed = live_remote_allowed(render_ctx);
    let was_allowed = std::mem::replace(&mut lock(state).live_remote_was_allowed, allowed);
    if was_allowed && !allowed {
        suspend_live_remote(render_ctx, state);
    }
    allowed
}

/// Suspends the live remote lane the instant [`live_remote_allowed`] turns `false` (a
/// Pause, an export/batch job starting, or the tab becoming invisible):
///
/// - a display-only lane whose request is still running is abandoned: the request covers the
///   whole budget and cannot be continued. `maybe_redispatch` starts a fresh one once allowed.
/// - a finished lane of either kind keeps its picture.
/// - an accumulating lane only has its in-flight chunk cancelled on the wire. The lane and
///   epoch stay in place. The confirmed cancellation (`update::on_chunk_paused`) merges the
///   chunk's valid prefix through `LiveLane::chunk_paused` without counting a failure, and
///   the lane waits idle for [`resume_idle_lane`].
///
/// A no-op when no lane is live (nothing dispatched yet, or the previous release
/// already cleared it).
fn suspend_live_remote(render_ctx: &Arc<Mutex<RenderContext>>, state: &Arc<Mutex<Orchestrator>>) {
    let Some((display_only, finished)) = lock(state)
        .live_lane
        .as_ref()
        .map(|lane| (lane.is_display_only(), lane.is_finished()))
    else {
        return;
    };
    if finished {
        return;
    }
    if display_only {
        apply_actions(
            &[
                HandoffAction::SendCancelToWorker,
                HandoffAction::DiscardRemotePartial,
            ],
            render_ctx,
            state,
        );
        if matches!(
            lock(state).handoff.state(),
            HandoffState::Settling | HandoffState::RemoteRendering
        ) {
            let actions = lock(state).handoff.handle(HandoffEvent::RemoteFailed);
            apply_actions(&actions, render_ctx, state);
        }
    } else {
        apply_actions(&[HandoffAction::SendCancelToWorker], render_ctx, state);
    }
}

/// Starts a fresh epoch for a settled view whose previous one was released by
/// something other than a drag -- a scene or settings change, a live-compute-target
/// change, or the render loop's scene-identity check -- once the scene has been stable
/// for [`SETTLE_DEBOUNCE`] (see `decisions::should_redispatch`), without waiting for
/// the next drag and settle. The same dispatch decision as a settle applies afterwards
/// (compute target, configured worker, HDR guard); an epoch whose lane gave up is
/// never retried for the same scene and mode. Blocked while `drag_held` (a mouse button
/// is down for an orbit or light drag): the next move would cancel the new epoch.
fn maybe_redispatch(
    tick: Tick<'_>,
    endpoint: Option<&RemoteEndpoint>,
    drag_held: bool,
    now: Instant,
) {
    let (render_ctx, state) = (tick.render_ctx, tick.state);
    let (generation, tab_visible, suspended, ctx_epoch, mode) = {
        let mut ctx = RenderContext::lock(render_ctx);
        (
            ctx.scene_generation(),
            ctx.suspend.tab_visible,
            ctx.effective_paused() || ctx.export_active(),
            ctx.live_epoch.clone(),
            ctx.live_compute_target,
        )
    };
    if matches!(mode, LiveComputeTarget::LocalOnly) {
        return;
    }
    let inputs = {
        let mut s = lock(state);
        if s.scene_seen.0 != generation {
            s.scene_seen = (generation, now);
        }
        RedispatchInputs::NONE
            .with(
                RedispatchCondition::HandoffIdle,
                matches!(s.handoff.state(), HandoffState::Idle),
            )
            .with(RedispatchCondition::TabVisible, tab_visible)
            .with(
                RedispatchCondition::EpochLive,
                (ctx_epoch.is_some() && !s.keeps(ctx_epoch.as_ref())) || s.live_lane.is_some(),
            )
            .with(
                RedispatchCondition::SceneStable,
                now.saturating_duration_since(s.scene_seen.1) >= SETTLE_DEBOUNCE,
            )
            .with(
                RedispatchCondition::StaysLocal,
                s.local_for
                    == Some(DispatchKey {
                        endpoint_revision: s.endpoint_revision,
                        scene_generation: generation,
                        mode,
                    }),
            )
            .with(RedispatchCondition::Suspended, suspended)
            .with(RedispatchCondition::DragHeld, drag_held)
    };
    // A dispatch blocked by a cause that may clear backs off instead of retrying every tick.
    let cause = (generation, lock(state).endpoint_revision);
    if !should_redispatch(inputs) || !lock(state).dispatch_backoff.ready(cause, now) {
        return;
    }
    match asks_coordinator(tick, endpoint, now) {
        Ok(endpoint) => {
            let actions = lock(state).handoff.handle(HandoffEvent::Redispatch);
            apply_actions(&actions, render_ctx, state);
            ask_for_scene(tick, endpoint, now);
        }
        Err(stay) => stay_local(tick, present_key(tick), stay),
    }
}

/// Invalidate endpoint state before any refusal, retry or queued chunk can be used.
fn sync_endpoint(tick: Tick<'_>, revision: u64, endpoint: Option<&RemoteEndpoint>) {
    if invalidate_endpoint(tick.render_ctx, tick.state, revision) {
        tick.ui.endpoint_changed(endpoint);
        sync_served_by_to_ui(tick);
    }
}

fn invalidate_endpoint(
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &Arc<Mutex<Orchestrator>>,
    revision: u64,
) -> bool {
    let had_lane = {
        let mut s = lock(state);
        if revision == s.endpoint_revision {
            return false;
        }
        s.endpoint_revision = revision;
        s.current_request_id = None;
        s.local_for = None;
        s.reading = None;
        s.health = CoordinatorHealth::default();
        s.told_refusal = None;
        s.remote_hdr = None;
        s.remote_zoning = None;
        s.notices.clear();
        s.worker_label.clear();
        if s.handoff.state() != HandoffState::Previewing {
            s.handoff = HandoffMachine::new();
        }
        s.live_lane.is_some() || s.remote_handle.is_some()
    };
    let had_epoch = {
        let ctx = RenderContext::lock(render_ctx);
        ctx.remote.active || ctx.live_epoch.is_some()
    };
    if had_lane || had_epoch {
        apply_actions(
            &[
                HandoffAction::SendCancelToWorker,
                HandoffAction::DiscardRemotePartial,
            ],
            render_ctx,
            state,
        );
    }
    lock(state).remote_connection = None;
    true
}

/// A connection whose thread ended answers nothing more, so the tick looks at it: the chunk it
/// was serving is claimed again on a new connection, and a lane with work left gets one. A chunk
/// whose end was merged is noted by its update. An endpoint that changed meanwhile is left to
/// [`sync_endpoint`].
fn replace_dead_connection(tick: Tick<'_>, endpoint: Option<&RemoteEndpoint>, now: Instant) {
    let (lost, unfinished) = {
        let mut s = lock(tick.state);
        if s
            .remote_connection
            .as_ref()
            .is_none_or(RemoteConnectionHandle::is_open)
            || s.settings.remote_revision() != s.endpoint_revision
        {
            return;
        }
        s.remote_connection = None;
        s.remote_handle = None;
        let lost = s.live_lane.as_mut().and_then(LiveLane::lose_chunk);
        let unfinished = s.live_lane.as_ref().is_some_and(|lane| !lane.is_finished());
        drop(s);
        (lost, unfinished)
    };
    tracing::warn!("the live connection ended");
    if lost.is_some() {
        // The chunk's samples went back to the cursor.
        RenderContext::lock(tick.render_ctx).wake.notify();
    }
    let no_answer = FailureCause::Down(Down::NoAnswer);
    if lost == Some(ChunkVerdict::GaveUp) {
        give_up(tick, no_answer, now);
        return;
    }
    let Some(endpoint) = endpoint.filter(|_| unfinished) else {
        return;
    };
    if let Err(error) = prepare_connection(tick, endpoint.connection.clone()) {
        tracing::warn!("the live connection could not be started again: {error}");
        give_up(tick, no_answer, now);
    } else if lost.is_some() {
        continue_lane(tick, now);
    }
}

/// Drops the lane once `RenderContext::live_epoch` does not hold its epoch. The render
/// loop releases the epoch on a scene change or a scene-identity mismatch
/// (`resolve_remote_ownership`, `live_split::epoch_scene_mismatch`), and a live-compute-target
/// change does the same. The chunk still on the wire is cancelled, since its samples belong
/// to a dead epoch, and a remote attempt the handoff machine still thinks is running ends.
/// [`maybe_redispatch`] starts a fresh epoch once the scene is stable. A no-op otherwise.
fn reconcile_lane_with_ctx(
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &Arc<Mutex<Orchestrator>>,
) {
    let ctx_epoch = RenderContext::lock(render_ctx).live_epoch.clone();
    let mut s = lock(state);
    let released = s.live_lane.as_ref().is_some_and(|lane| {
        ctx_epoch
            .as_ref()
            .is_none_or(|epoch| !Arc::ptr_eq(epoch, lane.epoch()))
    });
    if !released {
        return;
    }
    if let Some(handle) = s.remote_handle.take() {
        handle.cancel();
    }
    s.drop_lane();
    // While a scene is being read the lane is an older one; its end says nothing about the
    // attempt that is starting.
    if s.reading.is_none()
        && matches!(
            s.handoff.state(),
            HandoffState::Settling | HandoffState::RemoteRendering
        )
    {
        s.handoff.handle(HandoffEvent::RemoteFailed);
    }
}

/// A hidden viewport, a Pause, or a running export pauses the lane between chunks
/// rather than discarding the epoch (the render thread keeps its own accumulation
/// while suspended, so nothing is lost); once [`live_remote_allowed`] again, the next
/// chunk is requested -- or the epoch finishes, if nothing is left to claim.
fn resume_idle_lane(tick: Tick<'_>, now: Instant) {
    let idle = lock(tick.state)
        .live_lane
        .as_ref()
        .is_some_and(LiveLane::is_idle);
    if idle {
        continue_lane(tick, now);
    }
}

/// The render loop can clear `ctx.remote.active` on its own (`resolve_remote_ownership`)
/// when a non-drag scene change (material, lighting, quality) arrives while a remote image
/// is shown. A drag reports that through a handoff event; a non-drag change does not. So
/// when `served_by()` is `Remote` but `remote.active` is cleared, this feeds
/// `HandoffEvent::SceneInvalidated`, so the "served by remote" indicator does not claim a
/// local image. A no-op on every other tick.
fn reconcile_served_by_after_release(tick: Tick<'_>) {
    let still_remote_active = RenderContext::lock(tick.render_ctx).remote.active;
    if still_remote_active {
        return;
    }
    let served_by_remote = matches!(
        lock(tick.state).handoff.served_by(),
        crate::bridge::remote::handoff::ImageSource::Remote
    );
    if served_by_remote {
        lock(tick.state)
            .handoff
            .handle(HandoffEvent::SceneInvalidated);
        sync_served_by_to_ui(tick);
    }
}

/// Mirrors `HandoffMachine::state() == Previewing` onto `RenderContext::holds.camera_moving`,
/// the single source of truth for "is the camera currently moving" shared by both the
/// remote handoff and the local preview-then-settle feature.
fn sync_camera_moving_to_ctx(
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &Arc<Mutex<Orchestrator>>,
) {
    let moving = matches!(lock(state).handoff.state(), HandoffState::Previewing);
    RenderContext::lock(render_ctx).holds.camera_moving = moving;
}

/// Pushes "which backend served the current image" to the worker-list panel
/// (`TickUi::served_by`), as decided by `decisions::served_by_label`: in `Both` a combined "Local + Remote (...)" label
/// whenever the live epoch holds remote samples (and it stays that way after the lane
/// finishes); in `RemoteOnly` the worker once `HandoffMachine::served_by` says so.
/// Called after every `HandoffMachine::handle` call that could change it and once per
/// poll tick; the window writes a property only when its value actually changes.
pub(super) fn sync_served_by_to_ui(tick: Tick<'_>) {
    let (mode, epoch) = {
        let ctx = RenderContext::lock(tick.render_ctx);
        let epoch = ctx.remote.active.then(|| ctx.live_epoch.clone()).flatten();
        // Effective: a final-picture `Both` epoch is labelled as remote-only.
        (ctx.effective_live_target(), epoch)
    };
    let combined_remote_samples = epoch.map_or(0, |epoch| epoch.remote_done());
    let (handoff_says_remote, worker_label) = {
        let s = lock(tick.state);
        (
            matches!(
                s.handoff.served_by(),
                crate::bridge::remote::handoff::ImageSource::Remote
            ),
            s.worker_label.clone(),
        )
    };
    let label = served_by_label(
        mode,
        handoff_says_remote,
        combined_remote_samples,
        &worker_label,
    );
    tick.ui.served_by(label.as_deref());
}

/// Carries out the [`HandoffAction`]s a `HandoffMachine::handle` call returned, against
/// the real `RenderContext` and the orchestrator's own remote lane/epoch state.
/// Leaves out [`HandoffAction::DiscardLocalPreview`] and
/// [`HandoffAction::SendRenderRequestToWorker`], which `super::dispatch::dispatch_or_recover`
/// carries out once the scene is read -- only the discard/cancel side effects happen here.
pub(super) fn apply_actions(
    actions: &[HandoffAction],
    render_ctx: &Arc<Mutex<RenderContext>>,
    state: &Arc<Mutex<Orchestrator>>,
) {
    for action in actions {
        match action {
            // `DiscardLocalPreview` and `SendRenderRequestToWorker` always fire together
            // and are both handled by `super::dispatch::dispatch_or_recover`, which
            // `settle::land_scene` calls once the scene is read. The epoch it starts sets
            // `remote.active`, `dirty` and the fresh epoch in one locked mutation with the
            // discard and the dispatch.
            HandoffAction::DiscardLocalPreview | HandoffAction::SendRenderRequestToWorker => {}
            HandoffAction::SendCancelToWorker => {
                if let Some(handle) = &lock(state).remote_handle {
                    handle.cancel();
                }
            }
            HandoffAction::DiscardRemotePartial => {
                let mut s = lock(state);
                s.remote_handle = None;
                // Abandon the epoch's lane: its in-flight chunk is never merged, and
                // nothing of this epoch is ever summed into the next one. The background
                // denoise pass of its picture goes with it.
                s.drop_lane();
                // The pose that made this render's guides valid is gone too -- abandon
                // whatever prepass was still running for it (see
                // `PendingGuideGeneration`'s doc comment).
                if let Some(pending) = s.pending_guide_gen.take() {
                    pending.cancel.store(true, Ordering::Relaxed);
                }
                drop(s);
                // `remote.active`, the epoch (cursor, remote sums, in-flight chunk) and
                // a `dirty` restart, all in one locked mutation -- the cancelled epoch's
                // contribution must never keep being folded into the fresh local
                // preview that is about to start.
                RenderContext::lock(render_ctx).release_remote();
            }
        }
    }
}

#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
mod endpoint_tests;
#[cfg(test)]
mod suspend_tests;
