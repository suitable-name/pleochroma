//! Explicit backend constructors for [`BurnTrainer`].
//!
//! CUDA is an opt-in native `CubeCL` backend. The default features and the WGPU/CPU constructors do
//! not depend on CUDA availability.

use burn::{prelude::*, tensor::TensorData};
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{BurnTrainer, ModelShape, PpoConfig, TrainError, burn_model::host_vec};

impl BurnTrainer {
    /// Create a trainer targeting the GPU through WebGPU / Vulkan / DX12.
    ///
    /// # Errors
    ///
    /// [`TrainError::DeviceUnavailable`] when no usable adapter exists or backend initialization
    /// fails. Use [`Self::new_auto`] to permit CPU fallback.
    pub fn new_gpu(shape: ModelShape, config: PpoConfig) -> Result<Self, TrainError> {
        Self::with_wgpu(
            shape,
            config,
            || Device::wgpu(burn::tensor::DeviceKind::default()),
            probe_device,
            initialize_wgpu_trainer,
        )
    }

    fn with_wgpu(
        shape: ModelShape,
        config: PpoConfig,
        select: impl FnOnce() -> Device,
        probe: impl FnOnce(&Device) -> Result<(), TrainError>,
        initialize: impl FnOnce(ModelShape, PpoConfig, &Device) -> Result<Self, TrainError>,
    ) -> Result<Self, TrainError> {
        shape.validate(&config)?;
        let device = wgpu_phase("adapter selection", || Ok(select()))?;
        wgpu_phase("tensor probe", || probe(&device))?;
        wgpu_phase("model initialization", || {
            initialize(shape, config, &device)
        })
    }

    /// Create a trainer targeting CPU SIMD (Flex).
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn new_cpu(shape: ModelShape, config: PpoConfig) -> Result<Self, TrainError> {
        Self::new(shape, config, Device::flex())
    }

    /// Create a trainer on WGPU when it works, otherwise on CPU.
    ///
    /// The second tuple element carries the reason WGPU was skipped (`None` when it is in use);
    /// the caller is expected to log it as a warning. This method does not probe CUDA.
    ///
    /// # Errors
    ///
    /// As [`Self::new`]; a WGPU failure alone is not an error here.
    pub fn new_auto(
        shape: ModelShape,
        config: PpoConfig,
    ) -> Result<(Self, Option<TrainError>), TrainError> {
        Self::with_auto(shape, config, Self::new_gpu)
    }

    fn with_auto(
        shape: ModelShape,
        config: PpoConfig,
        build_gpu: impl FnOnce(ModelShape, PpoConfig) -> Result<Self, TrainError>,
    ) -> Result<(Self, Option<TrainError>), TrainError> {
        shape.validate(&config)?;
        match build_gpu(shape, config.clone()) {
            Ok(t) => Ok((t, None)),
            Err(gpu_err @ TrainError::DeviceUnavailable(_)) => {
                Self::new_cpu(shape, config).map(|t| (t, Some(gpu_err)))
            }
            Err(other) => Err(other),
        }
    }

    /// Create a trainer using native CUDA device index 0.
    ///
    /// This explicit constructor never falls back to WGPU or CPU. CUDA support is optional and can
    /// be enabled for this crate with the `cuda` feature (`--features cuda`); when that feature is
    /// absent, this method returns an actionable [`TrainError::DeviceUnavailable`] error. The
    /// selected device is the CUDA hardware index 0 as interpreted by Burn 0.22.
    ///
    /// # Errors
    ///
    /// [`TrainError::InvalidConfig`] for invalid PPO settings, dimensions or tier count;
    /// [`TrainError::DeviceUnavailable`] when the CUDA feature is absent, the device probe fails,
    /// CUDA trainer initialization fails, or backend initialization panics.
    pub fn new_cuda(shape: ModelShape, config: PpoConfig) -> Result<Self, TrainError> {
        shape.validate(&config)?;

        #[cfg(not(feature = "cuda"))]
        {
            let _ = (shape, config);
            Err(TrainError::DeviceUnavailable(
                "CUDA support is disabled in this build; rebuild pleochroma-ai with `--features cuda`"
                    .into(),
            ))
        }

        #[cfg(feature = "cuda")]
        {
            let attempt = catch_unwind(AssertUnwindSafe(|| {
                let device = Device::cuda(0);
                probe_cuda_device(&device)?;
                Self::new(shape, config, device).map_err(map_cuda_initialization_error)
            }));
            match attempt {
                Ok(result) => result,
                Err(payload) => Err(TrainError::DeviceUnavailable(format!(
                    "CUDA device 0 panic while probing or initializing: {}",
                    panic_message(&payload, "unknown backend panic")
                ))),
            }
        }
    }
}

