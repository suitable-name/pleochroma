//! [`Orchestrator`]'s own state.
//!
//! It holds the pose snapshot compared every poll tick
//! ([`Pose`]/[`current_pose`]), and the [`lock`] helper every other file in this group
//! uses to reach it. See this group's own `mod.rs` doc comment.

use super::{
    super::{
        denoise_worker::DenoiseWorker,
        generation::{DenoisedFrame, PendingDenoiseGeneration, PendingGuideGeneration, ReadyGuides},
    },
    backoff::DispatchBackoff,
    display_frame::{DisplayJob, display_worker},
    health::CoordinatorHealth,
    lane_view::LaneView,
    redraw::{RedrawJob, redraw_worker},
    settle::{SceneQuestion, scene_worker},
    update::RemoteRedraw,
};
use crate::{
    bridge::{
        pixel_buffer::Pixels,
        remote::{
            guard::RemoteRefusal,
            handoff::HandoffMachine,
            live_lane::LiveLane,
            remote_render::{RemoteConnectionHandle, RemoteRenderHandle},
        },
        render_thread::{RedrawGate, RenderContext},
    },
    gui::latest_worker::LatestWorker,
    settings::{LiveComputeTarget, SettingsPersister},
};
use pleochroma_net::SceneState;
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// How long a refused denoise pass or guide prepass waits before it is tried again.
pub(super) const DENOISE_RETRY: Duration = Duration::from_secs(5);

/// A snapshot of everything the orchestrator watches for a change, cheap to compare
/// every poll tick. A pan is camera motion like an orbit or a roll: it restarts the settle
/// debounce, so the remote epoch of the old framing is cancelled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Pose {
    pub(super) yaw: f32,
    pub(super) camera_roll: f32,
    pub(super) camera_pan: [f32; 2],
    pub(super) pitch: f32,
    pub(super) distance: f32,
    pub(super) light_yaw: f32,
    pub(super) light_pitch: f32,
}

pub(super) fn current_pose(ctx: &Mutex<RenderContext>) -> Pose {
    let guard = ctx
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Pose {
        yaw: guard.yaw,
        camera_roll: guard.camera_roll,
        camera_pan: guard.view_pan(),
        pitch: guard.pitch,
        distance: guard.distance,
        light_yaw: guard.light_yaw,
        light_pitch: guard.light_pitch,
    }
}

/// Whether a gesture holds the view (`Holds::view_held`): an orbit, pan or light drag in either
/// viewport, the pose drag or a Stone Pose slider, read fresh each poll tick. The raw answer --
/// `poll::poll_tick` applies the watchdog (`decisions::drag_held_effective`).
#[must_use]
pub(super) fn current_drag_held(ctx: &Mutex<RenderContext>) -> bool {
    ctx.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .holds
        .view_held()
}

/// What a dispatch decision was made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DispatchKey {
    pub endpoint_revision: u64,
    pub scene_generation: u64,
    pub mode: LiveComputeTarget,
}

/// One of the session latches about the remote worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Notice {
    /// Final-picture live transfer: the remote answered a `DisplayOnly` request with
    /// `UNSUPPORTED_REQUEST` (a plain worker), so "Final picture" live transfer falls back to
    /// full data -- with ONE note -- until the endpoint changes (reset with the rest of what
    /// belongs to it, see `poll::invalidate_endpoint`).
    DisplayOnlyRefused,
}

impl Notice {
    /// The bit of this notice inside [`Notices`].
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// The session notices that are set: a bit set over [`Notice`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Notices(u8);

impl Notices {
    /// No notice set.
    pub(super) const NONE: Self = Self(0);

    /// Whether `notice` is set.
    #[must_use]
    pub(super) const fn is_set(self, notice: Notice) -> bool {
        self.0 & notice.bit() != 0
    }

    /// Sets `notice` on or off.
    pub(super) const fn set(&mut self, notice: Notice, on: bool) {
        if on {
            self.0 |= notice.bit();
        } else {
            self.0 &= !notice.bit();
        }
    }

