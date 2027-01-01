//! Deciding whether a settled view asks the coordinator, in two parts.
//!
//! What needs no scene is decided at once ([`asks_coordinator`]). The scene is then read on a
//! worker, once per settle, and the epoch starts when it has landed ([`land_scene`]). Every
//! "no" is recorded for the endpoint, scene and compute target ([`stay_local`]), so a picture
//! that stays on this computer is not asked about again until one of the three changes.

use super::{
    decisions::wants_display_only,
    dispatch::{dispatch_or_recover, note_blocked},
    lane_view::LaneView,
    poll::{apply_actions, live_remote_allowed},
    state::{DispatchKey, Notice, Orchestrator, lock},
    ui::Tick,
    update::tell_refusal,
    wording::{NO_MATERIAL, NO_SIZE, NO_THREAD},
};
use crate::{
    MainWindow,
    bridge::{
        export_thread::{SceneSnapshot, scene_state_for_job},
        remote::{
            LiveDispatch,
            guard::RemoteRefusal,
            handoff::{HandoffEvent, HandoffState},
            inclusions_refusal, live_remote_dispatch, zoned_scene_refusal,
        },
        render_thread::RenderContext,
    },
    gui::latest_worker::{LatestWorker, Turn},
    settings::{LiveComputeTarget, RemoteEndpoint},
};
use pleochroma_net::SceneState;
use slint::Weak;
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

/// Why a settled view renders on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stay {
    /// Nothing to tell: local rendering is chosen, or the coordinator is paused.
    Local,
    /// The scene cannot be rendered there.
    Refused(RemoteRefusal),
}

/// Asks the worker for the scene a settled view shows.
pub(super) struct SceneQuestion {
    pub(super) key: DispatchKey,
    endpoint: RemoteEndpoint,
    size: (u32, u32),
    remote_zoning: Option<bool>,
    /// The lane will neither combine nor be display-only, so it denoises its own picture.
    wants_view: bool,
    back: WayBack,
}

/// The window and the two halves of the state an answer comes back to.
#[derive(Clone)]
pub(super) struct WayBack {
    pub(super) ui: Weak<MainWindow>,
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) state: Arc<Mutex<Orchestrator>>,
}

/// The scene of a question, or why it could not be read.
pub(super) struct SceneAnswer {
    key: DispatchKey,
    scene: Result<ReadScene, String>,
}

/// A scene read for a settled view, and what it may be used for.
pub(super) struct ReadScene {
    pub(super) endpoint: RemoteEndpoint,
    /// The stone and camera the lane denoises with, `None` for a lane that does not.
    pub(super) lane_view: Option<Arc<LaneView>>,
    /// Shared by every chunk of the epoch.
    pub(super) state: Arc<SceneState>,
    pub(super) size: (u32, u32),
    /// The scene generation the scene was read at.
    pub(super) generation: u64,
    refusal: Option<RemoteRefusal>,
}

/// The endpoint, scene and compute target of the view as it is now.
pub(super) fn present_key(tick: Tick<'_>) -> DispatchKey {
    let (scene_generation, mode) = {
        let mut ctx = RenderContext::lock(tick.render_ctx);
        (ctx.scene_generation(), ctx.live_compute_target)
    };
    DispatchKey {
        endpoint_revision: lock(tick.state).endpoint_revision,
        scene_generation,
        mode,
    }
}

/// What needs no scene: the compute target, the configured endpoint, the HDR rule and how the
/// coordinator did.
pub(super) fn asks_coordinator(
    tick: Tick<'_>,
    endpoint: Option<&RemoteEndpoint>,
    now: Instant,
) -> Result<RemoteEndpoint, Stay> {
    let remote_hdr = lock(tick.state).remote_hdr;
    let decision = {
        let ctx = RenderContext::lock(tick.render_ctx);
        live_remote_dispatch(
            ctx.live_compute_target,
            endpoint.is_some(),
            ctx.env_map.as_ref(),
            remote_hdr,
        )
    };
    match decision {
        LiveDispatch::Local => Err(Stay::Local),
        LiveDispatch::Refused(refusal) => Err(Stay::Refused(refusal)),
        LiveDispatch::Remote if !lock(tick.state).health.may_ask(now) => Err(Stay::Local),
        LiveDispatch::Remote => endpoint.cloned().ok_or(Stay::Local),
    }
}

/// Whether the captured scene may be summed with what a coordinator traces. Before the
/// connection first reported its zoning capability (`None`) a zoned stone is asked: the
/// connection then refuses the first chunk and records the answer.
///
/// # Errors
///
/// The reason the scene stays on this computer.
pub(super) fn scene_refusal(
    snapshot: &SceneSnapshot,
    remote_zoning: Option<bool>,
) -> Result<(), RemoteRefusal> {
    zoned_scene_refusal(
        snapshot.material.zoning.is_some(),
        remote_zoning.unwrap_or(true),
    )?;
    inclusions_refusal(
        snapshot.engine.is_ray(),
        &snapshot.material,
        &snapshot.effects,
    )
}