fn wgpu_phase<T>(
    phase: &str,
    run: impl FnOnce() -> Result<T, TrainError>,
) -> Result<T, TrainError> {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Err(TrainError::Tensor(cause) | TrainError::DeviceUnavailable(cause))) => Err(
            TrainError::DeviceUnavailable(format!("WGPU {phase}: {cause}")),
        ),
        Ok(result) => result,
        Err(payload) => Err(TrainError::DeviceUnavailable(format!(
            "WGPU {phase}: {}",
            panic_message(&payload, "unknown backend panic")
        ))),
    }
}

fn initialize_wgpu_trainer(
    shape: ModelShape,
    config: PpoConfig,
    device: &Device,
) -> Result<BurnTrainer, TrainError> {
    let trainer = BurnTrainer::new(shape, config, device.clone())?;
    let model = trainer.rollout_model();
    let output = model.forward(
        Tensor::zeros([1, 1, shape.d_tier], device),
        Tensor::zeros([1, shape.d_global], device),
        Tensor::ones([1, 1], device),
    );
    // Reading each head forces the submitted forward and its lazy parameter initializers to run.
    let values = Tensor::cat(
        vec![
            output.mean.reshape([1]),
            output.log_std.reshape([1]),
            output.value.reshape([1]),
            output.sensitivities.reshape([crate::env::N_COMPONENTS]),
            output.gain.reshape([1]),
        ],
        0,
    );
    let values = host_vec(values)?;
    if values.len() != 4 + crate::env::N_COMPONENTS || !values.iter().all(|value| value.is_finite())
    {
        return Err(TrainError::DeviceUnavailable(
            "initial forward returned non-finite model outputs".into(),
        ));
    }
    Ok(trainer)
}

/// A native probe failure is a device-availability problem even if Burn reports it as a generic
/// tensor readback error.
#[cfg(feature = "cuda")]
fn probe_cuda_device(device: &Device) -> Result<(), TrainError> {
    probe_device(device).map_err(|error| {
        TrainError::DeviceUnavailable(format!("CUDA device 0 probe failed: {error}"))
    })?;

    // Exercise a math kernel (the LLVM backend needs CUDA's libdevice for math intrinsics),
    // matrix multiplication and autodiff without warming up the full model.
    let autodiff_device = device.clone().autodiff();
    let input = Tensor::<2>::from_data(
        TensorData::new(vec![0.25f32, 0.5, 0.75, 1.0], [2, 2]),
        &autodiff_device,
    )
    .require_grad();
    let loss = input.clone().sin().matmul(input.clone()).sum();
    let gradients = loss.backward();
    let gradient = input.grad(&gradients).ok_or_else(|| {
        TrainError::DeviceUnavailable("CUDA device 0 autodiff probe returned no gradient".into())
    })?;
    let values = host_vec(gradient).map_err(|error| {
        TrainError::DeviceUnavailable(format!("CUDA device 0 autodiff probe failed: {error}"))
    })?;
    if values.len() == 4
        && values.iter().all(|value| value.is_finite())
        && values.iter().any(|value| *value != 0.0)
    {
        Ok(())
    } else {
        Err(TrainError::DeviceUnavailable(format!(
            "CUDA device 0 autodiff probe returned invalid gradients: {values:?}"
        )))
    }
}

