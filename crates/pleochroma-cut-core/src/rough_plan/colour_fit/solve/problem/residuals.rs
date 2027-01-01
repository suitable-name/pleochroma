//! The whitened residual of every pixel and the residual maps built from it.

use std::sync::atomic::AtomicBool;

use super::{Problem, pass::Frozen};
use crate::rough_plan::colour_fit::{
    forward::{PixelJacobian, SpectralModel, for_each_pixel_jacobian},
    solve::{FitError, diagnostics::whitened_f32, models::FitModel, output::ResidualMap},
};

impl Problem<'_> {
    /// The whitened residual of every pixel, `None` where the pixel is not used. A raised
    /// `cancel` ends the sweep within one pixel with [`FitError::Cancelled`].
    pub(in crate::rough_plan::colour_fit::solve) fn whitened_all(
        &self,
        model: &dyn FitModel,
        x: &[f64],
        cancel: &AtomicBool,
    ) -> Result<Vec<Vec<Option<[f64; 3]>>>, FitError> {
        let np = model.n_params();
        let frozen = Frozen {
            inner: model.as_spectral(),
            params: &x[..np],
        };
        self.whitened_with(&frozen, &x[np..], cancel)
    }

    /// The whitened residual of every pixel for a spectral model without free parameters and the
    /// log-gains `log_gains` (one per view, in the order of the records).
    pub(in crate::rough_plan::colour_fit::solve) fn whitened_with(
        &self,
        spectral: &dyn SpectralModel,
        log_gains: &[f64],
        cancel: &AtomicBool,
    ) -> Result<Vec<Vec<Option<[f64; 3]>>>, FitError> {
        let gains: Vec<f64> = log_gains.iter().map(|g| g.exp()).collect();
        let mut out: Vec<Vec<Option<[f64; 3]>>> = self
            .views
            .iter()
            .map(|v| vec![None; v.width * v.height])
            .collect();
        for_each_pixel_jacobian(
            self.records,
            &[],
            spectral,
            cancel,
            &mut |px: PixelJacobian<'_>| {
                let view = &self.views[px.view_slot];
                let s = view.inv_sigma[px.pixel];
                if s.iter().all(|v| *v == 0.0) {
                    return;
                }
                let o = view.obs[px.pixel];
                let gain = gains[px.view_slot];
                let mut whitened = [0.0; 3];
                for channel in 0..3 {
                    let predicted = gain * px.rgb[channel];
                    whitened[channel] = f64::from(s[channel]) * (f64::from(o[channel]) - predicted);
                }
                out[px.view_slot][px.pixel] = Some(whitened);
            },
        )?;
        Ok(out)
    }

    /// The residual maps at `x` (without the structure scores, see `diagnostics`).
    pub(in crate::rough_plan::colour_fit::solve) fn residual_maps(
        &self,
        model: &dyn FitModel,
        x: &[f64],
        cancel: &AtomicBool,
    ) -> Result<Vec<ResidualMap>, FitError> {
        let all = self.whitened_all(model, x, cancel)?;
        Ok(self
            .views
            .iter()
            .zip(all)
            .map(|(view, pixels)| ResidualMap {
                view: view.view,
                width: view.width,
                height: view.height,
                whitened: pixels
                    .iter()
                    .map(|p| p.map_or([0.0; 3], whitened_f32))
                    .collect(),
                valid: pixels.iter().map(Option::is_some).collect(),
                moran: 0.0,
                rms: 0.0,
            })
            .collect())
    }
}
