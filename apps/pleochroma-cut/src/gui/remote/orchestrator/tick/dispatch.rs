//! Starting a settled epoch's remote work ([`start_remote_render`]), dispatching its
//! chunks one after another on the persistent connection ([`dispatch_next_chunk`]), and
//! building the `pleochroma_net::SceneState` every chunk sends
//! (`crate::bridge::export_thread::scene_state_for_job`). A connection belongs to one endpoint
//! revision: saving or removing the coordinator raises the revision and
//! `poll::invalidate_endpoint` drops the connection. See this group's own `mod.rs` doc comment.

use super::{
    backoff::BackoffStep,
    decisions::wants_display_only,
    lane_view::LaneView,
    settle::{ReadScene, present_key},
    state::{DENOISE_RETRY, DispatchKey, Notice, Orchestrator, lock},
    ui::Tick,
    update::{handle_remote_update, on_chunk_failed},
    wording::{NOT_DENOISED, NOT_SENT, cannot_send},
};
use crate::{
    bridge::{
        remote::{
            live_lane::{LiveLane, grown_chunk_secs},
            handoff::HandoffEvent,
            remote_render::{Down, FailureCause, RemoteRenderRequest, RemoteUpdate},
        },
        render_thread::RenderContext,
        sample_cursor::LiveEpoch,
    },
    gui::{messages::MessageKind, thread_start::refusal_sentence},
    settings::{LiveComputeTarget, WorkerSettings},
};
use std::{
    sync::{Arc, Weak, atomic::Ordering},
    time::Instant,
};

/// Starts a settled pose's image epoch.
///
/// The connection is made sure of first, so a refused start changes nothing. Then a fresh
/// [`LiveEpoch`] is installed in `RenderContext` with `remote.active` and `dirty`, in one locked
/// mutation, its [`LiveLane`] is created and the first chunk dispatched. `target_samples` is
/// the single global target: local and remote together trace that many samples. A finished
/// picture that is kept for a final-picture request (`Orchestrator::keeps`) stays on screen:
/// the new epoch counts as answered and nothing restarts here.
///
/// The scene was read and checked off the window thread (`settle::read_scene`), so nothing is
/// captured here.
///
/// A display-only epoch (Final picture transfer, see `decisions::wants_display_only`) sends
/// one `DisplayOnly` request over the whole budget. It has no local combining
/// (`RenderContext::live_display_only`) and no guide prepass, since the remote denoises and
/// its decoded frames are the image.
///
/// # Errors
///
/// [`StartFailure::Refused`] when the connection could not be started: nothing was started.
/// [`StartFailure::NothingToSend`] when the lane had nothing the coordinator can take: the
/// epoch and lane are installed, and the caller releases them. In both cases the caller must
/// not leave the handoff machine waiting in `Settling` for a stream that never starts.
pub(super) fn start_remote_render(
    tick: Tick<'_>,
    scene: ReadScene,
    now: Instant,
) -> Result<(), StartFailure> {
    let (render_ctx, state) = (tick.render_ctx, tick.state);
    let ReadScene {
        endpoint,
        lane_view,
        state: scene_state,
        size: (width, height),
        // The generation of the scene that was read: a change after that makes the render
        // thread see another one than the one stamped into the epoch, so it releases the
        // epoch rather than merging two scenes (`live_split::epoch_scene_mismatch`).
        generation: scene_generation,
        ..
    } = scene;
    let (target_samples, live_compute_target) = {
        let ctx = RenderContext::lock(render_ctx);
        (
            ctx.engine.target_samples(ctx.target_samples),
            ctx.live_compute_target,
        )
    };
    let display_only = wants_display_only(
        live_compute_target,
        endpoint.live_transfer,
        lock(state).notices.is_set(Notice::DisplayOnlyRefused),
    );
    let combining = matches!(live_compute_target, LiveComputeTarget::Both) && !display_only;
    // Read before the connection set-up below takes the endpoint's connection settings.
    let transfer_mode = endpoint.connection.transfer_mode;
    prepare_connection(tick, endpoint.connection)
        .map_err(|error| StartFailure::Refused(refusal_sentence(NOT_SENT, &error)))?;
    // No view when combining (local tracing produces the same first-hit guides for this
    // pose as a side effect) or for a display-only epoch (the remote's frames arrive
    // denoised).
    if let Some(view) = lane_view.as_ref() {
        start_guide_prepass(tick, view, now);
    }

    // Discards the local preview and starts this settle's epoch in one locked mutation, so
    // the render thread never sees `remote.active` set together with a stale epoch. The
    // `dirty` flag restarts local accumulation, so the drag preview is not summed into the
    // settled image. This is where `HandoffAction::DiscardLocalPreview` takes effect.
    let epoch = Arc::new(LiveEpoch::new(width, height, target_samples).for_scene(scene_generation));
    let shown = RenderContext::lock(render_ctx).live_epoch.clone();
    let kept = display_only && lock(state).keeps(shown.as_ref());
    {
        let mut ctx = RenderContext::lock(render_ctx);
        ctx.remote.active = true;
        if !kept {
            ctx.dirty = true;
        }
        ctx.live_epoch = Some(Arc::clone(&epoch));
        ctx.remote.display_only = display_only;
        ctx.remote.answered = kept;
    }

    {
        let mut s = lock(state);
        s.live_lane = Some(if display_only {
            LiveLane::display_only(epoch)
        } else if combining {
            LiveLane::new(epoch, true)
        } else {
            // Remote Only: no local tracer shares the epoch, so settled chunks grow and the
            // worker idles less between them (see `LiveLane::with_chunk_growth`).
            LiveLane::new(epoch, false).with_chunk_growth(grown_chunk_secs(transfer_mode))
        });
        s.lane_scene = Some(scene_state);
        s.lane_view = lane_view;
        s.kept_picture = Weak::new();
    }
    if dispatch_next_chunk(tick, now) {
        return Ok(());
    }
    Err(StartFailure::NothingToSend)
}