/// Run a one-element tensor operation to prove the selected device works.
fn probe_device(device: &Device) -> Result<(), TrainError> {
    let t =
        Tensor::<2>::from_data(TensorData::new(vec![1.0f32, 2.0], [1, 2]), device).add_scalar(1.0);
    let values = host_vec(t)?;
    if values == [2.0, 3.0] {
        Ok(())
    } else {
        Err(TrainError::DeviceUnavailable(format!(
            "device probe returned {values:?}, expected [2.0, 3.0]"
        )))
    }
}

#[cfg(feature = "cuda")]
fn map_cuda_initialization_error(error: TrainError) -> TrainError {
    match error {
        invalid @ TrainError::InvalidConfig(_) => invalid,
        unavailable @ TrainError::DeviceUnavailable(_) => unavailable,
        other => {
            TrainError::DeviceUnavailable(format!("CUDA trainer initialization failed: {other}"))
        }
    }
}

fn panic_message(payload: &Box<dyn std::any::Any + Send>, fallback: &str) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|value| (*value).to_owned())
        })
        .unwrap_or_else(|| fallback.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::{GLOBAL_DIM, TIER_DIM};

    fn shape() -> ModelShape {
        ModelShape {
            d_tier: TIER_DIM,
            d_global: GLOBAL_DIM,
            d_model: 8,
            num_heads: 2,
            num_layers: 1,
            max_tiers: 2,
        }
    }

    #[test]
    fn auto_falls_back_only_for_wgpu_failures_at_each_initialization_phase() {
        for failure in ["adapter", "readback", "initialization"] {
            let build = |shape, config| {
                BurnTrainer::with_wgpu(
                    shape,
                    config,
                    || {
                        assert_ne!(failure, "adapter", "adapter unavailable");
                        Device::flex()
                    },
                    |device| {
                        if failure == "readback" {
                            Err(TrainError::Tensor("bad probe readback".into()))
                        } else {
                            probe_device(device)
                        }
                    },
                    |shape, config, device| {
                        assert_ne!(failure, "initialization", "initialization panicked");
                        initialize_wgpu_trainer(shape, config, device)
                    },
                )
            };
            let result = build(shape(), PpoConfig::default());
            assert!(matches!(result, Err(TrainError::DeviceUnavailable(_))));
            let (trainer, warning) =
                BurnTrainer::with_auto(shape(), PpoConfig::default(), build).unwrap();
            assert!(warning.unwrap().to_string().contains(failure));
            let (state, counts) = (vec![vec![0.0; GLOBAL_DIM + TIER_DIM]], [1]);
            assert!(
                trainer
                    .rollout_model()
                    .forward_host(&state, &counts)
                    .unwrap()
                    .values[0]
                    .is_finite()
            );
        }
    }

    #[test]
    fn invalid_model_shape_and_programming_errors_are_refused() {
        let invalid = ModelShape {
            d_model: 0,
            ..shape()
        };
        let build = |_, _| panic!("should validate before touching a GPU");
        assert!(matches!(
            BurnTrainer::with_auto(invalid, PpoConfig::default(), build),
            Err(TrainError::InvalidConfig(_))
        ));
        assert!(matches!(
            BurnTrainer::with_wgpu(
                invalid,
                PpoConfig::default(),
                || panic!("invalid shape reached WGPU"),
                probe_device,
                initialize_wgpu_trainer
            ),
            Err(TrainError::InvalidConfig(_))
        ));
        let internal_error =
            || Err::<(), _>(TrainError::ShapeMismatch("unexpected model error".into()));
        assert!(matches!(
            wgpu_phase("model initialization", internal_error),
            Err(TrainError::ShapeMismatch(_))
        ));
    }
}
