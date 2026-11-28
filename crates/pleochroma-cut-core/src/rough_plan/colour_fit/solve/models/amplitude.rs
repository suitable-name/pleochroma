//! Model B in amplitude space, the search space of the constrained colour search.

use pleochroma::optics::absorption::AbsorptionTensor;

use super::{
    AMPLITUDE_MAX, BASIS_LOG_MAX, BASIS_LOG_MIN, FIT_BASIS_NM, FitModel, PriorContext, PriorRow,
    SmoothBasisModel,
};
use crate::rough_plan::colour_fit::{
    forward::SpectralModel,
    solve::{FitError, ModelKind},
};

/// Model B with the amplitudes `a_k` (per mm, `0..=30`) as its parameters, no priors: the search
/// space of the constrained colour search (see [`FitModel::search_space`]).
#[derive(Debug, Clone)]
pub(super) struct AmplitudeModel {
    pub(super) zones: usize,
}

impl SpectralModel for AmplitudeModel {
    fn n_params(&self) -> usize {
        self.zones * SmoothBasisModel::BANDS
    }

    fn alpha(&self, zone: usize, lambda_nm: f64, params: &[f64]) -> f64 {
        let n = SmoothBasisModel::BANDS;
        let block = &params[zone * n..(zone + 1) * n];
        let mut sum = 0.0;
        for (k, a) in block.iter().enumerate() {
            sum += a * SmoothBasisModel::basis(k, lambda_nm);
        }
        sum
    }

    fn dalpha(&self, zone: usize, lambda_nm: f64, _params: &[f64], out: &mut [f64]) {
        out.fill(0.0);
        for k in 0..SmoothBasisModel::BANDS {
            out[zone * SmoothBasisModel::BANDS + k] = SmoothBasisModel::basis(k, lambda_nm);
        }
    }
}

impl FitModel for AmplitudeModel {
    fn as_spectral(&self) -> &dyn SpectralModel {
        self
    }

    fn kind(&self) -> ModelKind {
        ModelKind::SmoothBasis
    }

    fn zone_count(&self) -> usize {
        self.zones
    }

    fn per_zone(&self) -> usize {
        SmoothBasisModel::BANDS
    }

    fn param_names(&self) -> Vec<String> {
        let mut names = Vec::with_capacity(self.n_params());
        for z in 0..self.zones {
            for &(centre, _) in &FIT_BASIS_NM {
                names.push(format!("zone {z} amplitude {centre:.0} nm"));
            }
        }
        names
    }

    fn bounds(&self) -> (Vec<f64>, Vec<f64>) {
        (
            vec![0.0; self.n_params()],
            vec![AMPLITUDE_MAX; self.n_params()],
        )
    }

    fn seed(&self, _index: usize) -> Vec<f64> {
        vec![0.05; self.n_params()]
    }

    fn prior_rows(
        &self,
        _params: &[f64],
        _ctx: &PriorContext<'_>,
        _out: &mut Vec<PriorRow>,
    ) -> Result<(), FitError> {
        Ok(())
    }

    fn l1_weights(&self, params: &[f64]) -> Vec<f64> {
        vec![1.0; params.len()]
    }

    fn tensors(&self, params: &[f64]) -> Vec<AbsorptionTensor> {
        let theta: Vec<f64> = params
            .iter()
            .map(|a| a.max(0.0).ln().clamp(BASIS_LOG_MIN, BASIS_LOG_MAX))
            .collect();
        SmoothBasisModel::new(self.zones).tensors(&theta)
    }

    /// The step of the finite difference of a colour in an amplitude, per mm.
    fn fd_step(&self) -> f64 {
        2e-4
    }

    fn duplicate(&self) -> Box<dyn FitModel> {
        Box::new(self.clone())
    }
}