/// Records that the view of `key` renders on this computer, and tells a refusal.
pub(super) fn stay_local(tick: Tick<'_>, key: DispatchKey, stay: Stay) {
    lock(tick.state).local_for = Some(key);
    super::target::let_picture_go(tick);
    if let Stay::Refused(refusal) = stay {
        tell_refusal(tick, refusal);
    }
}

/// Reads the scene of `question`: captures it, checks it and builds what a chunk sends.
pub(super) fn read_scene(question: &SceneQuestion) -> SceneAnswer {
    let scene = SceneSnapshot::capture_live(&question.back.render_ctx).map(|live| {
        let (width, height) = question.size;
        let lane_view = question
            .wants_view
            .then(|| LaneView::of(&live.snapshot, question.size, live.generation))
            .flatten()
            .map(Arc::new);
        ReadScene {
            endpoint: question.endpoint.clone(),
            refusal: scene_refusal(&live.snapshot, question.remote_zoning).err(),
            state: Arc::new(scene_state_for_job(&live.snapshot, width, height)),
            lane_view,
            size: question.size,
            generation: live.generation,
        }
    });
    SceneAnswer {
        key: question.key,
        scene,
    }
}

/// The worker that reads scenes, the newest question first. Its thread starts with the first
/// question, and every question it takes is answered.
pub(super) fn scene_worker() -> LatestWorker<SceneQuestion> {
    LatestWorker::new(
        "remote-scene",
        |question: &SceneQuestion| (question.key, question.back.clone()),
        |question: SceneQuestion, _turn: &Turn| {
            let answer = read_scene(&question);
            post(&question.back, answer);
        },
        |(key, back): (DispatchKey, WayBack), text: &str| {
            post(
                &back,
                SceneAnswer {
                    key,
                    scene: Err(text.to_owned()),
                },
            );
        },
    )
}

/// Lands `answer` on the window thread.
fn post(back: &WayBack, answer: SceneAnswer) {
    let render_ctx = Arc::clone(&back.render_ctx);
    let state = Arc::clone(&back.state);
    // A window that is gone takes no answer.
    let _posted = back.ui.upgrade_in_event_loop(move |ui| {
        let tick = Tick {
            ui: &ui,
            render_ctx: &render_ctx,
            state: &state,
        };
        land_scene(tick, answer, Instant::now());
    });
}

/// Asks for the scene of the view that just settled.
pub(super) fn ask_for_scene(tick: Tick<'_>, endpoint: RemoteEndpoint, now: Instant) {
    let size = {
        let ctx = RenderContext::lock(tick.render_ctx);
        (ctx.width, ctx.height)
    };
    if size.0 == 0 || size.1 == 0 {
        note_blocked(tick, NO_SIZE, now);
        end_settle(tick);
        return;
    }
    let key = present_key(tick);
    let (remote_zoning, display_only_refused) = {
        let mut s = lock(tick.state);
        s.reading = Some(key);
        (
            s.remote_zoning,
            s.notices.is_set(Notice::DisplayOnlyRefused),
        )
    };
    let wants_view = key.mode == LiveComputeTarget::RemoteOnly
        && !wants_display_only(key.mode, endpoint.live_transfer, display_only_refused);
    let question = SceneQuestion {
        key,
        endpoint,
        size,
        remote_zoning,
        wants_view,
        back: WayBack {
            ui: tick.ui.handle(),
            render_ctx: Arc::clone(tick.render_ctx),
            state: Arc::clone(tick.state),
        },
    };
    if let Err(refused) = tick.ui.read_scene(tick, question) {
        tracing::warn!(error = %refused.error, "Could not start the thread that reads the scene.");
        lock(tick.state).reading = None;
        note_blocked(tick, NO_THREAD, now);
        end_settle(tick);
    }
}

/// Ends the settle without a remote attempt.
fn end_settle(tick: Tick<'_>) {
    let actions = lock(tick.state)
        .handoff
        .handle(HandoffEvent::RemoteFailed);
    apply_actions(&actions, tick.render_ctx, tick.state);
}

/// Carries out the answer to the question of the latest settle: starts the epoch, or records
/// why this computer renders it.
pub(super) fn land_scene(tick: Tick<'_>, answer: SceneAnswer, now: Instant) {
    {
        let mut s = lock(tick.state);
        if s.reading != Some(answer.key) {
            return;
        }
        s.reading = None;
        if s.handoff.state() != HandoffState::Settling {
            return;
        }
    }
    let stale = present_key(tick) != answer.key
        || answer
            .scene
            .as_ref()
            .is_ok_and(|scene| scene.generation != answer.key.scene_generation);
    if stale || !live_remote_allowed(tick.render_ctx) {
        end_settle(tick);
        return;
    }
    match answer.scene {
        Err(reason) => {
            tracing::warn!("the scene for the coordinator could not be read: {reason}");
            note_blocked(tick, NO_MATERIAL, now);
            end_settle(tick);
        }
        Ok(scene) => {
            if let Some(refusal) = scene.refusal {
                stay_local(tick, answer.key, Stay::Refused(refusal));
                end_settle(tick);
            } else {
                dispatch_or_recover(tick, scene, now);
            }
        }
    }
}

#[cfg(test)]
mod tests;
