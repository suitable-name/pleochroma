//! The measured speeds of the processor and the card: the workload they belong to, and the
//! share each of them gets.

use super::{BackendFrame, dispatch::hash_workload_view};
use glam::Vec3;
use pleochroma::renderer::buffers::{GpuGemMaterial, GpuSurfaceScene};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Workload identity excludes orbit angle so comparable measured work survives camera
/// movement, and the pass size (`spp`): every `PassBudget` ramp step would otherwise be a
/// new workload, dropping the measured rates and the calibration on each doubling.
///
/// The sky axis of the lighting follows the orbit, so it is left out with the orbit angle.
///
/// Only for a frame that `BackendFrame::routes_to_gpu`: encoding any other material panics.
pub(super) fn workload_key(frame: &BackendFrame<'_>) -> u64 {
    let mut hash = DefaultHasher::new();
    hash_workload_view(frame, &mut hash);
    let surface = GpuSurfaceScene::from_scene(&frame.surface);
    let material = surface.apply_to_material(GpuGemMaterial::encode(frame.material));
    bytemuck::bytes_of(&material).hash(&mut hash);
    surface
        .encode_finishes(frame.facet_finishes, frame.planes.len() + frame.tools.len())
        .hash(&mut hash);
    hash.finish()
}

/// A lane changes only after a 15% throughput improvement over the retained lane.
const BACKEND_HYSTERESIS: f64 = 1.15;

/// A GPU at least this many times the CPU's rate runs the pass alone.
///
/// The GPU share is then 0.7 or more, the limit of the export's hybrid rule
/// (`export_thread::batch`). A split at a 0.91 share ran at 0.58 times GPU-only speed. The
/// rates are measured in the shared passes themselves, so a GPU slowed by the CPU threads
/// would otherwise never show up as a loss.
const MAX_GPU_TO_CPU_FOR_SHARING: f64 = 7.0 / 3.0;

/// Rates are samples per full image per second; both lanes use the same resolution.
pub(in crate::bridge::render_thread) struct HybridPacing {
    cost_key: Option<u64>,
    pub(super) gpu_rate: Option<f64>,
    pub(super) cpu_rate: Option<f64>,
    pub(super) gpu_dead: bool,
    cpu_preferred: bool,
    calibration: Option<super::calibration::Calibration>,
    costs: std::collections::VecDeque<(u64, Option<f64>, Option<f64>)>,
    pub(super) cpu_scratch: Vec<Vec3>,
    /// The memoised workload key.
    key_memo: KeyMemo,
}

/// What of a frame the workload key still depends on once its scene generation is known:
/// the generation, the size, the bounce limit, the camera's distance and field of view, and
/// the stone-shadow map's key (a map arrives or is replaced without a generation bump).
type KeyInputs = (u64, u32, u32, u32, u32, u32, Option<u64>);

/// The last [`workload_key`] with the cheap inputs it was computed for: a frame of the same
/// scene generation, size, bounce limit, camera and shadow map is the same workload, so it is
/// not hashed again.
#[derive(Default)]
pub(super) struct KeyMemo {
    memo: Option<(KeyInputs, u64)>,
    /// How many workload keys were hashed (a test seam; per instance, so parallel tests cannot
    /// disturb the count).
    #[cfg(test)]
    hashes: usize,
}

impl KeyMemo {
    pub(super) const fn new() -> Self {
        Self {
            memo: None,
            #[cfg(test)]
            hashes: 0,
        }
    }

    /// The workload key of `frame`, hashed only when its scene generation (or size, bounce
    /// limit, camera or shadow map) differs from the previous frame's. A frame without a
    /// generation is always hashed.
    pub(super) fn key(&mut self, frame: &BackendFrame<'_>) -> u64 {
        self.key_with(frame, || workload_key(frame))
    }

    /// [`Self::key`] with the caller's hash of `frame`, under the same reuse rule. One memo
    /// serves one kind of identity.
    fn key_with(&mut self, frame: &BackendFrame<'_>, hash: impl FnOnce() -> u64) -> u64 {
        let inputs = frame.scene_generation.map(|generation| {
            (
                generation,
                frame.width,
                frame.height,
                frame.max_bounces,
                frame.distance.to_bits(),
                frame.camera.fov_tan.to_bits(),
                frame.environment.tray_shadow().map(|map| map.key().0),
            )
        });
        if let (Some(inputs), Some((memo, key))) = (inputs, self.memo)
            && inputs == memo
        {
            return key;
        }
        #[cfg(test)]
        {
            self.hashes += 1;
        }
        let key = hash();
        self.memo = inputs.map(|inputs| (inputs, key));
        key
    }

    /// How many workload keys were hashed.
    #[cfg(test)]
    pub(super) const fn hashes(&self) -> usize {
        self.hashes
    }
}

impl HybridPacing {
    pub(in crate::bridge::render_thread) const fn new() -> Self {
        Self {
            cost_key: None,
            gpu_rate: None,
            cpu_rate: None,
            gpu_dead: false,
            cpu_preferred: false,
            calibration: None,
            costs: std::collections::VecDeque::new(),
            cpu_scratch: Vec::new(),
            key_memo: KeyMemo::new(),
        }
    }

    /// How many workload keys [`Self::prepare_frame`] hashed.
    #[cfg(test)]
    pub(super) const fn key_hashes(&self) -> usize {
        self.key_memo.hashes()
    }

