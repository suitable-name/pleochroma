use super::*;
use crate::{
    bridge::{
        frame_cache::guide_pass::{GuideCache, generate_guide_buffers},
        pixel_buffer::shared_pixels,
        render_thread::RenderContext,
    },
    gui::remote::orchestrator::{
        denoise_worker::sample_job,
        generation::{DenoisedFrame, ReadyGuides},
    },
    settings::{SettingsFile, SettingsPersister},
};
use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
};
use std::sync::mpsc;

fn picture(scene_generation: u64) -> PictureId {
    let planes = StandardGemCuts::standard_round_brilliant();
    PictureId {
        key: GuideCache::key_for(6, 5, 0.60, 0.45, 2.4, &planes),
        scene_generation,
    }
}

fn state_with(frame: Option<DenoisedFrame>) -> Arc<Mutex<Orchestrator>> {
    let temp = tempfile::tempdir().expect("a temporary settings folder");
    let writer = Arc::new(SettingsPersister::spawn(
        temp.path().join("settings.toml"),
        SettingsFile::default(),
    ));
    let ctx = Mutex::new(RenderContext::default());
    let mut orchestrator = Orchestrator::new(&ctx, &writer);
    orchestrator.last_denoised = frame;
    Arc::new(Mutex::new(orchestrator))
}

fn frame(scene_generation: u64, samples: u32) -> DenoisedFrame {
    DenoisedFrame {
        picture: picture(scene_generation),
        samples,
        pixels: shared_pixels(&[9; 4], 1, 1).expect("one pixel"),
    }
}

#[test]
fn a_denoise_pass_shares_the_guides_of_the_prepass() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera =
        Camera::new(0.60, 0.45, 2.4, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let buffers = Arc::new(generate_guide_buffers(6, 5, &camera, &planes));
    let state = state_with(None);
    let mut orch = lock(&state);
    orch.ready_guides = Some(ReadyGuides {
        key: picture(1).key,
        buffers: Arc::clone(&buffers),
    });
    for _ in 0..2 {
        let guides = guides_for_pass(&mut orch, &picture(1).key).expect("ready guides");
        assert!(Arc::ptr_eq(&guides, &buffers));
    }
    let other = GuideCache::key_for(6, 5, 0.10, 0.45, 2.4, &planes);
    assert!(guides_for_pass(&mut orch, &other).is_none());
    assert!(
        orch.ready_guides
            .as_ref()
            .is_some_and(|ready| Arc::ptr_eq(&ready.buffers, &buffers))
    );
    drop(orch);
}

/// Geometry, pose and refractive index stay fixed while the lighting
/// changes, so the guide key is equal and only the scene generation moves. The denoised pixels
/// of the old lighting must not be shown for the new one, and are dropped.
#[test]
fn a_denoised_frame_of_the_old_lighting_is_not_shown_for_the_new_scene() {
    let state = state_with(Some(frame(1, 8)));
    assert_eq!(
        cached_denoised_frame(&state, &picture(1), 8, true)
            .map(|pixels| pixels.as_bytes().to_vec()),
        Some(vec![9u8; 4]),
        "the premise: the frame is valid for its own scene"
    );
    assert!(
        cached_denoised_frame(&state, &picture(2), 8, true).is_none(),
        "same guide key, newer scene generation"
    );
    assert!(
        lock(&state).last_denoised.is_none(),
        "the old pixels are dropped"
    );
}

/// A redraw shows the stored picture itself, not a copy of its bytes.
#[test]
fn a_shown_denoised_frame_shares_its_bytes_with_the_stored_one() {
    let stored = frame(1, 8);
    let expected = stored.pixels.clone();
    let state = state_with(Some(stored));
    let shown = cached_denoised_frame(&state, &picture(1), 8, true).expect("valid for its scene");
    assert_eq!(shown.as_slice().as_ptr(), expected.as_slice().as_ptr());
}

/// A frame made from more samples than the epoch now holds belongs to an
/// older epoch of the same scene and is not shown.
#[test]
fn a_denoised_frame_of_more_samples_than_the_epoch_holds_is_not_shown() {
    let state = state_with(Some(frame(1, 64)));
    assert!(cached_denoised_frame(&state, &picture(1), 32, true).is_none());
}

/// Turning denoising off drops every denoised result, so turning it on
/// again after the epoch finished denoises the accepted samples instead of reusing old pixels.
#[test]
fn switching_denoise_off_drops_the_denoised_results() {
    let state = state_with(Some(frame(1, 8)));
    assert!(cached_denoised_frame(&state, &picture(1), 8, false).is_none());
    assert!(lock(&state).last_denoised.is_none());
    assert!(
        cached_denoised_frame(&state, &picture(1), 8, true).is_none(),
        "back on: nothing stale is shown; a new pass is due"
    );
}

/// A lane discarded without a handoff action (`reconcile_lane_with_ctx`)
/// clears the denoised results through the same helper as every other discard.
#[test]
fn discarding_a_lane_clears_the_denoised_results() {
    let state = state_with(Some(frame(1, 8)));
    lock(&state).discard_denoise_results();
    let orch = lock(&state);
    let cleared = orch.last_denoised.is_none() && orch.pending_denoise_gen.is_none();
    drop(orch);
    assert!(cleared);
}

/// A state whose denoise worker holds a pass for `picture(1)` in flight.
struct HeldPass {
    state: Arc<Mutex<Orchestrator>>,
    release: mpsc::Sender<()>,
    ready: mpsc::Receiver<()>,
    result: Arc<Mutex<Option<crate::bridge::pixel_buffer::Pixels>>>,
}

fn held_pass() -> HeldPass {
    let state = state_with(None);
    let (release, hold) = mpsc::channel();
    let (ready_tx, ready) = mpsc::channel();
    let job = sample_job(vec![Vec3::splat(0.5); 30].into(), Some(hold));
    let pending = lock(&state)
        .denoise_worker
        .start(picture(1), job, move || {
            let _ = ready_tx.send(());
        })
        .expect("the worker starts");
    let result = Arc::clone(&pending.result);
    lock(&state).pending_denoise_gen = Some(pending);
    HeldPass {
        state,
        release,
        ready,
        result,
    }
}

#[test]
fn a_pass_nobody_waits_for_is_ended() {
    let given_up: [fn(&Arc<Mutex<Orchestrator>>); 3] = [
        |state| {
            cached_denoised_frame(state, &picture(2), 8, true);
        },
        |state| {
            cached_denoised_frame(state, &picture(1), 8, false);
        },
        |state| lock(state).discard_denoise_results(),
    ];
    for give_up in given_up {
        let held = held_pass();
        give_up(&held.state);
        assert!(lock(&held.state).pending_denoise_gen.is_none());
        drop(held.release);
        assert!(held.ready.recv().is_err());
        assert!(held.result.lock().expect("not poisoned").is_none());
    }

    let held = held_pass();
    cached_denoised_frame(&held.state, &picture(1), 8, true);
    assert!(lock(&held.state).pending_denoise_gen.is_some());
    drop(held.release);
    assert_eq!(held.ready.recv(), Ok(()));
}

/// An epoch that has accepted no sample shows nothing; the redraw
/// must not tonemap or denoise an empty sum as a finished black picture.
#[test]
fn an_epoch_without_accepted_samples_displays_nothing() {
    let epoch = LiveEpoch::new(4, 4, 32).for_scene(1);
    assert!(displayable_snapshot(&epoch).is_none());
}
