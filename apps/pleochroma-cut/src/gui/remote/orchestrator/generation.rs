//! The two off-thread background generations the orchestrator keeps in flight.
//!
//! They are the guide-buffer prepass ([`PendingGuideGeneration`]/[`spawn_guide_generation`]/
//! [`adopt_ready_guides`]) and the full denoise-and-tonemap pass
//! ([`PendingDenoiseGeneration`]/[`adopt_ready_denoise`]), which `denoise_worker` runs.
//! See this group's own `mod.rs` doc comment.

use super::tick::lane_view::LaneView;
use crate::{
    bridge::{
        frame_cache::guide_pass::{
            GuideBuffers, GuideKey, generate_guide_buffers_cancellable_geom_with_index,
        },
        pixel_buffer::Pixels,
    },
    gui::thread_start::start_thread,
};
use pleochroma::geometry::tool::StoneGeometry;
use std::sync::{Arc, Mutex, PoisonError, atomic::AtomicBool};

/// A background primary-ray guide-buffer prepass for one dispatched `RenderRequest`. It
/// starts at dispatch (`tick::dispatch::start_remote_render`), so it overlaps the network
/// round trip and the remote render.
///
/// Cancellation is cooperative: setting `cancel` makes the worker's per-row check stop
/// early (the same `Arc<AtomicBool>` pattern as `bridge::export_thread::ExportHandle`).
///
/// A superseded generation cannot overwrite a newer result, because each
/// [`spawn_guide_generation`] allocates a fresh `result` slot. A late write lands in a slot
/// that nothing reads any more.
pub(super) struct PendingGuideGeneration {
    /// The pose/geometry/resolution this generation is for -- the same [`GuideKey`]
    /// identity `GuideCache` keys its own cache on. Compared against the current
    /// desired key on every redraw (`adopt_ready_guides`) so a result is only ever
    /// adopted when it matches the image currently being displayed.
    pub(super) key: GuideKey,
    /// Cooperative cancellation flag: set when the pose changes again (the render this
    /// generation was for gets cancelled/superseded), so the background thread abandons
    /// a now-pointless computation instead of running it to completion.
    pub(super) cancel: Arc<AtomicBool>,
    /// Filled in by the background thread once, and only once, if it finishes without
    /// observing `cancel`. `None` while generation is still in flight (or was
    /// abandoned) -- callers must treat a `None` read as "not ready yet", never block
    /// waiting for it.
    result: Arc<Mutex<Option<Arc<GuideBuffers>>>>,
}

/// The guides of the last finished prepass that was adopted, with their key.
pub(super) struct ReadyGuides {
    pub(super) key: GuideKey,
    pub(super) buffers: Arc<GuideBuffers>,
}

/// Kicks off the guide-buffer prepass of `view` on a background thread. Does NOT cancel
/// or replace any previous [`PendingGuideGeneration`] itself -- the caller
/// (`super::tick::start_remote_render`) does that first, since only it knows whether a
/// previous generation exists at all.
///
/// `on_ready` runs on the background thread right after the guides are stored, so the caller
/// can queue a checked UI redraw: a redraw that found the guides missing started no denoise
/// pass and would otherwise leave a noisy picture until some other redraw.
/// A cancelled generation stores nothing and never calls it.
pub(super) fn spawn_guide_generation(
    view: Arc<LaneView>,
    on_ready: impl FnOnce() + Send + 'static,
) -> std::io::Result<PendingGuideGeneration> {
    let cancel = Arc::new(AtomicBool::new(false));
    let result = Arc::new(Mutex::new(None));
    let cancel_worker = Arc::clone(&cancel);
    let result_worker = Arc::clone(&result);
    let key = view.picture().key.clone();

    start_thread("remote-guides", move || {
        let (width, height) = view.size();
        let buffers = generate_guide_buffers_cancellable_geom_with_index(
            width,
            height,
            view.camera(),
            StoneGeometry {
                planes: view.planes(),
                tools: view.tools(),
            },
            view.n_d(),
            &cancel_worker,
        );
        store_guides_and_notify(buffers, &result_worker, on_ready);
    })?;

    Ok(PendingGuideGeneration {
        key,
        cancel,
        result,
    })
}

