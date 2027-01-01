//! At most one retained background Ray compiler/upload worker.
use super::{PreparedRay, RayPrepKey, ray_finishes, ray_scene};
use crate::{
    bridge::render_thread::{
        context::wake::LoopWake,
        gpu_backend::{BackendFrame, owned_frame::OwnedFrame},
        handover::{Arrival, Handover, handover},
    },
    gui::thread_start::start_thread,
};
use pleochroma::renderer::{
    env_map::EnvironmentMap,
    gpu_backend::{
        GpuAccumulate,
        whitted::{WhittedGpuBackend, WhittedGpuPrepared},
    },
};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// How long a lost device is left alone before preparation is retried. The backend's recovery
/// cool-down is also 30 s (`gpu_backend::recovery::COOL_DOWN`, private to the library), so an
/// earlier attempt would only be declined again.
const LOST_RETRY: Duration = Duration::from_secs(30);

/// Keeps a lost or poisoned device from being re-prepared on every frame, which would
/// either spawn a worker per frame or stall the viewport waiting for one.
#[derive(Default)]
struct RetryGate {
    retry_at: Option<Instant>,
}

impl RetryGate {
    fn arm(&mut self, now: Instant) {
        self.retry_at = Some(now + LOST_RETRY);
    }

    /// Whether preparation must still wait; reopens the gate once the deadline passed.
    fn cooling(&mut self, now: Instant) -> bool {
        match self.retry_at {
            Some(at) if now < at => true,
            Some(_) => {
                self.retry_at = None;
                false
            }
            None => false,
        }
    }
}

/// Records a declined upload. A healthy backend's decline is final for the key (the CPU
/// route serves it); a lost one is not, so it arms the retry gate instead and the CPU
/// route serves the frames until the deadline.
fn settle_decline(gate: &mut RetryGate, key_declined: &mut bool, lost: bool, now: Instant) {
    if lost {
        gate.arm(now);
    } else {
        *key_declined = true;
    }
}

type Key = RayPrepKey;
struct Prepared {
    key: Key,
    backend: WhittedGpuBackend,
    upload: Result<WhittedGpuPrepared, GpuAccumulate>,
}
struct Pending {
    key: Key,
    cancel: Arc<AtomicBool>,
    task: Handover<Prepared>,
}

#[derive(Default)]
pub(super) struct RayGpu {
    backend: Option<WhittedGpuBackend>,
    pending: Option<Pending>,
    retired: bool,
    retry: RetryGate,
}
impl Drop for RayGpu {
    fn drop(&mut self) {
        if let Some(pending) = &self.pending {
            pending.cancel.store(true, Ordering::Release);
        }
    }
}
impl RayGpu {
    /// Returns false while preparing, and keeps a compiled backend after a stale
    /// scene is cancelled. No worker owns any live output buffers. Returns true with
    /// `prepared.gpu == None` when the CPU route must serve the frame: a declined key,
    /// a retired worker, or a lost device waiting out its retry deadline.
    pub(super) fn poll(
        &mut self,
        prepared: &mut PreparedRay,
        frame: &BackendFrame<'_>,
        hdr: Option<&Arc<EnvironmentMap>>,
        wake: &Arc<LoopWake>,
    ) -> bool {
        if self.retired || prepared.gpu.is_some() || prepared.gpu_declined {
            return true;
        }
        if let Some(pending) = self.pending.take() {
            if pending.key != prepared.key {
                pending.cancel.store(true, Ordering::Release);
            }
            match pending.task.poll() {
                Arrival::Pending => {
                    self.pending = Some(pending);
                    return false;
                }
                Arrival::Ready(result) => self.land(prepared, result),
                Arrival::Lost => {
                    self.retired = true;
                    return true;
                }
            }
        }
        if prepared.gpu.is_some() || prepared.gpu_declined || self.retry.cooling(Instant::now()) {
            return true;
        }
        self.start(prepared, frame, hdr, wake)
    }

    /// Waits on the loop's wake until [`Self::poll`] is ready; `false` when `cancel` was
    /// raised.
    pub(super) fn wait(
        &mut self,
        prepared: &mut PreparedRay,
        frame: &BackendFrame<'_>,
        hdr: Option<&Arc<EnvironmentMap>>,
        wake: &Arc<LoopWake>,
        cancel: &AtomicBool,
    ) -> bool {
        loop {
            // Read before the questions, so an end or a cancel in between is not missed.
            let seen = wake.epoch();
            if cancel.load(Ordering::Acquire) {
                return false;
            }
            if self.poll(prepared, frame, hdr, wake) {
                return !cancel.load(Ordering::Acquire);
            }
            wake.wait_after(seen);
        }
    }

