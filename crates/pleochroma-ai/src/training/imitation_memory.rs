//! Opt-in phase-boundary measurements accompanying the always-on source shape accounting.

use super::{Deserialize, Device, GradientsParams, Module, Serialize, Tensor, TrainError};
use crate::training::burn_model::BurnSetAttention;
use burn::module::{ModuleVisitor, Param};

/// Peak of samples taken at a training phase boundary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImitationMemorySample {
    /// Process resident bytes sampled from Linux procfs, when available.
    pub host_rss_bytes: Option<usize>,
    /// Burn device allocator live bytes sampled after synchronization, when available.
    pub device_live_bytes: Option<usize>,
    /// Burn allocator reservation at the same sample, including retained reusable blocks.
    pub device_reserved_bytes: Option<usize>,
}

impl ImitationMemorySample {
    fn record(&mut self, device: &Device) {
        self.host_rss_bytes = self.host_rss_bytes.max(process_status_bytes("VmRSS:"));
        if let Some(usage) = device.memory_pool_usage() {
            self.device_live_bytes = self.device_live_bytes.max(Some(
                usize::try_from(usage.bytes_in_use).unwrap_or(usize::MAX),
            ));
            self.device_reserved_bytes = self.device_reserved_bytes.max(Some(
                usize::try_from(usage.bytes_reserved).unwrap_or(usize::MAX),
            ));
        }
    }

    fn max_with(&mut self, other: Self) {
        self.host_rss_bytes = self.host_rss_bytes.max(other.host_rss_bytes);
        self.device_live_bytes = self.device_live_bytes.max(other.device_live_bytes);
        self.device_reserved_bytes = self.device_reserved_bytes.max(other.device_reserved_bytes);
    }
}

/// Opt-in memory snapshots of a training phase.
///
/// Phase totals include other live allocations in the same process or device allocator, such
/// as parameters, moments and partially accumulated gradients. Allocations that start and end
/// between snapshots may be absent from the sample maximum.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImitationMemoryDiagnostics {
    /// Whether phase measurements were requested.
    pub enabled: bool,
    /// Allocator baseline, preceding the first training slice.
    pub before_slices: ImitationMemorySample,
    /// After source upload and before forward, with the input slice still live.
    pub input_live: ImitationMemorySample,
    /// Allocator snapshot with the backward graph holding activations.
    pub forward_live: ImitationMemorySample,
    /// Allocator snapshot with accumulated gradients live, after each backward.
    pub gradient_live: ImitationMemorySample,
    /// Allocator snapshot after Adam and before returning round metrics.
    pub after_adam: ImitationMemorySample,
    /// Maximum of the sampled phase totals.
    pub sampled_peak: ImitationMemorySample,
    /// Process-wide Linux RSS high-water mark, including allocations predating the round.
    pub host_process_high_water_bytes: Option<usize>,
    /// Dedicated index and gather payload bytes. Direct slicing allocates neither.
    pub gather_payload_bytes: usize,
    /// Maximum payload of one materialized parameter gradient set, using actual tensor dtypes.
    /// This excludes backward intermediates and the concurrent accumulation set.
    pub parameter_gradient_payload_bytes: usize,
    /// Largest sampled device live-byte increase from uploaded input to the live forward graph.
    /// It includes loss intermediates and any lazy allocations made during forward.
    pub forward_device_live_increase_bytes: Option<usize>,
}

impl ImitationMemoryDiagnostics {
    pub(super) fn requested() -> Self {
        Self {
            enabled: std::env::var("PLEOCHROMA_IMITATION_MEASURE_MEMORY").as_deref() == Ok("1"),
            ..Self::default()
        }
    }

    pub(super) fn sample(
        &mut self,
        phase: fn(&mut Self) -> &mut ImitationMemorySample,
        device: &Device,
    ) -> Result<ImitationMemorySample, TrainError> {
        if self.enabled {
            sync_slice(device)?;
            let mut sample = ImitationMemorySample::default();
            sample.record(device);
            phase(self).max_with(sample);
            self.sampled_peak.max_with(sample);
            return Ok(sample);
        }
        Ok(ImitationMemorySample::default())
    }

    pub(super) fn observe_forward_growth(
        &mut self,
        before: ImitationMemorySample,
        forward: ImitationMemorySample,
    ) {
        let increase = forward
            .device_live_bytes
            .zip(before.device_live_bytes)
            .map(|(during, before)| during.saturating_sub(before));
        self.forward_device_live_increase_bytes =
            self.forward_device_live_increase_bytes.max(increase);
    }

    pub(super) fn observe_gradient_payload(
        &mut self,
        model: &BurnSetAttention,
        grads: &GradientsParams,
    ) {
        if self.enabled {
            let mut size = GradientPayload { grads, bytes: 0 };
            model.visit(&mut size);
            self.parameter_gradient_payload_bytes =
                self.parameter_gradient_payload_bytes.max(size.bytes);
        }
    }

    pub(super) fn finish(&mut self) {
        if self.enabled {
            self.host_process_high_water_bytes = process_status_bytes("VmHWM:");
        }
    }
}

struct GradientPayload<'a> {
    grads: &'a GradientsParams,
    bytes: usize,
}

impl ModuleVisitor for GradientPayload<'_> {
    fn visit_float<const D: usize>(&mut self, param: &Param<Tensor<D>>) {
        if let Some(grad) = self.grads.get::<D>(param.id) {
            let elements = grad.dims().into_iter().product::<usize>();
            self.bytes += elements * grad.dtype().size();
        }
    }
}

fn process_status_bytes(key: &str) -> Option<usize> {
    let source = std::fs::read_to_string("/proc/self/status").ok()?;
    let kib = source
        .lines()
        .find_map(|line| line.strip_prefix(key))?
        .split_whitespace()
        .next()?
        .parse::<usize>()
        .ok()?;
    kib.checked_mul(1024)
}

pub(super) fn sync_slice(device: &Device) -> Result<(), TrainError> {
    device.sync().map_err(|error| {
        TrainError::Tensor(format!(
            "imitation device synchronization failed: {error:?}"
        ))
    })
}