/// Starts the epoch and, when nothing was started, records the scene and mode as staying on
/// this computer (so they are not tried again on every tick) and takes the handoff machine out
/// of `Settling`. A refused connection is told; a lane with nothing to send has told why itself
/// and is released with its epoch, so a `RemoteOnly` view is not left blank with local tracing
/// paused.
pub(super) fn dispatch_or_recover(tick: Tick<'_>, scene: ReadScene, now: Instant) {
    let Err(failure) = start_remote_render(tick, scene, now) else {
        lock(tick.state).dispatch_backoff.clear();
        return;
    };
    let key = present_key(tick);
    lock(tick.state).local_for = Some(key);
    match failure {
        StartFailure::Refused(sentence) => {
            super::target::let_picture_go(tick);
            tick.ui.message(&sentence, MessageKind::Error);
        }
        StartFailure::NothingToSend => {
            lock(tick.state).drop_lane();
            RenderContext::lock(tick.render_ctx).release_remote();
        }
    }
    let actions = lock(tick.state)
        .handoff
        .handle(HandoffEvent::RemoteFailed);
    super::poll::apply_actions(&actions, tick.render_ctx, tick.state);
}

/// Records a blocked dispatch in the backoff; on the last attempt gives the scene up and shows
/// the reason.
pub(super) fn note_blocked(tick: Tick<'_>, reason: &str, now: Instant) {
    let state = tick.state;
    let (generation, mode) = {
        let mut ctx = RenderContext::lock(tick.render_ctx);
        (ctx.scene_generation(), ctx.live_compute_target)
    };
    let step = {
        let mut s = lock(state);
        let cause = (generation, s.endpoint_revision);
        let step = s.dispatch_backoff.record_failure(cause, now);
        if step == BackoffStep::Stop {
            s.local_for = Some(DispatchKey {
                endpoint_revision: s.endpoint_revision,
                scene_generation: generation,
                mode,
            });
        }
        step
    };
    if step == BackoffStep::Stop {
        super::target::let_picture_go(tick);
        tick.ui.message(&cannot_send(reason), MessageKind::Info);
    }
}