    /// Clears every notice.
    pub(super) const fn clear(&mut self) {
        self.0 = 0;
    }
}

/// State shared by the timer tick and the remote update callbacks. It is `Arc<Mutex<_>>`
/// because the callbacks must be `Send` to run on the connection thread.
///
/// `update::handle_remote_update` takes this lock on the connection thread for its O(1)
/// rate-limit and gate check, before it queues any UI-thread work. So `redraw_from_epoch`
/// must never hold this lock across its tonemap or denoise work, or that check stalls.
pub(super) struct Orchestrator {
    pub(super) handoff: HandoffMachine,
    pub(super) settings: Arc<SettingsPersister>,
    /// Revision shared by this lane, its connection and endpoint-specific refusals.
    pub(super) endpoint_revision: u64,
    /// The handle of the chunk request currently on the wire (for `CANCEL`), `None`
    /// between chunks and once the epoch's remote work has ended.
    pub(super) remote_handle: Option<RemoteRenderHandle>,
    /// The current settle's remote chunk lane -- see `bridge::remote::live_lane`.
    /// `None` before the first settle and after any release (drag, failure in
    /// `RemoteOnly`, a release the render loop or a settings change made). Its epoch is
    /// always the same `Arc` as `RenderContext::live_epoch` while both are set;
    /// `poll::reconcile_lane_with_ctx` drops the lane the moment they diverge.
    pub(super) live_lane: Option<LiveLane>,
    /// The fully-resolved scene every chunk of the current epoch is requested with --
    /// captured once at the settle, so every chunk traces the identical scene.
    pub(super) lane_scene: Option<Arc<SceneState>>,
    /// The stone and camera of the lane's epoch, `None` for a lane that does not denoise.
    pub(super) lane_view: Option<Arc<LaneView>>,
    /// The `request_id` of the most recently dispatched chunk request, `None` before
    /// the first. `handle_remote_update` drops any incoming update whose
    /// `request_id()` doesn't match: since an update queues via
    /// `upgrade_in_event_loop` rather than running immediately, one for a chunk this
    /// orchestrator has since superseded could otherwise drive state belonging to the
    /// wrong request.
    pub(super) current_request_id: Option<u32>,
    /// The next chunk request id to hand out (see [`Self::alloc_request_id`]). Unique
    /// per persistent connection's lifetime, which is what the worker-side epoch
    /// gating needs.
    pub(super) next_request_id: u32,
    /// The session notices about the remote worker (see [`Notice`]): the display-only refusal
    /// of the current connection.
    pub(super) notices: Notices,
    /// The refusal the cutter was told about last.
    pub(super) told_refusal: Option<RemoteRefusal>,
    /// How the coordinator of the current endpoint did in this session.
    pub(super) health: CoordinatorHealth,
    /// Reads the scene of a settled view off the window thread.
    pub(super) scene_worker: crate::gui::latest_worker::LatestWorker<SceneQuestion>,
    /// What the scene now being read was asked for.
    pub(super) reading: Option<DispatchKey>,
    /// The backend description of the worker serving this session's live chunks (from
    /// its `WELCOME`), for the "served by" indicator -- see `decisions::served_by_label`.
    pub(super) worker_label: String,
    /// The scene generation the poll tick last saw and since when it has been
    /// unchanged -- the re-dispatch debounce (`decisions::RedispatchCondition::SceneStable`).
    pub(super) scene_seen: (u64, Instant),
    /// This scene renders on this computer; it is not dispatched again until one of the three
    /// changes.
    pub(super) local_for: Option<DispatchKey>,
    /// The persistent mutual-TLS connection to whatever worker `poll_tick` last
    /// dispatched against, reused across settles instead of a fresh handshake each
    /// time. `None` before the first dispatch and after the endpoint changed: a connection
    /// belongs to one endpoint revision, and `poll::invalidate_endpoint` drops it (dropping
    /// the `Some` tears it down). One whose thread ended is replaced by
    /// `poll::replace_dead_connection`. Window close tears it down too, when the owning
    /// `Orchestrator` is dropped along with its `slint::Timer`.
    pub(super) remote_connection: Option<RemoteConnectionHandle>,
    /// The live remote's `RenderCapability::hdr` from its last `WELCOME`
    /// or `CAPABILITY_CHANGED`; `None` before the connection first reported one. The
    /// settle decision (`bridge::remote::guard::live_remote_dispatch`) keeps HDR scenes local
    /// once this says `Some(false)`. Reset when the endpoint changes.
    pub(super) remote_hdr: Option<bool>,
    /// The live remote's zoning capability (`Welcome::zoning`) from its last
    /// `WELCOME`; `None` before the connection first reported one, `Some(false)` for a default
    /// build or a coordinator (`CAPABILITY_CHANGED` always resets it to `false`: a coordinator
    /// never advertises it). The settle decision keeps a zoned stone local once this says
    /// `Some(false)`. Reset when the endpoint changes.
    pub(super) remote_zoning: Option<bool>,
    pub(super) last_pose: Pose,
    /// When the settle debounce last restarted: the last pose change, or the last
    /// held-to-released edge of `Holds::view_held` (whichever is later).
    pub(super) last_change_at: Instant,
    /// `Holds::view_held` as of the PREVIOUS poll tick -- compared every
    /// tick purely to catch the held-to-released edge, which restarts `last_change_at`
    /// so the settle fires `poll::POSE_SETTLE_DEBOUNCE` after the release.
    pub(super) drag_was_held: bool,
    /// The finished guide buffers (depth/normal/facet-id) for denoising a remote-sourced
    /// merged image, with their key -- see `bridge::frame_cache::guide_pass`'s module docs.
    pub(super) ready_guides: Option<ReadyGuides>,
    /// The guide-buffer prepass currently running for the pose this orchestrator last
    /// dispatched a `RenderRequest` for -- `None` before the first dispatch, or once
    /// its result has been adopted/superseded/cancelled. See
    /// [`PendingGuideGeneration`]'s doc comment.
    pub(super) pending_guide_gen: Option<PendingGuideGeneration>,
    /// The full denoise-and-tonemap pass currently running for `last_denoised`'s (or
    /// the about-to-be-`redraw`n) pose -- `None` whenever nothing is in flight. See
    /// [`PendingDenoiseGeneration`]'s doc comment for why this, unlike
    /// `pending_guide_gen`, gets redispatched once per completed generation rather
    /// than once per `RenderRequest`.
    pub(super) pending_denoise_gen: Option<PendingDenoiseGeneration>,
    /// The worker that runs the denoise passes and owns their buffers.
    pub(super) denoise_worker: DenoiseWorker,
    /// The most recently completed background denoise, tagged with the picture it is valid
    /// for (guide key and scene generation) and the accepted sample count it ran over
    /// ([`DenoisedFrame`]). `redraw_from_epoch` shows this instead of re-deriving a plain,
    /// noisy tonemap every redraw, so the displayed image doesn't flicker between denoised
    /// and noisy while a fresher generation is still cooking. Dropped once the picture
    /// changes; the reusable guides live apart in `ready_guides`.
    pub(super) last_denoised: Option<DenoisedFrame>,
    /// The last plain tonemap shown, so that a redraw while a pass is delayed copies nothing.
    pub(super) last_plain: Option<PlainFrame>,
    /// What the next denoise pass waits on, for the tests that hold it in flight.
    #[cfg(test)]
    pub(super) denoise_hold: Option<std::sync::mpsc::Receiver<()>>,
    /// Coalesces a burst of `RemoteUpdate::Frame`/`Preview`/`DisplayFrame` events into at
    /// most one pending closure, which carries out the newest of them -- see [`RedrawGate`]'s
    /// doc comment. Shared, so a post runs without this state's lock.
    pub(super) redraw_gate: Arc<RedrawGate<RemoteRedraw>>,
    /// The `Instant` of the last redraw `redraw_from_epoch` actually performed --
    /// `None` before the first one this session. Used to rate-limit Frame/Preview-
    /// triggered redraws to at most once per `REMOTE_REDRAW_MIN_INTERVAL`. A plain tonemap
    /// at 1080p and above is not free, and a fast remote stream can arrive faster than a
    /// redraw can be perceived.
    pub(super) last_redraw_at: Option<Instant>,
    /// `decisions::live_remote_may_run`'s value as of the PREVIOUS poll tick --
    /// compared every tick by `poll::update_live_remote_suspension` purely to catch its
    /// `true -> false` edge (a Pause, an export starting, or the tab going invisible)
    /// and suspend the live remote lane right then, rather than leaving it to keep
    /// claiming/transmitting until the next chunk boundary. Starts `true`: nothing has
    /// been dispatched yet at startup, so there is nothing to suspend either way.
    pub(super) live_remote_was_allowed: bool,
    /// Bounded retries with a growing delay for a dispatch blocked by a condition that may
    /// clear; see `backoff`.
    pub(super) dispatch_backoff: DispatchBackoff,
    /// The worker that snapshots, tonemaps and denoises the epoch's sum off the UI thread, with
    /// the latest job winning; its thread starts with the first job.
    pub(super) redraw_worker: LatestWorker<RedrawJob>,
    /// The worker that decodes the final-picture transfer's display frames off the UI thread,
    /// the latest frame winning; its thread starts with the first job.
    pub(super) display_worker: LatestWorker<DisplayJob>,
    /// The number of the last redraw job submitted.
    pub(super) redraw_seq: u64,
    /// The number of the newest redraw job whose result was shown; an older result is dropped.
    pub(super) shown_redraw_seq: u64,
    /// A redraw job the system refused a thread for, handed over again with the next tick.
    pub(super) owed_redraw: Option<RedrawJob>,
    /// A decode job the system refused a thread for, handed over again with the next tick.
    pub(super) owed_decode: Option<DisplayJob>,
    /// No denoise pass starts before this time, after a refused pass or guide prepass.
    pub(super) denoise_after: Option<Instant>,
    /// The sentence about a refused thread that the next tick shows.
    pub(super) refused_thread: Option<String>,
    /// The epoch the cutter was last told about a refused thread in.
    pub(super) told_for: std::sync::Weak<crate::bridge::sample_cursor::LiveEpoch>,
    /// The sample target a finished picture is asked to change to, and since when.
    pub(super) target_seen: (u32, Instant),
    /// The epoch in the context that has no lane any more and holds its picture until a new
    /// epoch replaces it.
    pub(super) kept_picture: std::sync::Weak<crate::bridge::sample_cursor::LiveEpoch>,
}

/// The plain tonemap of an epoch's sum at `samples` accepted samples: shown again, without
/// copying the sum, until another sample is accepted.
pub(super) struct PlainFrame {
    pub(super) epoch: std::sync::Weak<crate::bridge::sample_cursor::LiveEpoch>,
    pub(super) samples: u32,
    pub(super) pixels: Pixels,
}

impl Orchestrator {
    pub(super) fn new(
        render_ctx: &Mutex<RenderContext>,
        settings_store: &Arc<SettingsPersister>,
    ) -> Self {
        let endpoint_revision = settings_store.remote_revision();
        Self {
            handoff: HandoffMachine::new(),
            settings: Arc::clone(settings_store),
            endpoint_revision,
            remote_handle: None,
            live_lane: None,
            lane_scene: None,
            lane_view: None,
            current_request_id: None,
            next_request_id: 1,
            notices: Notices::NONE,
            told_refusal: None,
            health: CoordinatorHealth::default(),
            scene_worker: scene_worker(),
            reading: None,
            worker_label: String::new(),
            scene_seen: (0, Instant::now()),
            local_for: None,
            remote_connection: None,
            remote_hdr: None,
            remote_zoning: None,
            last_pose: current_pose(render_ctx),
            last_change_at: Instant::now(),
            drag_was_held: false,
            ready_guides: None,
            pending_guide_gen: None,
            pending_denoise_gen: None,
            denoise_worker: DenoiseWorker::new(),
            last_denoised: None,
            last_plain: None,
            #[cfg(test)]
            denoise_hold: None,
            redraw_gate: Arc::new(RedrawGate::new()),
            last_redraw_at: None,
            live_remote_was_allowed: true,
            dispatch_backoff: DispatchBackoff::default(),
            redraw_worker: redraw_worker(),
            display_worker: display_worker(),
            redraw_seq: 0,
            shown_redraw_seq: 0,
            owed_redraw: None,
            owed_decode: None,
            denoise_after: None,
            refused_thread: None,
            told_for: std::sync::Weak::new(),
            target_seen: (0, Instant::now()),
            kept_picture: std::sync::Weak::new(),
        }
    }

