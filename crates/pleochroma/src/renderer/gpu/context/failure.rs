//! Failure handling and start-call diagnostics of the `gpu` device acquisition.
//!
//! The device-lost and uncaptured-error handlers with the sticky failure text they fill, and
//! the logged adapter and device requests with the tracer lines of every start call. Split out
//! of `context.rs`, which keeps the context type and the acquisition itself.

mod loss_signal;

use super::GpuAcquireError;
use crate::diag::{self, Engine, Step, StepKind};
use loss_signal::LossSignal;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

/// A snapshot of the device failure. A decline rejects one operation, while a loss retires
/// the device and preserves its first diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::renderer) enum GpuFailure {
    Declined(String),
    Lost(String),
}

impl GpuFailure {
    pub(in crate::renderer::gpu) fn into_text(self) -> String {
        match self {
            Self::Declined(detail) => format!("{DECLINED_PREFIX}{detail}"),
            Self::Lost(detail) => detail,
        }
    }
}

#[derive(Default)]
struct FailureState {
    generation: u64,
    current: Option<GpuFailure>,
    loss_reported: bool,
}

impl FailureState {
    fn acknowledge(&mut self, generation: u64) -> bool {
        if self.generation != generation || !matches!(self.current, Some(GpuFailure::Declined(_))) {
            return false;
        }
        self.current = None;
        true
    }
}

/// Shared by all clones of a device context and its callbacks.
#[derive(Default)]
pub(in crate::renderer::gpu) struct FailureTracker {
    pending: AtomicBool,
    state: Mutex<FailureState>,
    loss_signal: LossSignal,
}

impl FailureTracker {
    pub(in crate::renderer::gpu) fn on_device_lost(
        &self,
        listener: impl FnOnce(&wgpu::DeviceLostReason, &str) + Send + 'static,
    ) {
        self.loss_signal.listen(listener);
    }

    fn device_lost(&self, reason: wgpu::DeviceLostReason, message: String) {
        let first = self.record(
            GpuFailure::Lost(format!("device lost ({reason:?}): {message}")),
            true,
        );
        if first {
            self.loss_signal.publish(reason, message);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FailureState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn observe(&self) -> Option<(u64, GpuFailure)> {
        if !self.pending.load(Ordering::Acquire) {
            return None;
        }
        let state = self.lock();
        Some((state.generation, state.current.clone()?))
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    fn acknowledge(&self, generation: u64) -> bool {
        let mut state = self.lock();
        let acknowledged = state.acknowledge(generation);
        if acknowledged {
            self.pending.store(false, Ordering::Release);
        }
        drop(state);
        acknowledged
    }

    pub(in crate::renderer::gpu) fn failure(&self) -> Option<GpuFailure> {
        self.observe().map(|(_, failure)| failure)
    }

    pub(in crate::renderer::gpu) fn take_decline(&self) -> Option<GpuFailure> {
        if !self.pending.load(Ordering::Acquire) {
            return None;
        }
        let mut state = self.lock();
        let failure = state.current.clone()?;
        let generation = state.generation;
        if state.acknowledge(generation) {
            // Stored while the lock is held: a `record` after the unlock must not be overwritten.
            self.pending.store(false, Ordering::Release);
        }
        drop(state);
        Some(failure)
    }

    /// The recorded failure that explains a failed operation, taking a decline. A decline is
    /// reported as recorded; a loss stays and keeps its first diagnostic, with `symptom` (the
    /// failure that followed it) appended. `None` when nothing was recorded.
    pub(in crate::renderer::gpu) fn root_cause(&self, symptom: Option<&str>) -> Option<GpuFailure> {
        match self.take_decline()? {
            GpuFailure::Lost(mut first) => {
                if let Some(symptom) = symptom {
                    first.push_str("; subsequent operation failed: ");
                    first.push_str(symptom);
                }
                Some(GpuFailure::Lost(first))
            }
            declined @ GpuFailure::Declined(_) => Some(declined),
        }
    }

    /// The failure a failed submission, copy, wait or map stands for.
    ///
    /// The one classification of every engine's early exits: the recorded failure decides
    /// ([`Self::root_cause`]); only a failure with nothing recorded is a loss named by
    /// `symptom`.
    pub(in crate::renderer::gpu) fn classify_failed_operation(&self, symptom: &str) -> GpuFailure {
        self.root_cause(Some(symptom))
            .unwrap_or_else(|| GpuFailure::Lost(symptom.to_owned()))
    }

    pub(in crate::renderer::gpu) fn record(&self, failure: GpuFailure, device_lost: bool) -> bool {
        let mut state = self.lock();
        // The generation only ever distinguishes "the failure a caller observed" from a later
        // one by equality, so it may wrap: a stale token matching again needs 2^64 failures
        // in between.
        state.generation = state.generation.wrapping_add(1);
        let append_loss = device_lost && !state.loss_reported;
        state.loss_reported |= device_lost;
        match (&mut state.current, failure) {
            (first @ None, failure) => *first = Some(failure),
            (Some(first @ GpuFailure::Declined(_)), GpuFailure::Lost(detail)) => {
                let first_text = first.clone().into_text();
                *first = GpuFailure::Lost(format!("{first_text}; {detail}"));
            }
            (Some(GpuFailure::Lost(first)), GpuFailure::Lost(detail)) if append_loss => {
                first.push_str("; ");
                first.push_str(&detail);
            }
            _ => {}
        }
        // Stored while the lock is held, so a reader that sees the flag finds the state.
        self.pending.store(true, Ordering::Release);
        drop(state);
        append_loss
    }

    #[cfg(test)]
    pub(in crate::renderer) fn record_test(&self, text: String) {
        if let Some(detail) = text.strip_prefix(DECLINED_PREFIX) {
            self.record(GpuFailure::Declined(detail.to_owned()), false);
        } else {
            self.record(GpuFailure::Lost(text), true);
        }
    }
}

/// Registers the callbacks shared by every acquisition path.
pub(in crate::renderer::gpu) fn install_failure_handlers(
    device: &wgpu::Device,
) -> Arc<FailureTracker> {
    let tracker = Arc::new(FailureTracker::default());
    let lost = Arc::clone(&tracker);
    device.set_device_lost_callback(move |reason, message| {
        tracing::warn!(?reason, %message, "wgpu device lost");
        lost.device_lost(reason, message);
    });

    let errors = Arc::clone(&tracker);
    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        tracing::error!(%error, "wgpu uncaptured device error");
        errors.record(classify_uncaptured(&error), false);
    }));
    tracker
}