/// Stores a finished prepass in `result` and then calls `on_ready`. A `None` (cancelled) result
/// is simply dropped and calls nothing: `pending_guide_gen` has already moved on to a different
/// generation by the time cancellation is observed, so nothing would read it.
fn store_guides_and_notify(
    buffers: Option<GuideBuffers>,
    result: &Mutex<Option<Arc<GuideBuffers>>>,
    on_ready: impl FnOnce(),
) {
    if let Some(buffers) = buffers {
        *result.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(buffers));
        on_ready();
    }
}

/// The guides for `desired_key` (the pose and geometry of the image about to be drawn): the
/// ready ones of this key, else those of a finished generation of this key, which are taken
/// and kept in `ready`. `None` when there are none yet, so the caller falls back to a plain
/// tonemap instead of blocking to make them.
///
/// Apart from one lock on the result slot it is pure, so the tests use a hand-built
/// [`PendingGuideGeneration`] with no background thread.
pub(super) fn adopt_ready_guides(
    desired_key: &GuideKey,
    ready: &mut Option<ReadyGuides>,
    pending: Option<&PendingGuideGeneration>,
) -> Option<Arc<GuideBuffers>> {
    if let Some(held) = ready.as_ref().filter(|held| held.key == *desired_key) {
        return Some(Arc::clone(&held.buffers));
    }
    // A generation for a different pose is rejected.
    let pending = pending.filter(|pending| pending.key == *desired_key)?;
    let buffers = pending
        .result
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()?;
    *ready = Some(ReadyGuides {
        key: desired_key.clone(),
        buffers: Arc::clone(&buffers),
    });
    Some(buffers)
}

/// The full À-Trous denoise-and-tonemap pass running on the denoise worker for one
/// pose and buffer snapshot. Like [`PendingGuideGeneration`], each dispatch gets a fresh
/// `result` slot, so a stale write is never read.
///
/// Unlike guide generation (once per `RenderRequest`), a denoise generation is redispatched
/// each time the previous one is adopted, since the accumulation buffer keeps growing.
/// A newer request, or a picture that is gone, ends the pass early (`denoise_worker`).
/// Whether a result may be shown is still decided by the key in [`adopt_ready_denoise`], not
/// by timing.
pub(super) struct PendingDenoiseGeneration {
    /// The picture (pose, geometry and scene generation) this generation's output is valid
    /// for; a result is only adopted once [`adopt_ready_denoise`] confirms it still equals
    /// the picture on screen.
    pub(super) picture: PictureId,
    /// The accepted sample count the pass runs over. A result is a frame of exactly this
    /// many samples and is never shown as a newer one.
    pub(super) samples: u32,
    /// Filled in by the background thread once, and only once, with the finished picture.
    /// `None` while still in flight; callers must treat that as "not ready yet", never
    /// block waiting for it.
    pub(super) result: Arc<Mutex<Option<Pixels>>>,
}

/// What a denoised picture is valid for: the guide identity (camera,
/// geometry, resolution, refractive index) AND the epoch's scene generation. Lighting and
/// material changes keep the guide key but bump the scene generation, so a picture of the
/// old lighting is never reused for the new one.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PictureId {
    pub(super) key: GuideKey,
    pub(super) scene_generation: u64,
}

/// A finished denoised picture with the identity and accepted sample count it was made for.
/// Kept apart from the reusable guides: guides depend on geometry only, pixels on the scene.
#[derive(Debug, Clone)]
pub(super) struct DenoisedFrame {
    pub(super) picture: PictureId,
    pub(super) samples: u32,
    /// Shared, so a redraw hands it to the UI thread without copying the picture.
    pub(super) pixels: Pixels,
}

impl DenoisedFrame {
    /// Whether this frame may be shown for `desired` with `samples` accepted samples: the same
    /// picture, and not made from more samples than the epoch holds (an older epoch of the
    /// same scene must not show through a restarted one).
    #[must_use]
    pub(super) fn is_valid_for(&self, desired: &PictureId, samples: u32) -> bool {
        self.picture == *desired && self.samples <= samples
    }
}

/// Whether a fresh denoise pass must be started for `desired` over `samples` accepted
/// samples: nothing shown or in flight covers this picture, or what is shown holds fewer
/// samples than accepted. A pass already in flight for the picture is never doubled; its
/// completion redraws and re-evaluates, so the final pass runs after the older one.
#[must_use]
pub(super) fn denoise_pass_needed(
    shown: Option<&DenoisedFrame>,
    pending: Option<&PendingDenoiseGeneration>,
    desired: &PictureId,
    samples: u32,
) -> bool {
    if samples == 0 {
        return false;
    }
    if pending.is_some_and(|p| p.picture == *desired) {
        return false;
    }
    !shown.is_some_and(|frame| frame.is_valid_for(desired, samples) && frame.samples >= samples)
}

