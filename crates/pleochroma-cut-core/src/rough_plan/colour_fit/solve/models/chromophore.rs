//! Model A: the chromophore recipe of a catalogue host.

use std::sync::{Mutex, PoisonError};

use pleochroma::optics::{
    absorption::AbsorptionTensor,
    chromophore::{ChromophoreCatalogue, ColorRecipe, resolve},
    zoning::ZoneAbsorption,
};

use super::{FitModel, PriorContext, PriorRow, PriorTag, zone_pull_rows};
use crate::rough_plan::colour_fit::{
    forward::SpectralModel,
    solve::{FitError, ModelKind, resolver_notes::resolution_notes},
};

// ---------------------------------------------------------------------------------------------
// A: the chromophore recipe
// ---------------------------------------------------------------------------------------------

/// The central-difference partner tensors of one parameter.
struct Derivative {
    high: ZoneAbsorption,
    low: ZoneAbsorption,
    span: f64,
}

/// The resolved tensors for one parameter vector.
#[derive(Default)]
struct ResolveCache {
    key: Vec<u64>,
    base: Vec<Option<ZoneAbsorption>>,
    derivatives: Vec<Option<Vec<Derivative>>>,
}

/// Model A: log-amounts of the selectable elements of a catalogue host, per zone.
pub(in super::super) struct ChromophoreModel {
    catalogue: &'static ChromophoreCatalogue,
    host_id: String,
    elements: Vec<String>,
    max_amount: Vec<f64>,
    end_member: Vec<bool>,
    treatments: Vec<String>,
    zones: usize,
    cache: Mutex<ResolveCache>,
}

impl ChromophoreModel {
    /// A model for `host_id` (`"tourmaline"`, `"quartz"`, ...) with `zones` zones. `treatments`
    /// are catalogue treatment ids applied to every zone and not fitted.
    ///
    /// # Errors
    ///
    /// [`FitError::UnknownHost`] when the catalogue has no such host,
    /// [`FitError::NoChromophores`] when it offers no fittable element, and
    /// [`FitError::BadConfig`] when a treatment id is not one of the host's treatments (the
    /// resolver would skip it and the fit would run untreated).
    pub(in super::super) fn new(
        host_id: &str,
        treatments: &[String],
        zones: usize,
    ) -> Result<Self, FitError> {
        let catalogue = ChromophoreCatalogue::global();
        let host = catalogue
            .host(host_id)
            .ok_or_else(|| FitError::UnknownHost(host_id.to_owned()))?;
        if treatments
            .iter()
            .any(|id| !host.treatments.iter().any(|known| &known.id == id))
        {
            return Err(FitError::BadConfig(
                "a treatment is not known to the host of the chromophore model",
            ));
        }
        let mut elements = Vec::new();
        let mut max_amount = Vec::new();
        let mut end_member = Vec::new();
        // The fit's box bounds follow the fixed treatments, every selectable element presumed
        // present; the resolver still caps the sums of multi-element chromophores. The fit has
        // no growth chemistry, so it keeps to the elements of the fixed split.
        let ids = catalogue.fixed_split_elements(host_id);
        let split = host.treated_split(treatments, &|x| ids.iter().any(|i| i == x));
        for id in ids {
            let max = host.element_conc_max_split(&id, &split);
            if max.is_finite() && max > 0.0 {
                end_member.push(host.end_members.iter().any(|m| m.id == id));
                max_amount.push(max);
                elements.push(id);
            }
        }
        if elements.is_empty() {
            return Err(FitError::NoChromophores(host_id.to_owned()));
        }
        Ok(Self {
            catalogue,
            host_id: host_id.to_owned(),
            elements,
            max_amount,
            end_member,
            treatments: treatments.to_vec(),
            zones: zones.max(1),
            cache: Mutex::new(ResolveCache::default()),
        })
    }

    /// The fitted element ids of one zone, in parameter order.
    #[cfg(test)]
    pub(in super::super) fn elements(&self) -> &[String] {
        &self.elements
    }

    /// The amount (input unit) that log-parameter `theta` stands for element `i`.
    fn amount(&self, i: usize, theta: f64) -> f64 {
        theta.exp().min(self.max_amount[i])
    }

    /// The log-parameter of `amount` of element `i`, clamped to the bounds.
    #[cfg(test)]
    pub(in super::super) fn log_amount(&self, i: usize, amount: f64) -> f64 {
        let lo = (self.max_amount[i] * CHROMOPHORE_FLOOR_FRACTION).ln();
        let hi = self.max_amount[i].ln();
        amount.max(f64::MIN_POSITIVE).ln().clamp(lo, hi)
    }