/// Writes the tracer line of a graphics-card start call that begins.
fn note_call_start(engine: Engine, call: &str) {
    tracing::info!(
        target: diag::TRACER_TARGET,
        engine = engine.name(),
        call,
        state = "start",
        "GPU start"
    );
}

/// Writes the tracer line of a graphics-card start call that ended, with its time since `began`.
pub(in crate::renderer::gpu) fn note_call_done(engine: Engine, call: &str, began: u64) {
    tracing::info!(
        target: diag::TRACER_TARGET,
        engine = engine.name(),
        call,
        state = "done",
        ms = diag::process_ms().saturating_sub(began),
        "GPU start"
    );
}

/// Ends the preparation step, writes the tracer line of a failed start call, and passes the
/// failure on.
pub(in crate::renderer::gpu) fn start_failed(
    engine: Engine,
    call: &str,
    failure: GpuAcquireError,
) -> GpuAcquireError {
    let (GpuAcquireError::NoAdapter(text) | GpuAcquireError::RequestDevice(text)) = &failure;
    diag::clear_prepare(engine);
    tracing::warn!(
        target: diag::TRACER_TARGET,
        engine = engine.name(),
        call,
        state = "failed",
        error = %text,
        "GPU start"
    );
    failure
}

/// Requests the adapter as a breadcrumb step and records which adapter it is.
///
/// Shared by the Path-Traced and the Ray-Traced acquisition.
///
/// # Errors
///
/// [`GpuAcquireError::NoAdapter`] when no backend produces an adapter.
pub(in crate::renderer::gpu) async fn request_adapter_logged(
    instance: &wgpu::Instance,
    engine: Engine,
) -> Result<wgpu::Adapter, GpuAcquireError> {
    note_call_start(engine, "request_adapter");
    let began = diag::process_ms();
    let step = diag::enter(&Step {
        kind: StepKind::AdapterRequest,
        engine: Some(engine),
        label: "",
        class: "",
    });
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })
        .await
        .map_err(|error| {
            start_failed(
                engine,
                "request_adapter",
                GpuAcquireError::NoAdapter(format!("{error:?}")),
            )
        })?;
    drop(step);
    note_call_done(engine, "request_adapter", began);
    // Remember which driver this is, so the app can offer the RADV scheduler workaround
    // (`renderer::gpu_driver`) without touching wgpu itself.
    let info = adapter.get_info();
    crate::renderer::gpu_driver::record_adapter(&info.name, &info.driver, &info.driver_info);
    diag::record_adapter(&diag::adapter_facts(&adapter));
    Ok(adapter)
}

/// Requests the device as a breadcrumb step.
///
/// Shared by the Path-Traced and the Ray-Traced acquisition.
///
/// # Errors
///
/// [`GpuAcquireError::RequestDevice`] when the device cannot be created.
pub(in crate::renderer::gpu) async fn request_device_logged(
    adapter: &wgpu::Adapter,
    engine: Engine,
    descriptor: &wgpu::DeviceDescriptor<'_>,
) -> Result<(wgpu::Device, wgpu::Queue), GpuAcquireError> {
    note_call_start(engine, "request_device");
    let began = diag::process_ms();
    let step = diag::enter(&Step {
        kind: StepKind::DeviceRequest,
        engine: Some(engine),
        label: "",
        class: "",
    });
    let granted = adapter.request_device(descriptor).await.map_err(|error| {
        start_failed(
            engine,
            "request_device",
            GpuAcquireError::RequestDevice(format!("{error:?}")),
        )
    })?;
    drop(step);
    note_call_done(engine, "request_device", began);
    Ok(granted)
}

/// Starts the text of a failure that rejects one request without losing the device.
pub const DECLINED_PREFIX: &str = "request rejected: ";

/// Marks the text of an out-of-memory failure, so the frame engines tell it by a typed tag and
/// not by the wording of wgpu's error text.
pub const OUT_OF_MEMORY_TAG: &str = "[out of memory] ";

/// Classifies an uncaptured error independently of the text supplied by the driver.
pub(in crate::renderer::gpu) fn classify_uncaptured(error: &wgpu::Error) -> GpuFailure {
    match error {
        wgpu::Error::OutOfMemory { .. } => {
            GpuFailure::Declined(format!("{OUT_OF_MEMORY_TAG}{error}"))
        }
        wgpu::Error::Validation { .. } => GpuFailure::Declined(error.to_string()),
        wgpu::Error::Internal { .. } => GpuFailure::Lost(error.to_string()),
    }
}

#[cfg(test)]
mod tests;