    /// Whether `in_context` is the epoch whose picture is kept ([`Self::kept_picture`]).
    #[must_use]
    pub(super) fn keeps(
        &self,
        in_context: Option<&Arc<crate::bridge::sample_cursor::LiveEpoch>>,
    ) -> bool {
        in_context
            .is_some_and(|epoch| std::ptr::eq(self.kept_picture.as_ptr(), Arc::as_ptr(epoch)))
    }

    /// Keeps the sentence about a refused thread for the next tick to show, unless the cutter
    /// was already told in the epoch of the present lane.
    pub(super) fn note_refused(&mut self, what: &str, error: &std::io::Error) {
        let told = self
            .live_lane
            .as_ref()
            .is_some_and(|lane| std::ptr::eq(self.told_for.as_ptr(), Arc::as_ptr(lane.epoch())));
        if !told {
            self.refused_thread = Some(crate::gui::thread_start::refusal_sentence(what, error));
        }
    }

    /// Lets go of everything that belongs to the live lane: the lane itself, the scene its
    /// chunks are asked with, the denoised pixels of its picture and what is still to be tried
    /// again for it.
    pub(super) fn drop_lane(&mut self) {
        if let Some(mut lane) = self.live_lane.take() {
            lane.abandon();
        }
        self.lane_scene = None;
        self.lane_view = None;
        self.owed_redraw = None;
        self.owed_decode = None;
        self.denoise_after = None;
        // The dead epoch's denoised pixels go with its lane.
        self.discard_denoise_results();
    }