/// Why [`start_remote_render`] started nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StartFailure {
    /// The connection could not be started; the sentence to show.
    Refused(String),
    /// The lane had nothing the coordinator can take; the lane has said why.
    NothingToSend,
}

/// Starts a connection when there is none or its thread has ended.
///
/// A connection belongs to one endpoint revision. Saving or removing the coordinator raises the
/// revision, and `poll::invalidate_endpoint` drops the connection, so one that was authenticated
/// with the old certificates is never used again.
pub(super) fn prepare_connection(tick: Tick<'_>, worker: WorkerSettings) -> std::io::Result<()> {
    let mut s = lock(tick.state);
    if s
        .remote_connection
        .as_ref()
        .is_none_or(|connection| !connection.is_open())
    {
        let settings = Arc::clone(&s.settings);
        let revision = s.endpoint_revision;
        s.remote_connection = Some(tick.ui.connect(
            worker,
            Box::new(move || settings.remote_revision() == revision),
        )?);
    }
    drop(s);
    Ok(())
}

/// Starts the guide-buffer prepass of `view` at dispatch time, so it overlaps the network
/// round trip and the remote render. Cancels the generation still running for a previous pose.
///
/// The prepass asks for a checked redraw of the epoch when its guides land: a redraw that found
/// them missing started no denoise pass. A refused thread is noted and tried again
/// [`DENOISE_RETRY`] after `now`.
pub(super) fn start_guide_prepass(tick: Tick<'_>, view: &Arc<LaneView>, now: Instant) {
    let mut s = lock(tick.state);
    if let Some(previous) = s.pending_guide_gen.take() {
        previous.cancel.store(true, Ordering::Relaxed);
    }
    let spawned = super::super::generation::spawn_guide_generation(
        Arc::clone(view),
        super::redraw::redraw_when_ready(
            tick.ui.handle(),
            Arc::clone(tick.render_ctx),
            Arc::clone(tick.state),
            view.size(),
        ),
    );
    match spawned {
        Ok(pending) => s.pending_guide_gen = Some(pending),
        Err(error) => {
            tracing::warn!("the guides of the remote picture could not be made: {error}");
            s.denoise_after = Some(now + DENOISE_RETRY);
            s.note_refused(NOT_DENOISED, &error);
        }
    }
}

/// The lane's next chunk, or, when it has none, the note to show: the reason the lane ended on
/// (a frame the worker cannot take), given once; `Err(None)` when there is nothing to say.
fn claim_chunk(
    lane: &mut LiveLane,
    request_id: u32,
    now: Instant,
) -> Result<crate::bridge::remote::live_lane::ChunkRequest, Option<String>> {
    lane.next_chunk(request_id, now)
        .ok_or_else(|| lane.take_end_note())
}

