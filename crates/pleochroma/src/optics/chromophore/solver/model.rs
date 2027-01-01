//! Evaluation context and the linear forward model.

use std::{
    cell::Cell,
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use super::{A_TEMP_K, Cancelled, N, f32_of};
use crate::{
    color::{
        body_color::{Illuminant, delta_e_2000_residual, xyz_to_lab},
        cie1931::cie_1931_cmf,
    },
    optics::{
        absorption::AbsorptionBand,
        chromophore::{
            catalogue::{ChromophoreData, HostData, free_scale},
            recipe::ColorRecipe,
            resolve::{
                Removal, apply_treatments, bound_split, effective_concentration, pol_weight,
                removal_factor, visit_bands,
            },
        },
    },
};

/// Illuminant-weighted color-matching functions at 1 nm, normalised so a colorless stone has
/// `Y = 1` (identical to `body_color`'s integration).
pub(super) struct Observer {
    pub(super) w: [[f64; N]; 3],
    white: [f64; 3],
}

impl Observer {
    fn new(ill: Illuminant) -> Self {
        let mut w = [[0.0; N]; 3];
        let mut white_y = 0.0;
        for i in 0..N {
            let lambda = 380.0 + i as f64;
            let cmf = cie_1931_cmf(f32_of(lambda));
            let s = ill.spectral_power(lambda);
            for k in 0..3 {
                w[k][i] = s * f64::from(cmf[k]);
            }
            white_y += w[1][i];
        }
        let norm = if white_y > 1e-12 { white_y } else { 1.0 };
        let mut white = [0.0; 3];
        for (k, row) in w.iter_mut().enumerate() {
            for value in row.iter_mut() {
                *value /= norm;
                white[k] += *value;
            }
        }
        white[1] = 1.0;
        Self { w, white }
    }

    pub(super) fn lab(&self, xyz: [f64; 3]) -> [f64; 3] {
        xyz_to_lab(xyz, self.white)
    }
}

/// Targets, observers, evaluation counter and cancellation token of one solve.
pub(super) struct Ctx<'a> {
    cancel: &'a AtomicBool,
    pub(super) evals: Cell<usize>,
    pub(super) d65: Observer,
    a: Option<Observer>,
    pub(super) target_d65: [f64; 3],
    pub(super) target_a: Option<[f64; 3]>,
    pub(super) w_a: f64,
    path_mm: f64,
}

/// The residual vector of an evaluation: `|r|^2 = dE_D65^2 + w_A*dE_A^2`.
pub(super) type Resid = [f64; 6];

impl<'a> Ctx<'a> {
    pub(super) fn new(
        cancel: &'a AtomicBool,
        target_d65: [f64; 3],
        target_a: Option<[f64; 3]>,
        w_a: f64,
        path_mm: f32,
    ) -> Self {
        Self {
            cancel,
            evals: Cell::new(0),
            d65: Observer::new(Illuminant::D65),
            a: target_a.map(|_| Observer::new(Illuminant::Planckian(A_TEMP_K))),
            target_d65,
            target_a,
            w_a,
            path_mm: f64::from(path_mm),
        }
    }

    pub(super) const fn evals(&self) -> usize {
        self.evals.get()
    }

    /// Counts one evaluation and polls the cancellation flag.
    pub(super) fn tick(&self) -> Result<(), Cancelled> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        self.evals.set(self.evals.get() + 1);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        super::cost_tests::count_forward();
        Ok(())
    }

    /// Residuals from the unpolarised Lab values under D65 (and 3200 K).
    pub(super) fn residual(&self, lab_d65: [f64; 3], lab_a: Option<[f64; 3]>) -> Resid {
        let mut r = [0.0; 6];
        let d = delta_e_2000_residual(self.target_d65, lab_d65);
        r[..3].copy_from_slice(&d);
        if let (Some(t), Some(l)) = (self.target_a, lab_a) {
            let da = delta_e_2000_residual(t, l);
            let s = self.w_a.sqrt();
            for k in 0..3 {
                r[3 + k] = s * da[k];
            }
        }
        r
    }

    /// `(dE_D65, dE_A, accept metric)` of a residual.
    pub(super) fn metrics(&self, r: &Resid) -> (f64, Option<f64>, f64) {
        let sq = |s: &[f64]| s.iter().map(|x| x * x).sum::<f64>();
        let de = sq(&r[..3]).sqrt();
        let de_a =
            (self.target_a.is_some() && self.w_a > 0.0).then(|| (sq(&r[3..]) / self.w_a).sqrt());
        let combined = sq(r).sqrt();
        (de, de_a, combined)
    }

    /// Lab values (D65, optional 3200 K) of the unpolarised transmittance of `alpha`
    /// (`modes * N` absorption coefficients in mm^-1).
    fn labs(&self, alpha: &[f64], modes: usize) -> ([f64; 3], Option<[f64; 3]>) {
        let mut xd = [0.0; 3];
        let mut xa = [0.0; 3];
        let path = self.path_mm;
        for i in 0..N {
            let t0 = (-alpha[i] * path).exp();
            let t = match modes {
                1 => t0,
                2 => {
                    let double = 2.0 * t0;
                    (double + (-alpha[N + i] * path).exp()) / 3.0
                }
                _ => (t0 + (-alpha[N + i] * path).exp() + (-alpha[2 * N + i] * path).exp()) / 3.0,
            };
            for k in 0..3 {
                let prod = t * self.d65.w[k][i];
                xd[k] += prod;
            }
            if let Some(obs) = &self.a {
                for k in 0..3 {
                    let prod = t * obs.w[k][i];
                    xa[k] += prod;
                }
            }
        }
        (self.d65.lab(xd), self.a.as_ref().map(|obs| obs.lab(xa)))
    }
}

