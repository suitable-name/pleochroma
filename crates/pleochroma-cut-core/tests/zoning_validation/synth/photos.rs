//! The synthetic photos made from the forward model's own records.

use pleochroma_cut_core::rough_plan::colour_fit::{
    forward::{ForwardRecords, evaluate},
    solve::ObservedView,
};

use super::{GAINS, NoiseSpec, SplitMix, Truth, f32_of};

// ---------------------------------------------------------------------------------------------
// Photos from the forward model
// ---------------------------------------------------------------------------------------------

/// Photos of `records` for the truth's absorption: the prediction times the per-view gain plus
/// seeded Gaussian noise of `noise`, with that noise as the stated variance.
#[must_use]
pub fn photos_forward(
    records: &ForwardRecords,
    truth: &Truth,
    noise: &NoiseSpec,
    seed: u64,
) -> Vec<ObservedView> {
    let alpha = |zone: usize, lambda: f64| truth.alpha(zone, lambda);
    evaluate(records, &alpha)
        .iter()
        .enumerate()
        .map(|(slot, prediction)| {
            let gain = GAINS[slot % GAINS.len()];
            let mut rng =
                SplitMix::new(seed.wrapping_mul(0x1000_0001).wrapping_add(slot as u64 + 1));
            let n = prediction.rgb.len();
            let mut values = vec![[0.0_f32; 3]; n];
            let mut variance = vec![[1e-6_f32; 3]; n];
            for p in 0..n {
                if !prediction.valid[p] {
                    continue;
                }
                for c in 0..3 {
                    let clean = gain * f64::from(prediction.rgb[p][c]);
                    let var = noise.transmittance_variance(clean).max(1e-9);
                    values[p][c] = f32_of(var.sqrt().mul_add(rng.gauss(), clean));
                    variance[p][c] = f32_of(var);
                }
            }
            ObservedView {
                view: prediction.view,
                width: prediction.grid.width,
                height: prediction.grid.height,
                values,
                variance,
            }
        })
        .collect()
}
