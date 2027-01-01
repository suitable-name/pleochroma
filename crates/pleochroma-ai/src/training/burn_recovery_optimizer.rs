//! Restore Adam tensors on the selected device, independent of Burn's default backend.
//!
//! Burn 0.22's `ModuleOptimizer::load_record` passes `Device::default()` to the state
//! loader. Its default may be CUDA even for an explicitly selected CPU run. This
//! adapter redirects only state reconstruction; every update remains Burn's Adam.

use burn::{
    module::ParamGroup,
    optim::{
        Adam, AdamConfig, DynOptimizer, DynState, LearningRate, ModuleOptimizer, StateSink,
        StateSource, decay::WeightDecayConfig,
    },
    tensor::{Device, kind::BridgeTensor},
};

struct RestoreOnDevice {
    adam: Adam,
    device: Device,
    #[cfg(test)]
    capture: Option<std::sync::Arc<std::sync::Mutex<StateSink>>>,
}

/// Adam applies coupled L2 decay after the caller has clipped the global gradient norm.
pub(super) fn adam_config(weight_decay: f32) -> AdamConfig {
    let config = AdamConfig::new();
    if weight_decay > 0.0 {
        config.with_weight_decay(Some(WeightDecayConfig::new(weight_decay)))
    } else {
        config
    }
}

pub(super) fn optimizer_for_restore(device: &Device, weight_decay: f32) -> ModuleOptimizer {
    let config = adam_config(weight_decay);
    config.init().with_group(
        ParamGroup::all(),
        RestoreOnDevice {
            adam: config.build(),
            device: device.clone(),
            #[cfg(test)]
            capture: None,
        },
        None,
    )
}

#[cfg(test)]
pub(super) fn captured_moments(trainer: &super::BurnTrainer) -> StateSink {
    let capture = std::sync::Arc::new(std::sync::Mutex::new(StateSink {
        tensors: Vec::new(),
        scalars: Vec::new(),
    }));
    let config = adam_config(trainer.config().weight_decay);
    let optimizer = config.init().with_group(
        ParamGroup::all(),
        RestoreOnDevice {
            adam: config.build(),
            device: trainer.device.clone(),
            capture: Some(capture.clone()),
        },
        None,
    );
    let _ = optimizer.load_record(trainer.optimizer.to_record());
    let mut state = {
        let mut captured = capture.lock().unwrap();
        StateSink {
            tensors: std::mem::take(&mut captured.tensors),
            scalars: std::mem::take(&mut captured.scalars),
        }
    };
    state
        .tensors
        .sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
    state
        .scalars
        .sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
    state
}

impl DynOptimizer for RestoreOnDevice {
    fn step_dyn(
        &self,
        rank: usize,
        lr: LearningRate,
        tensor: BridgeTensor,
        grad: BridgeTensor,
        state: Option<DynState>,
    ) -> (BridgeTensor, Option<DynState>) {
        self.adam.step_dyn(rank, lr, tensor, grad, state)
    }

    fn to_device_dyn(&self, state: DynState, device: &Device) -> DynState {
        self.adam.to_device_dyn(state, device)
    }

    fn state_flatten(&self, prefix: &str, state: &DynState, out: &mut StateSink) {
        self.adam.state_flatten(prefix, state, out);
    }

    fn state_unflatten(
        &self,
        rank: usize,
        prefix: &str,
        src: &mut StateSource,
        _default_device: &Device,
    ) -> Option<DynState> {
        let state = self.adam.state_unflatten(rank, prefix, src, &self.device)?;
        #[cfg(test)]
        if let Some(capture) = &self.capture {
            self.adam
                .state_flatten(prefix, &state, &mut capture.lock().unwrap());
        }
        Some(state)
    }
}