/// An IVCT pair chromophore whose weight follows its pairing law (evaluated per call).
pub(super) struct PairTerm<'h> {
    pub(super) chromo: &'h ChromophoreData,
    /// The elements the pair needs in the recipe (`ChromophoreData::pair_elements`).
    pub(super) elements: Vec<String>,
    /// The cached unit spectrum, shared with the search's cache.
    pub(super) spectrum: Arc<Vec<f64>>,
}

/// One free item of a subset: its unit spectrum per mode and its bounds.
pub(super) struct Item {
    pub(super) id: String,
    pub(super) end_member: bool,
    pub(super) c_min: f64,
    pub(super) c_max: f64,
    pub(super) spectrum: Vec<f64>,
    /// Spectrum per unit of `c^2` (pair-enhanced `quadratic_coeff` bands), if any.
    pub(super) quad: Option<Vec<f64>>,
}

/// The summed bound of one multi-element chromophore (`HostData::summed_caps`): its free items
/// may add up to `cap` at most, as the resolver scales them down together beyond that.
pub(super) struct SumCap {
    /// `(index into Model::items, factor from the item's unit into the chromophore's unit)`.
    pub(super) items: Vec<(usize, f64)>,
    /// The chromophore's `conc_max` minus the converted amounts of its locked elements (>= 0).
    pub(super) maximum: f64,
    pub(super) reserved: f64,
}

/// The linear forward model of one (subset, treatment combination).
pub(super) struct Model<'h> {
    pub(super) host: Option<&'h HostData>,
    pub(super) modes: usize,
    pub(super) base: Vec<f64>,
    pub(super) items: Vec<Item>,
    pub(super) pairs: Vec<PairTerm<'h>>,
    /// `split`/`created` for the pair law, from the treatment combination.
    pub(super) treated: Option<crate::optics::chromophore::resolve::Treated>,
    /// Amounts keyed by element id (locked entries fixed, free entries updated per call).
    pub(super) amounts: BTreeMap<String, f64>,
    /// Summed bounds of the multi-element chromophores that have a free item.
    pub(super) sum_caps: Vec<SumCap>,
    /// The free amounts after the summed caps (allocated once, refilled per call).
    pub(super) c_capped: Vec<f64>,
    pub(super) scratch: Vec<f64>,
    /// Direct evaluation for treatments or laws that do not admit a separated polynomial.
    pub(super) dynamic: Option<ColorRecipe>,
    /// Whether all requested locks fit this treatment's constraints.
    pub(super) feasible_locks: bool,
}

