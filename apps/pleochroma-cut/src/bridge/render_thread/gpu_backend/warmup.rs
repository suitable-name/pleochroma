//! One retained preparation worker; no radiance enters the live accumulator.
use super::{BackendFrame, GpuBackend, ViewportGpu, owned_frame::OwnedFrame};
use crate::{
    bridge::render_thread::handover::{Arrival, Handover, handover},
    gui::thread_start::start_thread,
};
use pleochroma::{optics::raytracer::EnvironmentSource, renderer::gpu_backend::GpuPreparationKey};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// What a frame needs prepared before the card may take it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Needs {
    kernels: GpuPreparationKey,
    /// The address of the HDR map it is lit with. A new map at the same address would only be
    /// uploaded by the pass itself.
    hdr_map: Option<usize>,
}

impl Needs {
    fn of(frame: &BackendFrame<'_>) -> Self {
        let hdr_map = match frame.environment {
            EnvironmentSource::HdrMap { map, .. } => Some(std::ptr::from_ref(map).addr()),
            EnvironmentSource::Studio { .. } => None,
        };
        Self {
            kernels: GpuBackend::preparation_key(&frame.gpu_scene(None)),
            hdr_map,
        }
    }
}

/// What the kept backend is prepared for: every kernel so far, and the last HDR map.
#[derive(Default)]
struct Prepared {
    kernels: Vec<GpuPreparationKey>,
    hdr_map: Option<usize>,
    /// The renderer the kernels were compiled by (`GpuBackend::renderer_epoch`).
    epoch: u64,
}

impl Prepared {
    fn covers(&self, needs: Needs, epoch: u64) -> bool {
        self.epoch == epoch
            && self.kernels.contains(&needs.kernels)
            && needs.hdr_map.is_none_or(|map| self.hdr_map == Some(map))
    }

    fn add(&mut self, needs: Needs, epoch: u64) {
        if self.epoch != epoch {
            *self = Self {
                epoch,
                ..Self::default()
            };
        }
        if !self.kernels.contains(&needs.kernels) {
            self.kernels.push(needs.kernels);
        }
        if needs.hdr_map.is_some() {
            self.hdr_map = needs.hdr_map;
        }
    }
}

/// Whether what a finished preparation compiled is remembered.
const fn remembers(lost: bool, cancelled: bool) -> bool {
    !lost && !cancelled
}

/// What a poll does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Ready,
    Prepare,
}

/// `lost` and `due` are the backend's own answers. A lost device is brought back by a
/// preparation; until that is due, the pass is declined at once and the processor draws.
const fn next_step(lost: bool, due: bool, covered: bool) -> Next {
    let ready = if lost { !due } else { covered };
    if ready { Next::Ready } else { Next::Prepare }
}

/// The body of the "gpu-prepare" thread: compiles what `owned` needs and returns the backend
/// the loop takes back.
fn prepare(
    acquire: bool,
    retained: Arc<GpuBackend>,
    owned: &OwnedFrame,
    cancel: &AtomicBool,
) -> Arc<GpuBackend> {
    #[cfg(feature = "ui-harness")]
    if crate::harness_support::viewport_rendering_disabled() {
        return Arc::new(GpuBackend::disabled());
    }
    // The startup shader cache build's backend, whose kernels it compiles or has compiled;
    // a device of its own only without that build.
    let gpu = if acquire {
        crate::bridge::shader_cache::path_backend()
            .unwrap_or_else(|| Arc::new(GpuBackend::acquire()))
    } else {
        retained
    };
    if !cancel.load(Ordering::Acquire) {
        // Asked for here: the preparation itself tries only for a scene it admits, and a
        // recovery that stays due would start one thread after the other.
        let _ = gpu.try_recover();
        let frame = owned.as_frame();
        let scene = frame.gpu_scene(None);
        let _ =
            gpu.prepare_geom_surface_cancellable(&scene, frame.tools, &frame.surface, cancel);
    }
    gpu
}

#[derive(Default)]
pub(super) struct PathWarmup {
    started: bool,
    pub(super) task: Option<Handover<(Needs, Arc<GpuBackend>)>>,
    prepared: Prepared,
    pub(super) cancel: Arc<AtomicBool>,
}

