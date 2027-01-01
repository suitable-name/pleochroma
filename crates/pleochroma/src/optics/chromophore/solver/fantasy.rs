//! Fantasy mode: the three legacy `absorption_rgb` band peaks for a target color.

use std::{collections::BTreeMap, sync::atomic::AtomicBool};

use super::{
    Cancelled, LM_ITERS, N, f32_of,
    lm::lm_log,
    model::{Ctx, Item, Model, dot},
};
use crate::optics::absorption::legacy_rgb_bands;

/// Result of [`solve_fantasy_lab`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FantasySolution {
    /// Band peaks for [`legacy_rgb_bands`] (the `absorption_rgb` triple).
    pub peaks: [f32; 3],
    /// color difference Delta E 2000 (D65) of the swatch at L = 1.0 from the target.
    pub delta_e: f64,
}

/// Largest legacy band peak the fantasy solver uses.
const FANTASY_PEAK_MAX: f64 = 20.0;
/// Smallest legacy band peak the solve searches; a solved peak below twice this value is returned
/// as exactly 0.
const FANTASY_PEAK_MIN: f64 = 1e-4;

/// Solves the three `absorption_rgb` band peaks for the D65 color `target_lab`.
///
/// The peaks are the amplitudes of [`legacy_rgb_bands`] per model unit (swatch path L = 1.0),
/// found with the same grid + Levenberg-Marquardt machinery as [`solve_physics`]. Three fixed
/// Gaussians reach a thin set of colors: `delta_e` reports the remainder.
///
/// # Errors
///
/// [`Cancelled`] if `cancel` was set during the solve.
///
/// [`solve_physics`]: super::solve_physics
pub fn solve_fantasy_lab(
    target_lab: [f64; 3],
    cancel: &AtomicBool,
) -> Result<FantasySolution, Cancelled> {
    let ctx = Ctx::new(cancel, target_lab, None, 1.0, 1.0);
    let bands = legacy_rgb_bands([1.0; 3]);
    let items: Vec<Item> = bands
        .iter()
        .zip(["b0", "b1", "b2"])
        .map(|(band, id)| {
            let mut spectrum = vec![0.0; N];
            for (i, s) in spectrum.iter_mut().enumerate() {
                *s = f64::from(band.evaluate((380 + i) as f32));
            }
            Item {
                id: id.to_string(),
                end_member: false,
                c_min: FANTASY_PEAK_MIN,
                c_max: FANTASY_PEAK_MAX,
                spectrum,
                quad: None,
            }
        })
        .collect();
    let mut model = Model {
        host: None,
        modes: 1,
        base: vec![0.0; N],
        items,
        pairs: Vec::new(),
        treated: None,
        amounts: BTreeMap::new(),
        sum_caps: Vec::new(),
        c_capped: Vec::with_capacity(3),
        scratch: Vec::with_capacity(N),
        dynamic: None,
        feasible_locks: true,
    };
    let n = 3;
    let lo = vec![FANTASY_PEAK_MIN.ln(); n];
    let hi = vec![FANTASY_PEAK_MAX.ln(); n];
    let points: usize = 7;
    let mut best_u = lo.clone();
    let mut best_cost = f64::INFINITY;
    for a in 0..points {
        for b in 0..points {
            for c in 0..points {
                let u: Vec<f64> = [a, b, c]
                    .iter()
                    .map(|&k| lo[0] + (hi[0] - lo[0]) * k as f64 / (points - 1) as f64)
                    .collect();
                let amounts: Vec<f64> = u.iter().map(|x| x.exp()).collect();
                let cost = dot(&model.eval(&ctx, &amounts)?);
                if cost < best_cost {
                    best_cost = cost;
                    best_u = u;
                }
            }
        }
    }
    let mut f = |u: &[f64]| {
        let c: Vec<f64> = u.iter().map(|x| x.exp()).collect();
        model.eval(&ctx, &c)
    };
    let (u, _, _) = lm_log(best_u, &lo, &hi, LM_ITERS, &|_| {}, &mut f)?;
    let peaks: Vec<f64> = u
        .iter()
        .map(|x| {
            let p = x.exp();
            if p < 2.0 * FANTASY_PEAK_MIN { 0.0 } else { p }
        })
        .collect();
    let r = model.eval(&ctx, &peaks)?;
    Ok(FantasySolution {
        peaks: [f32_of(peaks[0]), f32_of(peaks[1]), f32_of(peaks[2])],
        delta_e: ctx.metrics(&r).0,
    })
}

/// Solves the legacy `absorption_rgb` triple for a target sRGB color in `[0, 1]`.
///
/// See [`solve_fantasy_lab`]. The result keeps the legacy fantasy-material format: it is
/// the amplitude triple of [`legacy_rgb_bands`], not a transmittance.
#[must_use]
pub fn solve_fantasy(target_rgb: [f32; 3]) -> [f32; 3] {
    let lab = crate::color::body_color::srgb_to_lab(target_rgb.map(f64::from));
    let never = AtomicBool::new(false);
    solve_fantasy_lab(lab, &never)
        .unwrap_or_else(|Cancelled| unreachable!("a flag that nobody sets cannot cancel"))
        .peaks
}