    fn zone_params<'a>(&self, params: &'a [f64], zone: usize) -> &'a [f64] {
        let n = self.elements.len();
        &params[zone * n..(zone + 1) * n]
    }

    /// The recipe of one zone's log-amounts. End-member amounts are scaled to sum to at most 1
    /// (the resolver refuses more).
    fn recipe(&self, zone_params: &[f64]) -> ColorRecipe {
        let mut recipe = ColorRecipe::new(self.host_id.clone(), self.catalogue.data_version);
        let mut amounts: Vec<f64> = (0..self.elements.len())
            .map(|i| self.amount(i, zone_params[i]))
            .collect();
        let end_sum: f64 = amounts
            .iter()
            .zip(&self.end_member)
            .filter(|(_, e)| **e)
            .map(|(a, _)| *a)
            .sum();
        if end_sum > 1.0 {
            let scale = (1.0 - 1e-9) / end_sum;
            for (a, e) in amounts.iter_mut().zip(&self.end_member) {
                if *e {
                    *a *= scale;
                }
            }
        }
        for (id, amount) in self.elements.iter().zip(&amounts) {
            recipe.set_amount(id, *amount);
        }
        recipe.treatments.clone_from(&self.treatments);
        recipe
    }

    /// The absorption of one zone. Resolver warnings and a failed resolution (a clear stone) are
    /// not reported here, a fit evaluates this thousands of times; [`FitModel::resolver_notes`]
    /// reports them once at the fitted parameters.
    fn resolve_zone(&self, zone_params: &[f64]) -> ZoneAbsorption {
        let recipe = self.recipe(zone_params);
        match resolve(&recipe, self.catalogue) {
            Ok((tensor, _)) => ZoneAbsorption::per_mm(tensor),
            Err(_) => ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new())),
        }
    }

    /// The cache entry for `params`, reset when the vector differs from the cached one.
    fn locked(&self, params: &[f64]) -> std::sync::MutexGuard<'_, ResolveCache> {
        let mut guard = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let same = guard.key.len() == params.len()
            && guard.key.iter().zip(params).all(|(k, p)| *k == p.to_bits());
        if !same {
            guard.key = params.iter().map(|p| p.to_bits()).collect();
            guard.base = vec![None; self.zones];
            guard.derivatives = (0..self.zones).map(|_| None).collect();
        }
        guard
    }

    fn zone_bounds(&self) -> (Vec<f64>, Vec<f64>) {
        let lo = (0..self.elements.len())
            .map(|i| (self.max_amount[i] * CHROMOPHORE_FLOOR_FRACTION).ln())
            .collect();
        let hi = (0..self.elements.len())
            .map(|i| self.max_amount[i].ln())
            .collect();
        (lo, hi)
    }
}

impl SpectralModel for ChromophoreModel {
    fn n_params(&self) -> usize {
        self.zones * self.elements.len()
    }

    fn alpha(&self, zone: usize, lambda_nm: f64, params: &[f64]) -> f64 {
        let mut guard = self.locked(params);
        if guard.base[zone].is_none() {
            let resolved = self.resolve_zone(self.zone_params(params, zone));
            guard.base[zone] = Some(resolved);
        }
        guard.base[zone]
            .as_ref()
            .map_or(0.0, |za| za.alpha(lambda_nm, None))
    }

    fn dalpha(&self, zone: usize, lambda_nm: f64, params: &[f64], out: &mut [f64]) {
        out.fill(0.0);
        let n = self.elements.len();
        let mut guard = self.locked(params);
        if guard.derivatives[zone].is_none() {
            let zp = self.zone_params(params, zone);
            let (lo, hi) = self.zone_bounds();
            let mut list = Vec::with_capacity(n);
            let mut moved = zp.to_vec();
            for i in 0..n {
                let up = (zp[i] + CHROMOPHORE_FD_STEP).min(hi[i]);
                let down = (zp[i] - CHROMOPHORE_FD_STEP).max(lo[i]);
                moved[i] = up;
                let high = self.resolve_zone(&moved);
                moved[i] = down;
                let low = self.resolve_zone(&moved);
                moved[i] = zp[i];
                list.push(Derivative {
                    high,
                    low,
                    span: up - down,
                });
            }
            guard.derivatives[zone] = Some(list);
        }
        if let Some(list) = &guard.derivatives[zone] {
            for (i, d) in list.iter().enumerate() {
                if d.span > 1e-12 {
                    out[zone * n + i] =
                        (d.high.alpha(lambda_nm, None) - d.low.alpha(lambda_nm, None)) / d.span;
                }
            }
        }
    }
}

/// The radical inverse of `n` in `base` (the Halton sequence).
fn radical_inverse(mut n: u64, base: u64) -> f64 {
    let (mut factor, mut result) = (1.0, 0.0);
    while n > 0 {
        factor /= base as f64;
        let digit_term = factor * (n % base) as f64;
        result += digit_term;
        n /= base;
    }
    result
}