impl PathWarmup {
    pub(super) fn new(already_acquired: bool) -> Self {
        Self {
            started: already_acquired,
            task: None,
            prepared: Prepared::default(),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Drop for PathWarmup {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl ViewportGpu {
    /// Whether it is settled that there is no graphics card to use. Before the first
    /// preparation has ended the answer is not known and this is `false`.
    pub(super) fn has_no_card(&self) -> bool {
        !GpuBackend::BUILT_IN
            || (self.warmup.started && self.warmup.task.is_none() && !self.gpu.has_renderer())
    }

    /// Starts lazily, so selecting CPU creates neither a GPU device nor a compiler.
    ///
    /// The kernels depend on the material's class, the tray variant and the bounce limit only,
    /// so a new size, light, exposure, zoom, pose or stone needs no new preparation.
    pub(super) fn poll_preparation(&mut self, frame: &BackendFrame<'_>) -> bool {
        if self.card.retired {
            return true;
        }
        match self.warmup.task.as_ref().map(Handover::poll) {
            Some(Arrival::Pending) => return false,
            Some(Arrival::Ready((needs, gpu))) => {
                self.warmup.task = None;
                self.land_preparation(needs, gpu);
            }
            Some(Arrival::Lost) => {
                self.lose_preparation();
                return true;
            }
            None => {}
        }
        let needs = Needs::of(frame);
        let covered = self.warmup.prepared.covers(needs, self.gpu.renderer_epoch());
        if next_step(self.gpu.is_lost(), self.gpu.recovery_due(), covered) == Next::Ready {
            return true;
        }
        self.start_preparation(needs, frame)
    }

    /// Takes back the backend of a finished preparation and remembers what it compiled.
    fn land_preparation(&mut self, needs: Needs, gpu: Arc<GpuBackend>) {
        self.gpu = gpu;
        let cancelled = self.warmup.cancel.load(Ordering::Acquire);
        if remembers(self.gpu.is_lost(), cancelled) {
            let epoch = self.gpu.renderer_epoch();
            self.warmup.prepared.add(needs, epoch);
        }
        self.card.preparing = false;
        self.note_card_works();
    }

    /// The helper panicked: its backend is gone, and the card is given up.
    fn lose_preparation(&mut self) {
        self.warmup.task = None;
        self.card.preparing = false;
        self.retire();
    }

    /// Starts the helper for `needs`. `false` while it works, `true` when the system refused
    /// the thread.
    fn start_preparation(&mut self, needs: Needs, frame: &BackendFrame<'_>) -> bool {
        let acquire = !self.warmup.started;
        self.warmup.started = true;
        let owned = OwnedFrame::new(frame, self.shared_hdr.as_ref());
        let cancel = Arc::clone(&self.warmup.cancel);
        let retained = std::mem::replace(&mut self.gpu, Arc::new(GpuBackend::disabled()));
        let kept = Arc::clone(&retained);
        let (sender, task) = handover(Arc::clone(&self.wake));
        let spawned = start_thread("gpu-prepare", move || {
            sender.send((needs, prepare(acquire, retained, &owned, &cancel)));
        });
        match spawned {
            Ok(_) => {
                self.warmup.task = Some(task);
                self.card.preparing = true;
                self.card.refused = None;
                false
            }
            // Settled without a preparation: the frame draws on the processor or prepares
            // in place, and the next one tries again.
            Err(error) => {
                self.gpu = kept;
                self.warmup.started = !acquire;
                self.card.preparing = false;
                self.card.refused = Some(format!(
                    "The graphics card could not be prepared: the worker thread could not be \
                     created ({error})."
                ));
                true
            }
        }
    }

    /// Benchmark case boundaries must not overlap detached compiler/probe work.
    #[cfg(feature = "render-bench")]
    pub(in crate::bridge::render_thread) fn drain_background_preparation(
        &mut self,
        pacing: &mut super::HybridPacing,
    ) {
        self.warmup.cancel.store(true, Ordering::Release);
        if let Some(task) = self.warmup.task.take() {
            match task.wait() {
                Some((needs, gpu)) => self.land_preparation(needs, gpu),
                None => self.lose_preparation(),
            }
        }
        self.warmup.cancel.store(false, Ordering::Release);
        pacing.drain_background_calibration();
    }

    pub(in crate::bridge::render_thread) fn set_shared_hdr(
        &mut self,
        hdr: Option<Arc<pleochroma::renderer::env_map::EnvironmentMap>>,
    ) {
        self.shared_hdr = hdr;
    }

    pub(super) fn wait_preparation(
        &mut self,
        frame: &BackendFrame<'_>,
        cancel: &AtomicBool,
    ) -> bool {
        loop {
            // Read before the questions, so an end or a cancel in between is not missed.
            let seen = self.wake.epoch();
            if cancel.load(Ordering::Acquire) {
                return false;
            }
            if self.poll_preparation(frame) {
                return !cancel.load(Ordering::Acquire);
            }
            self.wake.wait_after(seen);
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_wait;