/// Claims the current epoch's next remote chunk and sends it as one
/// `RenderRequest{first_sample, samples}` on the persistent connection, recording its
/// request id as current. Returns `false` (sending nothing) when there is no lane, no
/// connection, or nothing left to claim -- in the last case the lane is now finished.
///
/// Called once per settle by [`start_remote_render`] and then once per finished (or
/// retried) chunk by `update::handle_remote_update`, so the next request goes out the
/// moment the previous chunk's `DONE` arrives.
pub(super) fn dispatch_next_chunk(tick: Tick<'_>, now: Instant) -> bool {
    let (render_ctx, state) = (tick.render_ctx, tick.state);
    // What the callback of the request holds is made before the lock is taken.
    let ui_for_updates = tick.ui.handle();
    let ctx_for_updates = Arc::clone(render_ctx);
    let state_for_updates = Arc::downgrade(state);
    // The lock is held for the claim only. The claim, `connection.render`,
    // `current_request_id` and `remote_handle` belong together, because an update must not
    // arrive before its id is known.
    let mut s = lock(state);
    let revision = s.endpoint_revision;
    if revision != s.settings.remote_revision() {
        return false;
    }
    let request_id = s.alloc_request_id();
    let Orchestrator {
        live_lane,
        lane_scene,
        remote_connection,
        ..
    } = &mut *s;
    let (Some(lane), Some(scene), Some(connection)) = (
        live_lane.as_mut(),
        lane_scene.as_ref(),
        remote_connection.as_ref(),
    ) else {
        return false;
    };
    let chunk = match claim_chunk(lane, request_id, now) {
        Ok(chunk) => chunk,
        Err(note) => {
            drop(s);
            // The lane may have given its range back to the local tracer.
            RenderContext::lock(render_ctx).wake.notify();
            if let Some(note) = note {
                tick.ui.message(&note, MessageKind::Info);
            }
            return false;
        }
    };
    let epoch = Arc::clone(lane.epoch());
    let (width, height) = epoch.dimensions();
    let request = RemoteRenderRequest {
        worker: connection.worker().clone(),
        request_id: chunk.request_id,
        scene: Arc::clone(scene),
        first_sample: chunk.first_sample,
        samples: chunk.samples,
        width,
        height,
        // The live viewport: latency first (a coordinator serves it from its own lane).
        intent: pleochroma_net::messages::RequestIntent::Interactive,
        display_only: lane.is_display_only(),
    };
    // The chunk's accumulator also holds its latest display frame (final-picture live
    // transfer), which the update handler decodes.
    let chunk_accumulator = Arc::clone(&chunk.accumulator);
    let handle = connection.render(request, chunk.accumulator, move |update: RemoteUpdate| {
        if let Some(state) = state_for_updates.upgrade() {
            handle_remote_update(
                &ui_for_updates,
                &ctx_for_updates,
                &state,
                (revision, &epoch, &chunk_accumulator),
                update,
            );
        }
    });
    // Recorded on this same UI-thread call, before any update for this request could
    // reach the event loop -- see `Orchestrator::current_request_id`'s doc comment.
    s.current_request_id = Some(request_id);
    let queued = handle.is_some();
    s.remote_handle = handle;
    drop(s);
    if !queued {
        on_chunk_failed(
            tick,
            request_id,
            FailureCause::Down(Down::NoAnswer),
            "The connection worker stopped.",
            now,
        );
    }
    true
}

#[cfg(feature = "ui-harness")]
mod probe;
#[cfg(feature = "ui-harness")]
pub use probe::probe_live_dispatch;