/// Primes for the Halton starts, one per element (cycled).
const HALTON_BASES: [u64; 12] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];

impl FitModel for ChromophoreModel {
    fn as_spectral(&self) -> &dyn SpectralModel {
        self
    }

    fn kind(&self) -> ModelKind {
        ModelKind::Chromophore
    }

    fn zone_count(&self) -> usize {
        self.zones
    }

    fn per_zone(&self) -> usize {
        self.elements.len()
    }

    fn param_names(&self) -> Vec<String> {
        let mut names = Vec::with_capacity(self.n_params());
        for z in 0..self.zones {
            for id in &self.elements {
                names.push(format!("zone {z} {id}"));
            }
        }
        names
    }

    fn bounds(&self) -> (Vec<f64>, Vec<f64>) {
        let (lo, hi) = self.zone_bounds();
        (
            (0..self.zones).flat_map(|_| lo.clone()).collect(),
            (0..self.zones).flat_map(|_| hi.clone()).collect(),
        )
    }

    /// The `index`-th start places every element at a Halton fraction of its log range
    /// `[ln(1e-4 max), ln(max)]`. The recipe solver
    /// (`pleochroma::optics::chromophore::solver`) seeds from a coarse log grid over
    /// `[1e-3 max, max]`; its helpers are private, so this replicates the rule with a
    /// low-discrepancy sequence, which gives the same coverage for any number of starts.
    fn seed(&self, index: usize) -> Vec<f64> {
        let (lo, hi) = self.zone_bounds();
        let mut zone = Vec::with_capacity(self.elements.len());
        for i in 0..self.elements.len() {
            let u = radical_inverse(index as u64 + 1, HALTON_BASES[i % HALTON_BASES.len()]);
            let advance = u * (hi[i] - lo[i]);
            zone.push(lo[i] + advance);
        }
        (0..self.zones).flat_map(|_| zone.clone()).collect()
    }

    fn prior_rows(
        &self,
        params: &[f64],
        ctx: &PriorContext<'_>,
        out: &mut Vec<PriorRow>,
    ) -> Result<(), FitError> {
        if !ctx.model_priors {
            return Ok(());
        }
        let l1 = ctx.config.l1_weight;
        if l1 > 0.0 && l1.is_finite() {
            for (p, &theta) in params.iter().enumerate() {
                let i = p % self.elements.len();
                let x = self.amount(i, theta) / self.max_amount[i];
                let scale = (l1 * ctx.l1_weights[p]).sqrt();
                out.push(PriorRow {
                    value: scale * x,
                    entries: vec![(p, scale * x)],
                    tag: PriorTag::L1,
                });
            }
        }
        zone_pull_rows(
            self.elements.len(),
            self.zones,
            params,
            ctx.config.zone_pull_sigma,
            out,
        );
        Ok(())
    }

    fn resolver_notes(&self, params: &[f64]) -> Vec<String> {
        let mut notes: Vec<String> = Vec::new();
        for zone in 0..self.zones {
            let recipe = self.recipe(self.zone_params(params, zone));
            let outcome = resolve(&recipe, self.catalogue).map(|(_, warnings)| warnings);
            for note in resolution_notes(&outcome) {
                if !notes.contains(&note) {
                    notes.push(note);
                }
            }
        }
        notes
    }

    fn l1_weights(&self, params: &[f64]) -> Vec<f64> {
        params
            .iter()
            .enumerate()
            .map(|(p, &theta)| {
                let i = p % self.elements.len();
                let x = self.amount(i, theta) / self.max_amount[i];
                1.0 / (x + 1e-3)
            })
            .collect()
    }

    fn tensors(&self, params: &[f64]) -> Vec<AbsorptionTensor> {
        (0..self.zones)
            .map(|z| self.resolve_zone(self.zone_params(params, z)).tensor)
            .collect()
    }

    fn fd_step(&self) -> f64 {
        CHROMOPHORE_FD_STEP
    }

    fn host(&self) -> Option<&str> {
        Some(&self.host_id)
    }

    fn duplicate(&self) -> Box<dyn FitModel> {
        Box::new(Self {
            catalogue: self.catalogue,
            host_id: self.host_id.clone(),
            elements: self.elements.clone(),
            max_amount: self.max_amount.clone(),
            end_member: self.end_member.clone(),
            treatments: self.treatments.clone(),
            zones: self.zones,
            cache: Mutex::new(ResolveCache::default()),
        })
    }
}

/// The step in the log-amount of the central difference of [`ChromophoreModel`].
const CHROMOPHORE_FD_STEP: f64 = 0.02;

/// The smallest amount of a chromophore element, relative to its catalogue maximum. The
/// log-amount is bounded below by this, so "absent" is a tiny positive amount.
const CHROMOPHORE_FLOOR_FRACTION: f64 = 1e-4;
