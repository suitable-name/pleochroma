//! Per-run accelerator ownership and explicit fallback diagnostics.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use pleochroma::{
    color::metrics::FinishedStone,
    geometry::ToolPrimitive,
    optics::{materials::GemMaterial, raytracer::LightingPreset},
};
use pleochroma_cut_core::optimize::ObjectiveFidelity;

use super::{
    OptimizerEnv, RetargetEnv,
    common::{EnvCore, EvalFailure},
};
use crate::{
    gpu_geometry::{GeometryDiagnostics, GpuGeometry},
    gpu_optics::{
        CudaOpticalScorer, FanExtent, OpticalDiagnostics, OpticalError, OpticalMeasurement,
        OpticalWork, ScoredOptics,
    },
    gpu_solid::{GpuSolid, SolidDiagnostics, SolidResult},
};

/// Arithmetic identity for geometry, projection and optical CUDA execution.
///
/// v9 uses damped box-constrained QR with bound release and a separate witness budget.
/// Projection screens require proofs and retarget travel uses synchronized authoritative
/// capture. Solids use binding-first face ownership, and CUDA optics use grouped CSG
/// boundaries, geometry-scaled ray tolerances and required measured poses.
pub const CUDA_ENVIRONMENT_MATH: &str = "cuda-env-v9";

/// The physical execution route and cumulative work of one training run.
#[derive(Clone, Debug, serde::Serialize)]
pub struct ExecutionSnapshot {
    /// Changes whenever the native environment math changes.
    pub revision: &'static str,
    /// Successfully evaluated candidate optical requests.
    pub cuda_optical_requests: u64,
    /// Unsupported optical requests explicitly routed to the CPU reference.
    pub cpu_optical_fallbacks: u64,
    /// Most recent unsupported optical input.
    pub last_fallback: Option<String>,
    /// First fatal accelerator error; these never become ordinary rejected moves.
    pub failure: Option<String>,
    /// CUDA optical batching, ray counts and host service timings.
    pub optics: OpticalDiagnostics,
    /// Projection support, launch and preservation-gate counters.
    pub geometry: GeometryDiagnostics,
    /// Solid enumeration, compact readbacks and explicit concave host work.
    pub solid: SolidDiagnostics,
}

/// Shared native CUDA services belonging to one run, never global process state.
pub struct EnvExecution {
    optics: CudaOpticalScorer,
    geometry: Arc<GpuGeometry>,
    solid: Arc<GpuSolid>,
    optical_requests: AtomicU64,
    optical_fallbacks: AtomicU64,
    last_fallback: Mutex<Option<String>>,
    failure: Mutex<Option<String>>,
    cancelled: Arc<AtomicBool>,
}

impl std::fmt::Debug for EnvExecution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnvExecution")
            .field("snapshot", &self.snapshot())
            .finish_non_exhaustive()
    }
}

impl EnvExecution {
    /// Compile native physics on the CUDA device used by the trainer.
    ///
    /// # Errors
    /// Returns missing CUDA/NVRTC support or kernel initialization errors.
    pub fn new_cuda(ordinal: usize) -> Result<Arc<Self>, String> {
        Self::new_cuda_scoped(ordinal, Arc::default())
    }

    /// Start native environment services with a run-owned cancellation flag.
    ///
    /// The caller sets the flag when retiring the run. Resource owners finish their
    /// active tile and release it safely. Use a fresh flag for a different run.
    ///
    /// # Errors
    /// Returns missing CUDA/NVRTC support or kernel initialization errors.
    pub fn new_cuda_scoped(
        ordinal: usize,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Arc<Self>, String> {
        let solid = GpuSolid::new_cuda_scoped(ordinal, Arc::clone(&cancelled))?;
        Ok(Arc::new(Self {
            optics: CudaOpticalScorer::new(ordinal, 128).map_err(|error| error.to_string())?,
            geometry: GpuGeometry::new_cuda_with_solid(ordinal, Arc::clone(&solid))?,
            solid,
            optical_requests: AtomicU64::new(0),
            optical_fallbacks: AtomicU64::new(0),
            last_fallback: Mutex::new(None),
            failure: Mutex::new(None),
            cancelled,
        }))
    }

    /// Return the first infrastructure failure, separate from physical invalidity.
    ///
    /// # Errors
    /// A failed CUDA launch, lost device or violated numerical contract stops the run.
    pub fn check(&self) -> Result<(), String> {
        self.geometry.check()?;
        self.solid.check()?;
        let failure = self
            .failure
            .lock()
            .map_err(|error| error.to_string())?
            .clone();
        if let Some(error) = failure {
            return Err(error);
        }
        self.optics.diagnostics().first_error.map_or(Ok(()), Err)
    }

    pub(super) fn check_work(&self) -> Result<(), EvalFailure> {
        self.check().map_err(|_| EvalFailure::NonFiniteScore)?;
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(EvalFailure::Cancelled);
        }
        Ok(())
    }