    /// Takes back the backend of a finished worker, with its upload when it is still wanted.
    fn land(&mut self, prepared: &mut PreparedRay, result: Prepared) {
        if result.key == prepared.key {
            match result.upload {
                Ok(upload) => prepared.gpu = Some(upload),
                Err(outcome) => {
                    let lost = result.backend.is_lost();
                    self.settle_upload(prepared, outcome, lost, Instant::now());
                }
            }
        }
        self.backend = Some(result.backend);
    }

    /// Starts the worker for the key of `prepared`. `false` while it works, `true` when the
    /// system refused the thread.
    fn start(
        &mut self,
        prepared: &PreparedRay,
        frame: &BackendFrame<'_>,
        hdr: Option<&Arc<EnvironmentMap>>,
        wake: &Arc<LoopWake>,
    ) -> bool {
        let owned = OwnedFrame::new(frame, hdr);
        let prep = Arc::clone(&prepared.prep);
        let key = prepared.key;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        // A poisoned backend never serves again; the retry starts from a fresh device.
        // Held by both sides: a refused start drops the worker's closure, not the backend.
        let slot = Arc::new(Mutex::new(
            self.backend.take().filter(|backend| !backend.is_poisoned()),
        ));
        let worker_slot = Arc::clone(&slot);
        let (sender, task) = handover(Arc::clone(wake));
        let spawned = start_thread("ray-prepare", move || {
            let taken = worker_slot
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            let backend = taken.unwrap_or_else(|| {
                #[cfg(feature = "ui-harness")]
                if crate::harness_support::viewport_rendering_disabled() {
                    return WhittedGpuBackend::disabled();
                }
                // The startup shader cache build compiled its kernel; a device of its own only
                // without that build, or once that backend was taken.
                crate::bridge::shader_cache::take_ray_backend()
                    .unwrap_or_else(WhittedGpuBackend::acquire)
            });
            let frame = owned.as_frame();
            let finishes = ray_finishes(&frame);
            let scene = ray_scene(&frame, &finishes);
            let upload = backend.prepare_cancellable(&scene, frame.tools, &prep, &|| {
                worker_cancel.load(Ordering::Acquire)
            });
            sender.send(Prepared {
                key,
                backend,
                upload,
            });
        });
        match spawned {
            Ok(_) => {
                self.pending = Some(Pending { key, cancel, task });
                false
            }
            // Settled without a preparation: the processor draws, and the next frame tries
            // again with the backend it has.
            Err(error) => {
                self.backend = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
                tracing::warn!("the ray tracer could not be prepared: no worker thread ({error})");
                true
            }
        }
    }

    /// Settles an upload that did not happen for the key of `prepared`.
    ///
    /// A refusal counts like a decline (see `settle_decline`); a cancel says nothing about the
    /// scene and settles nothing.
    fn settle_upload(
        &mut self,
        prepared: &mut PreparedRay,
        outcome: GpuAccumulate,
        lost: bool,
        now: Instant,
    ) {
        let Some(reason) = outcome.decline_reason() else {
            return;
        };
        if outcome.refusal().is_some() {
            tracing::warn!(reason, "GPU refused the Ray-Traced upload");
        } else {
            tracing::debug!(reason, "GPU declined the Ray-Traced upload");
        }
        #[cfg(feature = "render-bench")]
        {
            prepared.gpu_decline_reason = Some(reason);
        }
        settle_decline(&mut self.retry, &mut prepared.gpu_declined, lost, now);
    }

