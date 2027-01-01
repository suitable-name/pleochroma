//! Whole-pass Ray lane selection; measured useful work, including one-tap passes.
use super::{BackendFrame, HybridPacing, WhittedPrep, ray_finishes};
use crate::bridge::render_thread::gpu_backend::hash_workload_view;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::Duration,
};

type Options = (u32, u8, u8, [u32; 3]);
pub(super) struct RayPacing {
    pacing: HybridPacing,
    options: Option<Options>,
}
impl Default for RayPacing {
    fn default() -> Self {
        Self {
            pacing: HybridPacing::new(),
            options: None,
        }
    }
}
impl RayPacing {
    pub(super) fn prepare(&mut self, frame: &BackendFrame<'_>, prep: &WhittedPrep<'_>) {
        let options = (
            prep.max_depth,
            prep.taps,
            prep.chain_count,
            prep.chains.map(|chain| chain.n.to_bits()),
        );
        if self.options != Some(options) {
            self.pacing = HybridPacing::new();
            self.options = Some(options);
        }
        self.pacing
            .prepare_keyed(frame, || ray_workload_key(frame));
    }
    pub(super) fn cpu_wanted(&mut self) -> bool {
        self.pacing.needs_cpu_timing() || self.pacing.prefer_cpu()
    }
    pub(super) fn observe_cpu(&mut self, spp: u32, elapsed: Duration) {
        self.pacing.observe_cpu_only(spp, elapsed);
    }
    pub(super) fn observe_gpu(&mut self, spp: u32, elapsed: Duration) {
        self.pacing.observe_gpu_only(spp, elapsed);
    }
}

/// The Ray-Traced workload of `frame`: the shared view, the material as this tracer is handed
/// it and the finishes it reads. The orbit angle is left out, so measured rates survive camera
/// movement.
fn ray_workload_key(frame: &BackendFrame<'_>) -> u64 {
    let mut hash = DefaultHasher::new();
    hash_workload_view(frame, &mut hash);
    format!("{:?}", frame.material).hash(&mut hash);
    format!("{:?}", ray_finishes(frame)).hash(&mut hash);
    hash.finish()
}

#[cfg(test)]
mod tests;