    /// Read work counters without waiting for the optical kernel's execution lock.
    #[must_use]
    pub fn snapshot(&self) -> ExecutionSnapshot {
        let geometry = self.geometry.diagnostics();
        let optics = self.optics.diagnostics();
        let solid = self.solid.diagnostics();
        let failure = self
            .failure
            .lock()
            .ok()
            .and_then(|reason| reason.clone())
            .or_else(|| geometry.last_failure.clone())
            .or_else(|| solid.last_failure.clone())
            .or_else(|| optics.first_error.clone());
        ExecutionSnapshot {
            revision: CUDA_ENVIRONMENT_MATH,
            cuda_optical_requests: self.optical_requests.load(Ordering::Relaxed),
            cpu_optical_fallbacks: self.optical_fallbacks.load(Ordering::Relaxed),
            last_fallback: self
                .last_fallback
                .lock()
                .ok()
                .and_then(|reason| reason.clone()),
            failure,
            optics,
            geometry,
            solid,
        }
    }

    pub(super) fn prepare_optics(
        self: &Arc<Self>,
        stone: FinishedStone<'_>,
        material: &GemMaterial,
        fidelity: ObjectiveFidelity,
        lighting: LightingPreset,
    ) -> Result<Option<PendingOptics>, EvalFailure> {
        self.check_work()?;
        match self.optics.supports(stone, material) {
            Ok(()) => {}
            Err(OpticalError::Unsupported(reason)) => {
                self.record_optical_fallback(reason);
                return Ok(None);
            }
            Err(error) => {
                self.latch_runtime_error(&error);
                return Err(EvalFailure::NonFiniteScore);
            }
        }
        // Match the reference's quantized f32 planes, not authored f64 geometry.
        let fan_planes: Vec<_> = stone
            .geometry()
            .planes
            .iter()
            .map(|plane| {
                (
                    glam::DVec3::new(
                        f64::from(plane.normal[0]),
                        f64::from(plane.normal[1]),
                        f64::from(plane.normal[2]),
                    ),
                    -f64::from(plane.d),
                )
            })
            .collect();
        let extent = self
            .solid
            .measure_extent(&fan_planes, &self.cancelled)
            .map_err(|error| solid_eval_failure(&error))?
            .filter(|extent| extent.width.is_finite() && extent.width > 0.0)
            .map_or(FanExtent::UNMEASURED, |extent| FanExtent {
                half_width: (extent.width * 0.5) as f32,
                bounding_radius: extent.radius as f32,
            });
        match self.optics.prepare_validated_with_width(
            stone,
            material,
            fidelity,
            lighting,
            extent,
            Some(&self.cancelled),
        ) {
            Ok(work) => {
                let mut pending = PendingOptics {
                    execution: Arc::clone(self),
                    work: Some(work),
                    result: None,
                };
                pending.poll();
                Ok(Some(pending))
            }
            Err(error) => {
                self.latch_runtime_error(&error);
                Err(EvalFailure::NonFiniteScore)
            }
        }
    }

    pub(super) fn record_optical_fallback(&self, reason: String) {
        self.optical_fallbacks.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut last) = self.last_fallback.lock() {
            *last = Some(reason);
        }
    }

    fn latch_runtime_error(&self, error: &OpticalError) {
        if error.is_service_failure() {
            self.optical_failure(error);
        }
    }

    fn optical_failure(&self, error: &OpticalError) {
        if let Ok(mut failure) = self.failure.lock()
            && failure.is_none()
        {
            *failure = Some(format!("native CUDA optical scoring failed: {error}"));
        }
    }

    pub(super) fn solid(
        &self,
        planes: &[(glam::DVec3, f64)],
        tools: &[ToolPrimitive],
    ) -> Result<SolidResult, EvalFailure> {
        self.check_work()?;
        self.solid
            .build_and_measure(planes, tools)
            .map_err(|error| solid_eval_failure(&error))
    }
}

fn solid_eval_failure(error: &str) -> EvalFailure {
    if error == crate::gpu_solid::ENUMERATION_CANCELLED {
        EvalFailure::Cancelled
    } else {
        EvalFailure::NonFiniteScore
    }
}