impl Model<'_> {
    /// Fills `c_capped` with `c`, scaled down where the free items of a multi-element chromophore
    /// add up to more than its cap (the same rule as `HostData::cap_summed_amounts`, which the
    /// resolver applies).
    pub(super) fn capped(&mut self, c: &[f64]) -> bool {
        self.c_capped.clear();
        self.c_capped
            .extend(self.items.iter().zip(c).map(|(item, &amount)| {
                if self.dynamic.is_some() {
                    amount
                } else {
                    amount.clamp(0.0, item.c_max)
                }
            }));
        self.cap_shared();
        for _ in 0..=2 * self.items.len() {
            if self.dynamic.is_none() {
                return self.feasible_locks;
            }
            self.fill_amount_map();
            let (Some(host), Some(recipe)) = (self.host, &self.dynamic) else {
                return false;
            };
            let split = bound_split(host, recipe, &self.amounts);
            if self.amounts.iter().any(|(id, &amount)| {
                self.items.iter().all(|item| item.id != *id)
                    && amount > host.element_conc_max_split(id, &split)
            }) {
                return false;
            }
            let mut changed = false;
            for (item, amount) in self.items.iter().zip(&mut self.c_capped) {
                let maximum = host.element_conc_max_split(&item.id, &split);
                changed |= *amount > maximum;
                *amount = amount.min(maximum);
            }
            if !changed {
                return self.feasible_locks;
            }
        }
        false
    }

    fn fill_amount_map(&mut self) {
        for (item, &amount) in self.items.iter().zip(&self.c_capped) {
            if let Some(value) = self.amounts.get_mut(&item.id) {
                *value = amount;
            }
        }
    }

    fn cap_shared(&mut self) {
        for cap in &self.sum_caps {
            let sum: f64 = cap
                .items
                .iter()
                .map(|&(idx, factor)| self.c_capped[idx] * factor)
                .sum();
            if let Some(scale) = free_scale(cap.maximum, cap.reserved, sum)
                && scale < 1.0
            {
                for &(idx, _) in &cap.items {
                    self.c_capped[idx] *= scale;
                }
            }
        }
    }

    /// Evaluates the model at free amounts `c`.
    pub(super) fn eval(&mut self, ctx: &Ctx<'_>, c: &[f64]) -> Result<Resid, Cancelled> {
        ctx.tick()?;
        if !self.capped(c) {
            return Ok([f64::INFINITY; 6]);
        }
        if let (Some(host), Some(recipe)) = (self.host, &self.dynamic) {
            self.scratch.fill(0.0);
            let treated = apply_treatments(host, recipe, &self.amounts, &mut Vec::new());
            visit_bands(host, &self.amounts, &treated, 1.0, |axis, band, _| {
                for (i, sample) in self.scratch[axis * N..][..N].iter_mut().enumerate() {
                    *sample += f64::from(band.evaluate((380 + i) as f32));
                }
            });
            let (d, a) = ctx.labs(&self.scratch, self.modes);
            return Ok(ctx.residual(d, a));
        }
        self.scratch.clear();
        self.scratch.extend_from_slice(&self.base);
        for (item, &ci) in self.items.iter().zip(&self.c_capped) {
            for (a, s) in self.scratch.iter_mut().zip(&item.spectrum) {
                *a += ci * s;
            }
            if let Some(q) = &item.quad {
                for (a, s) in self.scratch.iter_mut().zip(q) {
                    *a += ci * ci * s;
                }
            }
            if !self.pairs.is_empty()
                && let Some(value) = self.amounts.get_mut(&item.id)
            {
                *value = ci;
            }
        }
        if let (Some(host), Some(treated)) = (self.host, &self.treated) {
            for pair in &self.pairs {
                let present = |id: &str| self.amounts.get(id).is_some_and(|v| *v > 0.0);
                if !pair.elements.iter().all(|e| present(e)) {
                    continue;
                }
                let w = effective_concentration(host, pair.chromo, &self.amounts, treated);
                if w.is_finite() && w > 0.0 {
                    for (a, s) in self.scratch.iter_mut().zip(pair.spectrum.iter()) {
                        *a += w * s;
                    }
                }
            }
        }
        let (d, a) = ctx.labs(&self.scratch, self.modes);
        Ok(ctx.residual(d, a))
    }
}

pub(super) fn dot(r: &Resid) -> f64 {
    r.iter().map(|x| x * x).sum()
}

/// `dst += k * src`.
pub(super) fn add_scaled(dst: &mut [f64], src: &[f64], k: f64) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d += k * s;
    }
}

/// Unit spectrum of a chromophore (`modes * N`, mm^-1 per unit effective concentration), the
/// per-band expression of `resolve::collect_bands` at `c_eff = 1`, `strength = 1`.
///
/// The forward model leaves out `resolve`'s `MAX_PEAK_PER_MM` f32 rail, which bites only above
/// 1e4 mm^-1, outside any solver item range.
pub(super) fn unit_spectrum_of(
    chromo: &ChromophoreData,
    removals: Option<&Vec<Removal>>,
    optical: &str,
    modes: usize,
    quad: bool,
) -> Vec<f64> {
    let mut out = vec![0.0; modes * N];
    for band in chromo.usable_bands() {
        let (Some(fwhm), Some(linear)) = (band.fwhm_cm1, band.peak_coeff) else {
            continue;
        };
        let peak_coeff = if quad {
            band.quadratic_coeff.unwrap_or(0.0)
        } else {
            linear
        };
        let factor = removal_factor(band, removals);
        let coeff = peak_coeff * factor / 10.0;
        let weight = |keys: &[&str], default: f64| pol_weight(band, keys, default);
        // (mode index, weight) pairs, in the same eigenmode order as `resolve`.
        let targets: Vec<(usize, f64)> = match optical {
            "biaxial" => vec![
                (0, weight(&["a"], 0.0)),
                (2, weight(&["b"], 0.0)),
                (1, weight(&["g"], 0.0)),
            ],
            "uniaxial" => vec![(0, weight(&["o"], 0.0)), (1, weight(&["e"], 0.0))],
            _ => vec![(0, weight(&["o"], 1.0))],
        };
        let shape = AbsorptionBand::energy(f32_of(band.centre_nm), f32_of(fwhm), 1.0);
        for (mode, w) in targets {
            if w <= 0.0 || mode >= modes {
                continue;
            }
            for i in 0..N {
                let prod = coeff * w * f64::from(shape.evaluate((380 + i) as f32));
                out[mode * N + i] += prod;
            }
        }
    }
    out
}