/// Checks whether a background denoise pass is finished and still valid for
/// `desired_key`, taking (and returning) its picture if so. `None` covers "nothing in
/// flight", "in flight for a different pose", and "in flight but not done yet" -- the
/// caller doesn't need to distinguish, since every fallback (show the last-adopted
/// frame, or a plain tonemap) is the same regardless.
///
/// Pure aside from the one `Mutex` lock on `pending`'s result slot, so it's directly
/// unit-testable with a hand-built [`PendingDenoiseGeneration`] and no real background
/// thread.
pub(super) fn adopt_ready_denoise(
    desired: &PictureId,
    pending: Option<&PendingDenoiseGeneration>,
) -> Option<DenoisedFrame> {
    let pending = pending?;
    if pending.picture != *desired {
        return None;
    }
    let pixels = pending
        .result
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()?;
    Some(DenoisedFrame {
        picture: pending.picture.clone(),
        samples: pending.samples,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{
        export_thread::SceneSnapshot,
        frame_cache::guide_pass::{GuideCache, generate_guide_buffers},
        pixel_buffer::shared_pixels,
        render_thread::RenderContext,
    };
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::raytracer::{Camera, DEFAULT_FOV_DEG},
    };

    /// The view of the default scene at `size`.
    fn view(size: (u32, u32)) -> Arc<LaneView> {
        let ctx = Mutex::new(RenderContext::default());
        let snapshot = SceneSnapshot::capture(&ctx).expect("default resolves");
        Arc::new(LaneView::of(&snapshot, size, 1).expect("a view"))
    }

    /// Builds a [`PendingGuideGeneration`] whose result is already sitting in its slot
    /// (as if the background thread had already finished), for `key`.
    fn ready_pending(key: GuideKey, buffers: GuideBuffers) -> PendingGuideGeneration {
        PendingGuideGeneration {
            key,
            cancel: Arc::new(AtomicBool::new(false)),
            result: Arc::new(Mutex::new(Some(Arc::new(buffers)))),
        }
    }

    /// Builds a [`PendingDenoiseGeneration`] whose result is already sitting in its slot
    /// (as if the background thread had already finished), for `key`.
    fn ready_denoise_pending(key: GuideKey, bytes: &[u8]) -> PendingDenoiseGeneration {
        let width = u32::try_from(bytes.len() / 4).expect("a small picture");
        PendingDenoiseGeneration {
            picture: picture(key, 1),
            samples: 8,
            result: Arc::new(Mutex::new(shared_pixels(bytes, width, 1))),
        }
    }

    fn picture(key: GuideKey, scene_generation: u64) -> PictureId {
        PictureId {
            key,
            scene_generation,
        }
    }

    /// Builds a [`PendingDenoiseGeneration`] that is still in flight -- no result yet --
    /// for `key`.
    fn in_flight_denoise_pending(key: GuideKey) -> PendingDenoiseGeneration {
        PendingDenoiseGeneration {
            picture: picture(key, 1),
            samples: 8,
            result: Arc::new(Mutex::new(None)),
        }
    }

    #[test]
    fn adopt_ready_denoise_returns_none_when_nothing_is_pending() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let key = GuideCache::key_for(6, 5, 0.60, 0.45, 2.4, &planes);
        assert!(adopt_ready_denoise(&picture(key, 1), None).is_none());
    }

    #[test]
    fn adopt_ready_denoise_returns_none_while_still_in_flight() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let key = GuideCache::key_for(6, 5, 0.60, 0.45, 2.4, &planes);
        let pending = in_flight_denoise_pending(key.clone());

        assert!(
            adopt_ready_denoise(&picture(key, 1), Some(&pending)).is_none(),
            "a generation that hasn't produced a result yet is 'not ready', not an error"
        );
    }

    #[test]
    fn adopt_ready_denoise_takes_the_result_once_ready_and_matching() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let key = GuideCache::key_for(6, 5, 0.60, 0.45, 2.4, &planes);
        let bytes = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
        let pending = ready_denoise_pending(key.clone(), &bytes);

        let desired = picture(key, 1);
        let adopted = adopt_ready_denoise(&desired, Some(&pending)).expect("ready and matching");
        assert_eq!(
            (adopted.pixels.as_bytes().to_vec(), adopted.samples),
            (bytes, 8),
            "a finished generation for the exact picture on screen must be adopted, with the \
             sample count it ran over"
        );
        assert!(
            adopt_ready_denoise(&desired, Some(&pending)).is_none(),
            "the result is taken, not cloned -- a second read must not resurrect it"
        );
    }

    #[test]
    fn adopt_ready_denoise_rejects_a_result_for_a_different_pose() {
        let planes = StandardGemCuts::standard_round_brilliant();
        // Finished, but for a different yaw than the pose being rendered -- e.g. it
        // settled on the previous pose right as a new drag started.
        let stale_key = GuideCache::key_for(6, 5, 0.10, 0.45, 2.4, &planes);
        let pending = ready_denoise_pending(stale_key, &[9u8, 9, 9, 9]);

        let current_key = GuideCache::key_for(6, 5, 0.60, 0.45, 2.4, &planes);

        assert!(
            adopt_ready_denoise(&picture(current_key, 1), Some(&pending)).is_none(),
            "a background result for a pose other than the one displayed must never be \
             adopted -- rejection is structural (a key comparison), not timing-dependent"
        );
    }

    /// Geometry, pose and refractive index stay fixed while the
    /// lighting changes, so the guide key is equal and only the scene generation differs. A
    /// finished pass of the old lighting must not be adopted for the new one.
    #[test]
    fn a_denoise_result_of_another_scene_generation_is_never_adopted() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let key = GuideCache::key_for(6, 5, 0.60, 0.45, 2.4, &planes);
        let pending = ready_denoise_pending(key.clone(), &[7u8; 4]);
        assert!(
            adopt_ready_denoise(&picture(key.clone(), 2), Some(&pending)).is_none(),
            "same guide key, newer scene generation (lighting changed)"
        );
        assert!(
            adopt_ready_denoise(&picture(key, 1), Some(&pending)).is_some(),
            "the picture it was made for still adopts it"
        );
    }

    /// A frame denoised from 8 samples is not the final picture of 32;
    /// a pass is needed until a frame of the accepted count is shown, none is doubled while
    /// one is in flight, and a frame of another scene generation or of more samples than the
    /// epoch holds is not valid.
    #[test]
    fn a_denoised_frame_counts_only_for_its_picture_and_accepted_samples() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let key = GuideCache::key_for(6, 5, 0.60, 0.45, 2.4, &planes);
        let desired = picture(key.clone(), 1);
        let frame = |scene, samples| DenoisedFrame {
            picture: picture(key.clone(), scene),
            samples,
            pixels: shared_pixels(&[0; 4], 1, 1).expect("one pixel"),
        };
        assert!(
            denoise_pass_needed(None, None, &desired, 32),
            "nothing shown"
        );
        assert!(
            denoise_pass_needed(Some(&frame(1, 8)), None, &desired, 32),
            "8 samples shown, 32 accepted: the final pass is still due"
        );
        assert!(!denoise_pass_needed(
            Some(&frame(1, 32)),
            None,
            &desired,
            32
        ));
        assert!(
            denoise_pass_needed(Some(&frame(0, 32)), None, &desired, 32),
            "another scene generation covers nothing"
        );
        assert!(
            !frame(1, 64).is_valid_for(&desired, 32),
            "more samples than the epoch holds"
        );
        assert!(
            !denoise_pass_needed(None, None, &desired, 0),
            "zero accepted samples are never denoised"
        );
        let in_flight = in_flight_denoise_pending(key.clone());
        assert!(
            !denoise_pass_needed(Some(&frame(1, 8)), Some(&in_flight), &desired, 32),
            "one pass per picture in flight; its completion redraws and starts the final one"
        );
    }

    /// A refused prepass thread is an error for the caller, not a panic, and the next start
    /// runs. The refused one never calls `on_ready`.
    #[test]
    fn a_refused_guide_thread_is_an_error_and_the_next_one_starts() {
        let view = view((6, 5));
        let guides = |on_ready: fn()| spawn_guide_generation(Arc::clone(&view), on_ready);
        let fault = crate::harness_support::refuse_next_thread("remote-guides");
        assert!(guides(|| panic!("a refused prepass is never ready")).is_err());
        assert!(fault.reached());
        assert!(guides(|| ()).is_ok());
    }

    /// A finished guide prepass asks for a redraw once its guides are
    /// stored, and a cancelled one stores nothing and asks for none.
    #[test]
    fn a_finished_guide_prepass_requests_a_redraw_and_a_cancelled_one_does_not() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let (width, height) = (6u32, 5u32);
        let view = view((width, height));
        let key = view.picture().key.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
        let spawned = spawn_guide_generation(Arc::clone(&view), move || {
            ready_tx.send(()).expect("the test listens");
        });
        let pending = spawned.expect("the prepass thread starts");
        ready_rx
            .recv()
            .expect("the prepass finished and asked for a redraw");
        assert!(
            adopt_ready_guides(&key, &mut None, Some(&pending)).is_some(),
            "the guides are stored before the redraw is requested"
        );

        // A generation whose cancel flag is already set is abandoned: it yields no guides, so
        // the production store-and-notify step stores nothing and requests no redraw.
        let other_camera =
            Camera::new(0.60, 0.45, 2.4, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
        let cancelled_buffers = generate_guide_buffers_cancellable_geom_with_index(
            width,
            height,
            &other_camera,
            StoneGeometry {
                planes: &planes,
                tools: &[],
            },
            2.4,
            &AtomicBool::new(true),
        );
        assert!(
            cancelled_buffers.is_none(),
            "the premise: a cancelled prepass yields nothing"
        );
        let slot = Mutex::new(None);
        let mut notified = false;
        store_guides_and_notify(cancelled_buffers, &slot, || notified = true);
        assert!(!notified, "a cancelled generation never requests a redraw");
        assert!(slot.lock().expect("not poisoned").is_none());
    }

    #[test]
    fn guides_are_adopted_for_their_own_key_only() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let camera =
            Camera::new(0.60, 0.45, 2.4, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
        let buffers = generate_guide_buffers(6, 5, &camera, &planes);
        let key_a = GuideCache::key_for(6, 5, 0.60, 0.45, 2.4, &planes);
        let key_b = GuideCache::key_for(6, 5, 0.10, 0.45, 2.4, &planes);
        let pending_b = ready_pending(key_b, buffers.clone());
        let unfinished_a = PendingGuideGeneration {
            key: key_a.clone(),
            cancel: Arc::new(AtomicBool::new(false)),
            result: Arc::new(Mutex::new(None)),
        };
        let finished_a = ready_pending(key_a.clone(), buffers);
        let mut ready = None;

        assert!(adopt_ready_guides(&key_a, &mut ready, None).is_none());
        assert!(adopt_ready_guides(&key_a, &mut ready, Some(&pending_b)).is_none());
        assert!(pending_b.result.lock().expect("not poisoned").is_some());
        assert!(adopt_ready_guides(&key_a, &mut ready, Some(&unfinished_a)).is_none());
        let adopted = adopt_ready_guides(&key_a, &mut ready, Some(&finished_a))
            .expect("a finished generation of this key");
        assert!(ready.as_ref().is_some_and(|held| held.key == key_a));
        let again = adopt_ready_guides(&key_a, &mut ready, None).expect("the ready guides");
        assert!(Arc::ptr_eq(&adopted, &again));
    }

    #[test]
    fn a_superseded_generations_late_result_does_not_overwrite_newer_guides() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let (width, height) = (6u32, 5u32);

        // The current (newer) pose's guides are ready, as if an earlier redraw had already
        // adopted them.
        let current_key = GuideCache::key_for(width, height, 0.90, 0.45, 2.4, &planes);
        let current_camera =
            Camera::new(0.90, 0.45, 2.4, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
        let current_buffers = Arc::new(generate_guide_buffers(
            width,
            height,
            &current_camera,
            &planes,
        ));
        let mut ready = Some(ReadyGuides {
            key: current_key.clone(),
            buffers: Arc::clone(&current_buffers),
        });

        // A generation for an older pose finally finishes late, after being superseded
        // (its cancel flag was set, but it raced past the last check anyway).
        let old_key = GuideCache::key_for(width, height, 0.10, 0.45, 2.4, &planes);
        let old_camera =
            Camera::new(0.10, 0.45, 2.4, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
        let old_buffers = generate_guide_buffers(width, height, &old_camera, &planes);
        let superseded = ready_pending(old_key, old_buffers);

        let adopted = adopt_ready_guides(&current_key, &mut ready, Some(&superseded))
            .expect("the guides of the current pose are ready");

        assert!(
            Arc::ptr_eq(&adopted, &current_buffers),
            "a superseded generation's late result for an older pose must never \
             overwrite the current pose's already-adopted guides"
        );
        assert!(ready.is_some_and(|held| held.key == current_key));
    }
}