impl EnvCore {
    pub(super) fn set_execution(&mut self, execution: Arc<EnvExecution>) {
        self.space.set_gpu_geometry(Arc::clone(&execution.geometry));
        self.execution = Some(execution);
        self.invalidate_work();
    }
}

impl OptimizerEnv {
    /// Attach the run's accelerator while retaining the CPU geometry acceptance gates.
    pub fn set_execution(&mut self, execution: Arc<EnvExecution>) {
        self.core.set_execution(execution);
    }
}

impl RetargetEnv {
    /// Attach the run's accelerator while retaining the CPU geometry acceptance gates.
    pub fn set_execution(&mut self, execution: Arc<EnvExecution>) {
        self.core.set_execution(execution);
    }
}

impl EnvCore {
    pub(super) fn with_execution(
        design: pleochroma_cut_core::Design,
        gem: GemMaterial,
        settings: super::common::CoreSettings,
        reward: super::RewardConfig,
        execution: Option<Arc<EnvExecution>>,
    ) -> Result<Self, super::EnvError> {
        if execution.is_none() {
            return Self::new(design, gem, settings, reward);
        }
        Self::build(design, gem, settings, reward, None, execution)
    }
}

impl OptimizerEnv {
    /// Construct an episode whose baseline and candidate optics share the accelerator.
    ///
    /// # Errors
    /// As [`Self::new`]; the owner must also check [`EnvExecution::check`] for device failures.
    pub fn new_with_execution(
        design: pleochroma_cut_core::Design,
        config: super::OptimizerEnvConfig,
        execution: Option<Arc<EnvExecution>>,
    ) -> Result<Self, super::EnvError> {
        Self::build(design, config, None, execution)
    }
}

impl RetargetEnv {
    /// Construct an episode whose baseline and candidate optics share the accelerator.
    ///
    /// # Errors
    /// As [`Self::new`]; the owner must also check [`EnvExecution::check`] for device failures.
    pub fn new_with_execution(
        design: pleochroma_cut_core::Design,
        config: super::RetargetEnvConfig,
        execution: Option<Arc<EnvExecution>>,
    ) -> Result<Self, super::EnvError> {
        Self::build(design, config, None, execution)
    }
}

/// The runtime remains alive until all owned submissions have been completed or dropped.
pub(super) struct PendingOptics {
    execution: Arc<EnvExecution>,
    work: Option<OpticalWork>,
    result: Option<Result<ScoredOptics, EvalFailure>>,
}

/// The result when at least one pose was evaluated. No evaluated pose means the figures are the
/// "no geometry" ones ([`ScoredOptics::no_geometry`]); a score or a training sample never rests
/// on them (FX45, seen).
///
/// # Errors
///
/// [`EvalFailure::NonFiniteScore`] for a result with no pose.
pub(super) const fn require_poses(result: ScoredOptics) -> Result<ScoredOptics, EvalFailure> {
    if result.has_poses() {
        Ok(result)
    } else {
        Err(EvalFailure::NonFiniteScore)
    }
}

impl PendingOptics {
    pub(super) fn poll(&mut self) -> bool {
        if self.result.is_some() {
            return true;
        }
        let work = self.work.as_mut().expect("unfinished optical ticket");
        let result = match self.execution.optics.try_submit(work) {
            Ok(false) => return false,
            Ok(true) => {
                if !work.poll() {
                    return false;
                }
                self.work.take().expect("ready optical ticket").complete()
            }
            Err(error) => {
                drop(self.work.take());
                Err(error)
            }
        };
        // Account every native success once, including ready requests whose staged
        // work is later abandoned by its owner.
        self.result = Some(match result {
            Ok(result) => {
                self.execution
                    .optical_requests
                    .fetch_add(1, Ordering::Relaxed);
                if result.measurement == OpticalMeasurement::Complete {
                    require_poses(result)
                } else {
                    Err(EvalFailure::NonFiniteScore)
                }
            }
            Err(OpticalError::Cancelled) => Err(EvalFailure::Cancelled),
            Err(error) => {
                self.execution.latch_runtime_error(&error);
                Err(EvalFailure::NonFiniteScore)
            }
        });
        true
    }

    pub(super) fn complete(mut self) -> Result<ScoredOptics, EvalFailure> {
        if !self.poll() {
            self.execution.optical_failure(&OpticalError::Runtime(
                "optical request completed before readiness".into(),
            ));
            return Err(EvalFailure::NonFiniteScore);
        }
        let result = self.result.take().expect("ready optical result")?;
        self.execution.check_work()?;
        Ok(result)
    }
}

#[cfg(test)]
#[path = "runtime_poll_tests.rs"]
mod poll_tests;