    #[cfg(feature = "render-bench")]
    pub(super) fn drain_background_preparation(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.cancel.store(true, Ordering::Release);
            match pending.task.wait() {
                Some(result) => self.backend = Some(result.backend),
                None => self.retired = true,
            }
        }
    }

    pub(super) const fn backend(&self) -> Option<&WhittedGpuBackend> {
        self.backend.as_ref()
    }
    pub(super) const fn retired(&self) -> bool {
        self.retired
    }

    /// Gives the card up: every later frame is traced on the processor.
    pub(super) const fn retire(&mut self) {
        self.retired = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{
            fluorescence::Fluorescence,
            materials::GemMaterial,
            raytracer::{
                Camera, DEFAULT_FOV_DEG, DEFAULT_POSE, LightingPreset, build_plane_soa,
                surface::SurfaceScene,
            },
        },
        renderer::{engine::RayOptions, frame_scene::SceneError, whitted::WhittedPrep},
    };

    fn at(gate: &RetryGate, seconds: u64) -> Instant {
        gate.retry_at.expect("armed") + Duration::from_secs(seconds)
    }

    #[test]
    fn a_lost_decline_arms_the_gate_and_a_healthy_one_is_final_for_the_key() {
        let now = Instant::now();
        let mut gate = RetryGate::default();
        let mut declined = false;
        settle_decline(&mut gate, &mut declined, false, now);
        assert!(declined, "a healthy backend's decline stays with the key");
        assert!(!gate.cooling(now));

        declined = false;
        settle_decline(&mut gate, &mut declined, true, now);
        assert!(!declined, "a lost device is retried, not written off");
        assert!(gate.cooling(now), "the CPU route serves until the deadline");
        let just_before = (now + LOST_RETRY)
            .checked_sub(Duration::from_millis(1))
            .expect("the deadline is far from the clock origin");
        assert!(gate.cooling(just_before));
    }

    #[test]
    fn the_gate_reopens_once_after_the_deadline() {
        let mut gate = RetryGate::default();
        gate.arm(Instant::now());
        let after = at(&gate, 1);
        assert!(!gate.cooling(after));
        assert!(
            gate.retry_at.is_none(),
            "one retry per loss, not a standing bypass"
        );
        assert!(!gate.cooling(after));
    }

    fn frame_parts() -> (
        Camera,
        Vec<pleochroma::geometry::plane::GpuFacetPlane>,
        GemMaterial,
    ) {
        (
            Camera::new(
                DEFAULT_POSE.yaw,
                DEFAULT_POSE.pitch,
                DEFAULT_POSE.distance,
                DEFAULT_FOV_DEG,
            )
            .expect("the default pose is a valid camera"),
            StandardGemCuts::standard_round_brilliant(),
            GemMaterial::diamond(),
        )
    }

    fn frame<'a>(
        camera: &'a Camera,
        planes: &'a [pleochroma::geometry::plane::GpuFacetPlane],
        material: &'a GemMaterial,
    ) -> BackendFrame<'a> {
        BackendFrame {
            width: 4,
            height: 4,
            yaw: DEFAULT_POSE.yaw,
            pitch: DEFAULT_POSE.pitch,
            distance: DEFAULT_POSE.distance,
            camera,
            planes,
            tools: &[],
            fluorescence: Fluorescence::none(),
            facet_finishes: &[],
            surface: SurfaceScene::IDEAL,
            ray_surface_words: &[],
            material,
            max_bounces: 2,
            environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
            spp: 1,
            sample_offset: 0,
            scene_generation: None,
        }
    }

    fn prepared(frame: &BackendFrame<'_>) -> PreparedRay {
        let finishes = ray_finishes(frame);
        let prep = WhittedPrep::new(
            &ray_scene(frame, &finishes),
            frame.fluorescence,
            RayOptions::default(),
        )
        .expect("a plain scene")
        .into_owned_with_hdr(None);
        PreparedRay {
            key: (1, frame.width, frame.height, None, [0; 3]),
            prep: Arc::new(prep),
            planes: build_plane_soa(frame.planes),
            gpu: None,
            gpu_declined: false,
            #[cfg(feature = "render-bench")]
            gpu_decline_reason: None,
        }
    }

    /// A lost device must hand the frame to the CPU route at once: `poll` returns true
    /// without a worker, so Local Compute set to GPU never spins waiting for one.
    #[test]
    fn a_lost_device_waiting_out_its_deadline_is_ready_without_a_worker() {
        let (camera, planes, material) = frame_parts();
        let frame = frame(&camera, &planes, &material);
        let mut prepared = prepared(&frame);
        let mut gpu = RayGpu::default();
        gpu.retry.arm(Instant::now());
        assert!(gpu.poll(&mut prepared, &frame, None, &Arc::default()));
        assert!(gpu.pending.is_none(), "no worker per frame while lost");
        assert!(prepared.gpu.is_none());
        assert!(
            !prepared.gpu_declined,
            "the key is retried after the deadline"
        );
    }

    #[test]
    fn a_refused_upload_is_settled_for_its_key() {
        let (camera, planes, material) = frame_parts();
        let frame = frame(&camera, &planes, &material);
        let now = Instant::now();
        let refused = GpuAccumulate::Refused(SceneError::Buffer);
        let declined = GpuAccumulate::Declined("no");
        for (outcome, lost) in [
            (refused, false),
            (refused, true),
            (declined, false),
            (declined, true),
        ] {
            let mut gpu = RayGpu::default();
            let mut prepared = prepared(&frame);
            gpu.settle_upload(&mut prepared, outcome, lost, now);
            assert_eq!(prepared.gpu_declined, !lost, "{outcome:?}, lost {lost}");
            assert_eq!(
                gpu.retry.retry_at,
                lost.then(|| now + LOST_RETRY),
                "{outcome:?}, lost {lost}"
            );
            assert!(gpu.poll(&mut prepared, &frame, None, &Arc::default()));
            assert!(gpu.pending.is_none(), "{outcome:?}, lost {lost}");
        }

        let mut gpu = RayGpu::default();
        let mut prepared = prepared(&frame);
        gpu.settle_upload(&mut prepared, GpuAccumulate::Cancelled, false, now);
        assert!(!prepared.gpu_declined);
        assert!(gpu.retry.retry_at.is_none());
    }

    #[test]
    fn a_refused_frame_gives_the_gpu_up_for_its_key_only() {
        let (camera, planes, material) = frame_parts();
        let frame = frame(&camera, &planes, &material);
        for (lost, declined) in [(false, true), (true, false)] {
            let mut prepared = prepared(&frame);
            prepared.give_up_gpu(lost);
            assert_eq!(prepared.gpu_declined, declined, "lost {lost}");
            assert!(prepared.gpu.is_none());
        }
    }

    #[test]
    fn a_worker_that_was_refused_is_followed_by_no_other() {
        let (camera, planes, material) = frame_parts();
        let frame = frame(&camera, &planes, &material);
        let mut prepared = prepared(&frame);
        let mut gpu = RayGpu::default();
        let key = prepared.key;
        let wake: Arc<LoopWake> = Arc::default();
        let (sender, task) = handover(Arc::clone(&wake));
        sender.send(Prepared {
            key,
            backend: WhittedGpuBackend::disabled(),
            upload: Err(GpuAccumulate::Refused(SceneError::Buffer)),
        });
        gpu.pending = Some(Pending {
            key,
            cancel: Arc::default(),
            task,
        });
        assert!(gpu.poll(&mut prepared, &frame, None, &wake));
        assert!(prepared.gpu_declined);
        assert!(gpu.pending.is_none(), "no second worker");
        assert!(gpu.backend.is_some(), "the backend is kept");
    }

    #[test]
    fn preparation_resumes_after_the_deadline_and_settles_a_healthy_decline() {
        let (camera, planes, material) = frame_parts();
        let frame = frame(&camera, &planes, &material);
        let mut prepared = prepared(&frame);
        let mut gpu = RayGpu::default();
        // A disabled backend declines without touching a GPU and is not "lost".
        gpu.backend = Some(WhittedGpuBackend::disabled());
        gpu.retry.retry_at = Instant::now().checked_sub(Duration::from_secs(1));
        assert!(gpu.retry.retry_at.is_some());
        let wake: Arc<LoopWake> = Arc::default();
        assert!(
            !gpu.poll(&mut prepared, &frame, None, &wake),
            "the retry starts a worker"
        );
        assert!(gpu.pending.is_some());
        assert!(gpu.wait(
            &mut prepared,
            &frame,
            None,
            &wake,
            &AtomicBool::new(false)
        ));
        assert!(prepared.gpu.is_none());
        assert!(prepared.gpu_declined);
        assert!(gpu.retry.retry_at.is_none());
    }

    /// A cancel ends the wait while the worker still works; a worker that panicked ends it
    /// and gives the card up.
    #[test]
    fn the_ray_traced_preparation_is_waited_for_without_polling() {
        let (camera, planes, material) = frame_parts();
        let frame = frame(&camera, &planes, &material);
        let wake: Arc<LoopWake> = Arc::default();
        for (raised, held) in [(true, true), (false, false)] {
            let mut prepared = prepared(&frame);
            let mut gpu = RayGpu::default();
            let (sender, task) = handover::<Prepared>(Arc::clone(&wake));
            gpu.pending = Some(Pending {
                key: prepared.key,
                cancel: Arc::default(),
                task,
            });
            // A dropped sender is a worker that ended without a result.
            let sender = held.then_some(sender);
            let cancel = AtomicBool::new(raised);
            let ready = gpu.wait(&mut prepared, &frame, None, &wake, &cancel);
            assert_eq!(ready, !raised);
            assert_eq!(gpu.pending.is_some(), raised);
            assert_eq!(gpu.retired(), !raised);
            drop(sender);
        }
    }

    /// A refused worker thread keeps the backend, and the next frame starts a worker with it.
    #[test]
    fn a_refused_ray_worker_keeps_the_backend() {
        let (camera, planes, material) = frame_parts();
        let frame = frame(&camera, &planes, &material);
        let mut prepared = prepared(&frame);
        let mut gpu = RayGpu::default();
        gpu.backend = Some(WhittedGpuBackend::disabled());
        let wake: Arc<LoopWake> = Arc::default();

        let fault = crate::harness_support::refuse_next_thread("ray-prepare");
        assert!(gpu.poll(&mut prepared, &frame, None, &wake));
        assert!(fault.reached());
        assert!(gpu.pending.is_none());
        assert!(!gpu.retired());
        assert!(gpu.backend().is_some());
        assert!(!gpu.poll(&mut prepared, &frame, None, &wake));
    }
}
