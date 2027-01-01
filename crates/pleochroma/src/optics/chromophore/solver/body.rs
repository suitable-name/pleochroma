//! Path-aware L*C*h body color (seven-band basis).

use std::sync::atomic::AtomicBool;

use super::{Cancelled, N, f32_of, model::Ctx};
use crate::color::body_color::delta_e_2000_residual;

/// The color that a path-aware body-color solve aims at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyColorTarget {
    /// CIE L*C*h(ab) under D65: `[L*, C*, h in degrees]`.
    pub lch: [f64; 3],
    /// The light path (mm) the color is seen through: the stone's size.
    pub path_mm: f64,
}

/// Result of [`solve_body_color`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyColorSolution {
    /// Peak absorption coefficient per millimetre of each `BODY_COLOR_BASIS_NM` band
    /// (zero for a band the solution does not use), for `body_color_bands`.
    pub amplitudes_per_mm: [f32; 7],
    /// Delta E 2000 (D65) of the solution at `path_mm` from the target.
    pub delta_e: f64,
    /// `delta_e <= 1`: the target is reachable with this basis at this path.
    pub reachable: bool,
    /// Forward evaluations spent.
    pub evals: usize,
}

const BODY_BANDS: usize = 7;
/// Optical-density bounds (amplitude x path) of one basis band in the solve.
const BODY_OD_MIN: f64 = 1e-3;
const BODY_OD_MAX: f64 = 8.0;
/// Weight of the smoothness residual (`0.01 x` the optical-density step between neighbouring
/// bands): picks the smoothest of the many spectra that make the same color, with a
/// negligible effect on the color itself.
const BODY_REG: f64 = 0.01;
const BODY_LM_ITERS: usize = 60;
/// Grid points kept as Levenberg-Marquardt starts.
const BODY_SEEDS: usize = 3;

type BodyResid = [f64; 9];

/// The seven-band forward model in optical-density space `od_b = amplitude_b x path`, so the
/// solve does not depend on the path at all: only the final conversion to per-millimetre
/// amplitudes does (Beer-Lambert depends on the product).
struct BodyModel<'a, 'c> {
    ctx: &'a Ctx<'c>,
    /// `BODY_BANDS` rows of `N` samples (on the heap: the table is too big for the stack).
    spectra: Vec<[f64; N]>,
}

impl<'a, 'c> BodyModel<'a, 'c> {
    fn new(ctx: &'a Ctx<'c>) -> Self {
        let mut spectra = vec![[0.0; N]; BODY_BANDS];
        let bands = crate::optics::absorption::body_color_bands([1.0; 7]);
        for (row, band) in spectra.iter_mut().zip(bands.iter()) {
            for (i, s) in row.iter_mut().enumerate() {
                *s = f64::from(band.evaluate((380 + i) as f32));
            }
        }
        Self { ctx, spectra }
    }

    fn lab(&self, od: &[f64; BODY_BANDS]) -> [f64; 3] {
        let mut xyz = [0.0; 3];
        for i in 0..N {
            let mut a = 0.0;
            for b in 0..BODY_BANDS {
                let prod = od[b] * self.spectra[b][i];
                a += prod;
            }
            let t = (-a).exp();
            for k in 0..3 {
                let prod = t * self.ctx.d65.w[k][i];
                xyz[k] += prod;
            }
        }
        self.ctx.d65.lab(xyz)
    }

    fn resid(&self, od: &[f64; BODY_BANDS]) -> Result<BodyResid, Cancelled> {
        self.ctx.tick()?;
        let d = delta_e_2000_residual(self.ctx.target_d65, self.lab(od));
        let mut r = [0.0; 9];
        r[..3].copy_from_slice(&d);
        for i in 0..BODY_BANDS - 1 {
            r[3 + i] = BODY_REG * (od[i] - od[i + 1]);
        }
        Ok(r)
    }
}

fn body_od(u: &[f64; BODY_BANDS]) -> [f64; BODY_BANDS] {
    u.map(f64::exp)
}