    /// Retain useful timings while orbiting, but never carry a cheap material's
    /// CPU/GPU split into a different resolution, optical material or bounce limit.
    pub(in crate::bridge::render_thread) fn prepare_frame(&mut self, frame: &BackendFrame<'_>) {
        // A scene the card never gets has no speed to compare, and its material cannot be
        // encoded.
        let key = frame.routes_to_gpu().then(|| self.key_memo.key(frame));
        self.change_workload(key);
    }

    /// [`Self::prepare_frame`] for a tracer with its own workload identity: `hash` names the
    /// work of `frame`, which that tracer can draw. It asks nothing of the Path-Traced route.
    pub(in crate::bridge::render_thread) fn prepare_keyed(
        &mut self,
        frame: &BackendFrame<'_>,
        hash: impl FnOnce() -> u64,
    ) {
        let key = self.key_memo.key_with(frame, hash);
        self.change_workload(Some(key));
    }

    /// Files the rates of the workload left behind and takes those of `key`.
    fn change_workload(&mut self, key: Option<u64>) {
        if self.cost_key == key {
            return;
        }
        if let Some(previous) = self.cost_key {
            self.costs.retain(|(key, _, _)| *key != previous);
            self.costs
                .push_front((previous, self.gpu_rate, self.cpu_rate));
            self.costs.truncate(8);
        }
        self.cost_key = key;
        let cached = key.and_then(|key| self.costs.iter().find(|(cached, _, _)| *cached == key));
        self.gpu_rate = cached.and_then(|(_, gpu, _)| *gpu);
        self.cpu_rate = cached.and_then(|(_, _, cpu)| *cpu);
        self.cpu_preferred = false;
        if let Some(calibration) = &self.calibration {
            calibration.cancel();
        }
        self.gpu_dead = false;
    }

    pub(super) fn gpu_share(&self, spp: u32) -> Option<u32> {
        if self.gpu_dead || spp < 2 {
            return None;
        }
        let (gpu, cpu) = (self.gpu_rate?, self.cpu_rate?);
        if gpu >= cpu * MAX_GPU_TO_CPU_FOR_SHARING {
            return None;
        }
        let fastest_alone = f64::from(spp) / gpu.max(cpu);
        // Whole-sample lanes have a join/merge cost. Require a measurable benefit;
        // a slow GPU should not drag a fast CPU into an unhelpful shared pass.
        (1..spp)
            .filter_map(|gpu_share| {
                let predicted =
                    (f64::from(gpu_share) / gpu).max(f64::from(spp - gpu_share) / cpu) + 0.005;
                (predicted < fastest_alone * 0.9).then_some((gpu_share, predicted))
            })
            .min_by(|(_, left), (_, right)| left.total_cmp(right))
            .map(|(share, _)| share)
    }

    pub(in crate::bridge::render_thread) fn prefer_cpu(&mut self) -> bool {
        if let (Some(gpu), Some(cpu)) = (self.gpu_rate, self.cpu_rate) {
            if cpu > gpu * BACKEND_HYSTERESIS {
                self.cpu_preferred = true;
            }
            if gpu > cpu * BACKEND_HYSTERESIS {
                self.cpu_preferred = false;
            }
        }
        self.cpu_preferred
    }

    pub(super) fn poll_calibration(
        &mut self,
        frame: &BackendFrame<'_>,
        shared_hdr: Option<&std::sync::Arc<pleochroma::renderer::env_map::EnvironmentMap>>,
    ) {
        if self
            .calibration
            .as_ref()
            .is_some_and(super::calibration::Calibration::finished)
            && let Some(calibration) = self.calibration.take()
            && let Some((key, rate)) = calibration.finish()
            && self.cost_key == Some(key)
            && self.cpu_rate.is_none()
        {
            self.cpu_rate = Some(rate);
        }
        if self.cpu_rate.is_none()
            && self.calibration.is_none()
            && let Some(key) = self.cost_key
        {
            self.calibration = Some(super::calibration::Calibration::start(
                key, frame, shared_hdr,
            ));
        }
    }

    #[cfg(feature = "render-bench")]
    pub(in crate::bridge::render_thread) fn drain_background_calibration(&mut self) {
        if let Some(calibration) = self.calibration.take() {
            calibration.cancel();
            let _ = calibration.finish();
        }
    }

    pub(super) fn prepare_scratch(&mut self, pixels: usize) {
        self.cpu_scratch.clear();
        self.cpu_scratch.resize(pixels, Vec3::ZERO);
    }

    pub(in crate::bridge::render_thread) fn observe_gpu_only(
        &mut self,
        spp: u32,
        elapsed: std::time::Duration,
    ) {
        Self::blend(&mut self.gpu_rate, spp, elapsed);
        self.gpu_dead = false;
    }

    pub(in crate::bridge::render_thread) fn observe_cpu_only(
        &mut self,
        spp: u32,
        elapsed: std::time::Duration,
    ) {
        Self::blend(&mut self.cpu_rate, spp, elapsed);
    }

    pub(in crate::bridge::render_thread) const fn needs_cpu_timing(&self) -> bool {
        self.cpu_rate.is_none()
    }

    pub(super) fn blend(slot: &mut Option<f64>, spp: u32, elapsed: std::time::Duration) {
        if spp != 0 {
            let rate = f64::from(spp) / elapsed.as_secs_f64().max(1e-9);
            *slot = Some(slot.map_or(rate, |previous| previous.mul_add(0.7, rate * 0.3)));
        }
    }
}

#[cfg(test)]
mod tests;