    /// The trimmed name of the configured coordinator, empty without one. The connection
    /// itself may be gone when a message is made.
    pub(super) fn coordinator_name(&self) -> String {
        self.settings
            .remote_snapshot()
            .1
            .map_or_default(|endpoint| endpoint.connection.name.trim().to_owned())
    }

    /// Drops every stored picture and the pass in flight. The reusable guides stay: they
    /// depend on geometry only. Called wherever the lane is discarded, so a result of the old
    /// scene never survives into the next epoch.
    pub(super) fn discard_denoise_results(&mut self) {
        self.discard_denoised();
        self.last_plain = None;
    }

    /// Drops every denoised pixel and the pass in flight; the plain picture stays.
    pub(super) fn discard_denoised(&mut self) {
        self.denoise_worker.cancel();
        self.pending_denoise_gen = None;
        self.last_denoised = None;
    }

    pub(super) fn accepts_update(&self, revision: u64, request_id: u32) -> bool {
        revision == self.endpoint_revision
            && revision == self.settings.remote_revision()
            && self.current_request_id == Some(request_id)
    }

    /// Hands out the next chunk request id (wrapping, never `0`-special).
    pub(super) const fn alloc_request_id(&mut self) -> u32 {
        let id = self.next_request_id;
        self.next_request_id = self.next_request_id.wrapping_add(1);
        id
    }
}

/// Locks `state`, recovering from a poisoned mutex the same way every other shared
/// state in this crate does (`std::sync::PoisonError::into_inner`) -- a panic on one
/// event's handling must not permanently wedge every future one.
pub(super) fn lock(state: &Arc<Mutex<Orchestrator>>) -> std::sync::MutexGuard<'_, Orchestrator> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pan alone is camera motion: the poll tick's pose comparison sees it, so the settle
    /// restarts and the remote epoch of the old framing is cancelled.
    #[test]
    fn a_pan_alone_changes_the_watched_pose() {
        let ctx = Mutex::new(RenderContext::default());
        let centred = current_pose(&ctx);
        assert_eq!(current_pose(&ctx), centred, "nothing changed");
        RenderContext::lock(&ctx).camera_pan = [0.0, 0.25];
        assert_ne!(current_pose(&ctx), centred);
    }

    #[test]
    fn the_remote_waits_for_a_slider_as_for_a_drag() {
        let ctx = Mutex::new(RenderContext::default());
        assert!(!current_drag_held(&ctx), "nothing held");
        RenderContext::lock(&ctx).holds.pose.slider_held = true;
        assert!(current_drag_held(&ctx), "slider");
        RenderContext::lock(&ctx).holds.pose.slider_held = false;
        RenderContext::lock(&ctx).holds.pose.drag_held = true;
        assert!(current_drag_held(&ctx), "pose drag");
        RenderContext::lock(&ctx).holds.pose.drag_held = false;
        RenderContext::lock(&ctx).holds.camera_drag_held = true;
        assert!(current_drag_held(&ctx), "camera drag");
    }
}