#[cfg(test)]
mod chunk_tests;
#[cfg(test)]
mod refusal_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::export_thread::{SceneSnapshot, scene_state_for_job};
    use std::sync::Mutex;

    #[test]
    fn the_live_dispatch_scene_carries_the_viewports_surface_glare() {
        let ctx = Mutex::new(RenderContext {
            surface_glare: 0.4,
            ..Default::default()
        });
        let snapshot = SceneSnapshot::capture(&ctx).expect("default resolves");
        let state = scene_state_for_job(&snapshot, 64, 64);
        assert_eq!(state.surface_glare.to_bits(), 0.4f32.to_bits());
    }

    /// The live chunks of a Ray-Traced view carry its ground facets, so the worker draws them
    /// frosted.
    #[test]
    fn the_live_dispatch_scene_of_a_ray_traced_view_carries_the_ground_facets() {
        let count = RenderContext::default().active_planes.len();
        let ground =
            pleochroma::optics::raytracer::surface::FacetSurface::ground(0.3, 1.0).packed();
        let mut ctx = RenderContext {
            scene_effects: pleochroma_net::scene::effects::SceneEffects {
                facet_surfaces: vec![ground; count],
                ..Default::default()
            },
            ..RenderContext::default()
        };
        ctx.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
        let snapshot = SceneSnapshot::capture_live(&Mutex::new(ctx))
            .expect("default resolves")
            .snapshot;
        let state = scene_state_for_job(&snapshot, 64, 64);
        assert!(state.engine.is_ray());
        assert_eq!(state.effects.facet_surfaces, vec![ground; count]);
    }

    /// The live chunks trace the viewport's framing: the scene carries its pan.
    #[test]
    fn the_live_dispatch_scene_carries_the_viewports_pan() {
        let ctx = Mutex::new(RenderContext {
            camera_pan: [-0.6, 0.3],
            ..Default::default()
        });
        let snapshot = SceneSnapshot::capture(&ctx).expect("default resolves");
        let state = scene_state_for_job(&snapshot, 64, 64);
        assert_eq!(state.camera_pan, [-0.6, 0.3]);
        let centred = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("default resolves");
        assert_eq!(
            scene_state_for_job(&centred, 64, 64).camera_pan,
            [0.0, 0.0]
        );
    }

    /// The live chunks carry the Stone Pose the viewport shows, whichever tab asks; the planes stay
    /// as designed (the worker turns them), and an unposed stone sends the identity.
    #[test]
    fn the_live_dispatch_scene_carries_the_stone_pose_beside_the_designed_planes() {
        let pose = pleochroma::render_setup::StonePose {
            tilt_deg: 60.0,
            turn_deg: 30.0,
            spin_deg: 5.0,
        };
        let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
        let scene_for = |stone_pose| {
            let ctx = Mutex::new(RenderContext {
                stone_pose,
                ..Default::default()
            });
            let snapshot = SceneSnapshot::capture(&ctx).expect("default resolves");
            scene_state_for_job(&snapshot, 64, 64)
        };
        let posed = scene_for(pose);
        assert_eq!(posed.stone_pose, pose.to_array());
        assert_eq!(posed.planes, planes, "the planes stay as designed");
        assert_eq!(
            scene_for(pleochroma::render_setup::StonePose::IDENTITY).stone_pose,
            [0.0, 0.0, 0.0]
        );
    }

    #[test]
    fn the_live_dispatch_scene_of_a_stone_that_is_not_closed_has_no_shadow_and_no_reflection() {
        let scene_for = |planes: Vec<pleochroma::geometry::plane::GpuFacetPlane>| {
            let ctx = Mutex::new(RenderContext {
                switches: crate::bridge::render_thread::PictureSwitches {
                    stone_shadow: true,
                    ..Default::default()
                },
                tray_reflection: 0.04,
                active_planes: std::sync::Arc::new(planes),
                ..Default::default()
            });
            let snapshot = SceneSnapshot::capture(&ctx).expect("default resolves");
            scene_state_for_job(&snapshot, 64, 64)
        };
        let degenerate = scene_for(Vec::new());
        assert!(!degenerate.stone_shadow);
        assert_eq!(degenerate.tray_reflection.to_bits(), 0);

        let closed =
            scene_for(pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant());
        assert!(closed.stone_shadow);
        assert_eq!(closed.tray_reflection.to_bits(), 0.04f32.to_bits());
    }

    /// The reason a lane ended on (a frame the worker cannot take) reaches the status
    /// note, with the frame size, once; a lane that did not end on a reason gives none.
    #[test]
    fn an_oversized_frame_note_reaches_the_status_once_with_the_frame_size() {
        let mut lane = LiveLane::new(Arc::new(LiveEpoch::new(8192, 8192, 100)), true);
        let note = claim_chunk(&mut lane, 1, Instant::now())
            .err()
            .flatten()
            .expect("the dispatch shows the ended lane's note");
        assert!(note.contains("8192"), "{note}");
        assert!(
            matches!(claim_chunk(&mut lane, 2, Instant::now()), Err(None)),
            "the note is given once"
        );
        assert!(lane.end_reason().is_some(), "the reason itself stays");
        let mut fine = LiveLane::new(Arc::new(LiveEpoch::new(64, 64, 100)), true);
        assert!(
            claim_chunk(&mut fine, 1, Instant::now()).is_ok(),
            "a lane with work gives a chunk"
        );
    }

    /// A lane with nothing left to claim ends without a reason, so the dispatch shows nothing.
    #[test]
    fn a_lane_that_simply_ran_out_of_work_shows_no_note() {
        let mut lane = LiveLane::new(Arc::new(LiveEpoch::new(64, 64, 0)), true);
        assert!(matches!(
            claim_chunk(&mut lane, 1, Instant::now()),
            Err(None)
        ));
    }

}