/// Solves the dense `M x M` system `a x = b` by Gaussian elimination with partial pivoting;
/// `None` when singular.
fn solve_dense<const M: usize>(mut a: [[f64; M]; M], mut b: [f64; M]) -> Option<[f64; M]> {
    for col in 0..M {
        let piv = (col..M).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for row in (col + 1)..M {
            let f = a[row][col] / a[col][col];
            for k in col..M {
                let prod = f * a[col][k];
                a[row][k] -= prod;
            }
            let prod_b = f * b[col];
            b[row] -= prod_b;
        }
    }
    let mut x = [0.0; M];
    for row in (0..M).rev() {
        let mut s = b[row];
        for k in (row + 1)..M {
            let prod = a[row][k] * x[k];
            s -= prod;
        }
        x[row] = s / a[row][row];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// Projected Levenberg-Marquardt on the log optical densities `u` (the seven-band twin of
/// `lm_log`, which is limited to three parameters). Returns the best point and its squared
/// residual.
fn lm_body(
    mut u: [f64; BODY_BANDS],
    lo: f64,
    hi: f64,
    model: &BodyModel<'_, '_>,
) -> Result<([f64; BODY_BANDS], f64), Cancelled> {
    const H: f64 = 1e-3;
    const MAX_STEP: f64 = 2.0;
    let sumsq = |r: &BodyResid| r.iter().map(|x| x * x).sum::<f64>();
    let mut r = model.resid(&body_od(&u))?;
    let mut cost = sumsq(&r);
    let mut lambda = 1e-2;
    for _ in 0..BODY_LM_ITERS {
        if cost < 1e-10 {
            break;
        }
        let mut jac = [[0.0; 9]; BODY_BANDS];
        for j in 0..BODY_BANDS {
            let mut up = u;
            let h = if u[j] + H > hi { -H } else { H };
            up[j] += h;
            let rp = model.resid(&body_od(&up))?;
            for k in 0..9 {
                jac[j][k] = (rp[k] - r[k]) / h;
            }
        }
        let mut jtj = [[0.0; BODY_BANDS]; BODY_BANDS];
        let mut jtr = [0.0; BODY_BANDS];
        for i in 0..BODY_BANDS {
            for j in 0..BODY_BANDS {
                jtj[i][j] = (0..9).map(|k| jac[i][k] * jac[j][k]).sum();
            }
            jtr[i] = (0..9).map(|k| jac[i][k] * r[k]).sum();
        }
        let mut accepted = false;
        let mut step_norm = 0.0;
        let mut gain = 0.0;
        for _ in 0..4 {
            let mut a = jtj;
            for i in 0..BODY_BANDS {
                let damping = lambda * jtj[i][i].max(1e-9);
                a[i][i] += damping;
            }
            let rhs = jtr.map(|v| -v);
            if let Some(delta) = solve_dense(a, rhs) {
                let mut un = u;
                for j in 0..BODY_BANDS {
                    un[j] = (u[j] + delta[j].clamp(-MAX_STEP, MAX_STEP)).clamp(lo, hi);
                }
                let rn = model.resid(&body_od(&un))?;
                let cn = sumsq(&rn);
                if cn < cost {
                    step_norm = (0..BODY_BANDS)
                        .map(|j| (un[j] - u[j]).powi(2))
                        .sum::<f64>()
                        .sqrt();
                    gain = cost - cn;
                    u = un;
                    r = rn;
                    cost = cn;
                    lambda = (lambda / 3.0).max(1e-7);
                    accepted = true;
                    break;
                }
            }
            lambda *= 5.0;
        }
        if !accepted || step_norm < 1e-6 || gain < 1e-9 * cost.max(1e-12) {
            break;
        }
    }
    Ok((u, cost))
}

/// Solves the seven per-millimetre amplitudes of the `BODY_COLOR_BASIS_NM` bands that make a
/// stone with light path `target.path_mm` show the L*C*h color `target.lch` under D65.
///
/// Optical density is `amplitude x path`, so the same color at twice the path needs half the
/// amplitudes (the solve runs in density space and only the last step divides by the path).
/// Seven Gaussians against a three-number target leave many equivalent spectra: a small
/// smoothness term ([`BODY_REG`]) picks the smoothest. The search is a fixed 3^7 grid whose
/// three best points each start a Levenberg-Marquardt refinement in log space; the best refined
/// point wins, ties to the earlier one. Deterministic: no threads, fixed iteration order,
/// bit-identical for identical input on one platform. A band below twice the minimum density
/// comes back as exactly 0 (a colorless target gives seven zeros).
///
/// # Errors
///
/// [`Cancelled`] if `cancel` was set during the solve.
///
/// # Panics
///
/// Never in practice: it panics only if the small constant `BODY_BANDS` exceeded `u32::MAX`.
pub fn solve_body_color(
    target: &BodyColorTarget,
    cancel: &AtomicBool,
) -> Result<BodyColorSolution, Cancelled> {
    let path = if target.path_mm.is_finite() && target.path_mm > 0.0 {
        target.path_mm
    } else {
        1.0
    };
    let lab = crate::color::body_color::lch_to_lab(target.lch);
    let ctx = Ctx::new(cancel, lab, None, 1.0, f32_of(path));
    let model = BodyModel::new(&ctx);
    let lo = BODY_OD_MIN.ln();
    let hi = BODY_OD_MAX.ln();
    let levels = [lo, 0.5_f64.ln(), 4.0_f64.ln()];

    // Coarse grid, first digit slowest; the best BODY_SEEDS points (earlier wins ties).
    let mut seeds: Vec<(f64, [f64; BODY_BANDS])> = Vec::with_capacity(BODY_SEEDS + 1);
    let total = 3_usize.pow(u32::try_from(BODY_BANDS).expect("BODY_BANDS is a small constant"));
    for code in 0..total {
        let mut u = [0.0; BODY_BANDS];
        let mut rest = code;
        for slot in u.iter_mut().rev() {
            *slot = levels[rest % 3];
            rest /= 3;
        }
        let r = model.resid(&body_od(&u))?;
        let cost = r.iter().map(|x| x * x).sum::<f64>();
        if seeds.len() < BODY_SEEDS || cost < seeds[seeds.len() - 1].0 {
            let at = seeds.iter().position(|s| cost < s.0).unwrap_or(seeds.len());
            seeds.insert(at, (cost, u));
            seeds.truncate(BODY_SEEDS);
        }
    }

    let mut best: Option<(f64, [f64; BODY_BANDS])> = None;
    for (_, start) in seeds {
        let (u, _) = lm_body(start, lo, hi, &model)?;
        let mut od = body_od(&u);
        for o in &mut od {
            if *o < 2.0 * BODY_OD_MIN {
                *o = 0.0;
            }
        }
        let de = crate::color::body_color::delta_e_2000(lab, model.lab(&od));
        if best.as_ref().is_none_or(|b| de < b.0) {
            best = Some((de, od));
        }
    }
    let (delta_e, od) = best.unwrap_or((f64::INFINITY, [0.0; BODY_BANDS]));
    Ok(BodyColorSolution {
        amplitudes_per_mm: od.map(|o| f32_of(o / path)),
        delta_e,
        reachable: delta_e <= 1.0,
        evals: ctx.evals(),
    })
}
