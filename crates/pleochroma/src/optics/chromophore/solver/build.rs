//! The linear model of a (subset, treatment combination), built from the host's chromophores.

use std::{collections::BTreeMap, sync::Arc};

use super::{
    C_MIN_FRAC, N,
    model::{Item, Model, PairTerm, SumCap, add_scaled, unit_spectrum_of},
    search::Search,
};
use crate::optics::chromophore::{
    fermi::FermiInput,
    recipe::{ColorRecipe, ResolveWarning},
    resolve::{Removal, Treated, apply_treatments, effective_concentration},
};

/// The unit spectrum and the unit `c^2` spectrum of each present element, keyed by element.
type ElementSpectra<'p> = (BTreeMap<&'p str, Vec<f64>>, BTreeMap<&'p str, Vec<f64>>);

impl<'a> Search<'a> {
    /// Unit spectrum (`modes * N`, mm^-1 per unit of effective concentration) of one chromophore.
    /// The cached vector is shared, never copied: a use clones the handle only.
    pub(super) fn unit_spectrum(
        &self,
        key: &str,
        idx: usize,
        removals: Option<&Vec<Removal>>,
    ) -> Arc<Vec<f64>> {
        let cache_key = (key.to_string(), idx);
        if let Some(v) = self.unit_cache.borrow().get(&cache_key) {
            return Arc::clone(v);
        }
        let v = Arc::new(unit_spectrum_of(
            &self.host.chromophores[idx],
            removals,
            &self.host.optical,
            self.modes,
            false,
        ));
        self.unit_cache
            .borrow_mut()
            .insert(cache_key, Arc::clone(&v));
        v
    }

    /// Builds the linear model of `ids` under the treatment combination `combo`, with the
    /// request's growth chemistry.
    pub(super) fn build_model(&self, ids: &[&String], combo: &[String]) -> Model<'a> {
        self.build_model_at(ids, combo, self.req.fermi)
    }

    /// Builds the linear model of `ids` under the treatment combination `combo` and the growth
    /// chemistry `fermi`.
    ///
    /// The model is linear in the amounts where `fermi` holds the Fermi level fixed (or is
    /// `None`): a level that follows the amounts would move with them.
    pub(super) fn build_model_at(
        &self,
        ids: &[&String],
        combo: &[String],
        fermi: Option<FermiInput>,
    ) -> Model<'a> {
        let host = self.host;
        let key = combo.join("+");
        let mut stub = ColorRecipe::new(&host.id, self.cat.data_version);
        stub.treatments = combo.to_vec();
        stub.fermi = fermi;
        let len = self.modes * N;

        // Elements present: free subset and non-zero locks.
        let mut present: Vec<(&str, bool)> = ids.iter().map(|s| (s.as_str(), true)).collect();
        present.extend(
            self.locked
                .iter()
                .filter(|(_, v)| **v > 0.0)
                .map(|(k, _)| (k.as_str(), false)),
        );

        // Treatment state with every present element at an epsilon amount (gates `requires`).
        let eps: BTreeMap<String, f64> = present
            .iter()
            .map(|(id, _)| ((*id).to_string(), 1e-100))
            .collect();
        let mut warnings = Vec::new();
        let treated0 = apply_treatments(host, &stub, &eps, &mut warnings);

        // A treatment can create a precursor-free constant or consume competing species.
        // Apply its centre inventory once per actual presence set. The unbudgeted forward
        // spectrum preserves discontinuities at zero and handles saturation and competition.
        let dynamic = self.is_dynamic(combo, fermi);
        let (mut base, pairs) = if dynamic {
            (vec![0.0; len], Vec::new())
        } else {
            self.base_and_pairs(&key, &treated0, &present, len)
        };
        let (mut element_spectrum, mut element_quad) = if dynamic {
            (BTreeMap::new(), BTreeMap::new())
        } else {
            self.element_spectra(&key, &stub, &eps, &present, &mut warnings)
        };

        let mut amounts = BTreeMap::new();
        let mut locked_em_sum = 0.0;
        for (id, &v) in &self.locked {
            if v > 0.0 {
                if let Some(s) = element_spectrum.get(id.as_str()) {
                    add_scaled(&mut base, s, v);
                }
                if let Some(q) = element_quad.get(id.as_str()) {
                    add_scaled(&mut base, q, v * v);
                }
                if host.end_members.iter().any(|m| &m.id == id && !m.colorless) {
                    locked_em_sum += v;
                }
                amounts.insert(id.clone(), v);
            }
        }

        let items = self.build_items(
            ids,
            &treated0,
            &mut element_spectrum,
            &mut element_quad,
            len,
        );
        for item in &items {
            amounts.insert(item.id.clone(), 0.0);
        }
        let (feasible_locks, sum_caps) = self.feasibility(&items, &treated0, locked_em_sum);
        let c_capped = Vec::with_capacity(items.len());
        Model {
            host: Some(host),
            modes: self.modes,
            base,
            items,
            pairs,
            treated: Some(treated0),
            amounts,
            sum_caps,
            c_capped,
            scratch: vec![0.0; len],
            dynamic: dynamic.then_some(stub),
            feasible_locks,
        }
    }

    /// Whether the model must be evaluated through the forward resolver (a treatment, a pair
    /// law, a Fermi level that follows the dopants or a quadratic multi-element band) instead
    /// of as a linear sum of unit spectra.
    fn is_dynamic(&self, combo: &[String], fermi: Option<FermiInput>) -> bool {
        let host = self.host;
        !combo.is_empty()
            || !host.uncalibrated_pairs.is_empty()
            || host
                .chromophores
                .iter()
                .any(|chromo| chromo.pair_calibration.is_some())
            || matches!(
                fermi.map(|input| input.mode),
                Some(crate::optics::chromophore::fermi::FermiMode::FromDopants)
            )
            || host.chromophores.iter().any(|chromo| {
                chromo.elements.len() > 1
                    && chromo
                        .usable_bands()
                        .any(|band| band.quadratic_coeff.is_some())
            })
    }

    /// The upper bound of `id` under the treated valence split, as the resolver clamps.
    fn treated_max(&self, treated: &Treated, id: &str) -> f64 {
        if treated.charge_balanced {
            self.host.element_conc_max_split(id, &BTreeMap::new())
        } else {
            self.host.element_conc_max_split(id, &treated.split)
        }
    }

    /// The free items of `ids` with their bounds and unit spectra (taken out of the maps).
    fn build_items(
        &self,
        ids: &[&String],
        treated0: &Treated,
        element_spectrum: &mut BTreeMap<&str, Vec<f64>>,
        element_quad: &mut BTreeMap<&str, Vec<f64>>,
        len: usize,
    ) -> Vec<Item> {
        let host = self.host;
        let mut items = Vec::new();
        for id in ids {
            // The bound under the combination's treated split (the strike lowers the copper bound
            // of a glass to the colloid's), as the resolver clamps. A free id always has a positive
            // untreated bound, and the log grid needs `c_min > 0`, so a zero falls back to it.
            let mut c_max = self.treated_max(treated0, id);
            if c_max <= 0.0 {
                c_max = host.element_conc_max(id);
            }
            items.push(Item {
                id: (*id).clone(),
                end_member: host.end_members.iter().any(|m| &m.id == *id),
                c_min: C_MIN_FRAC * c_max,
                c_max,
                spectrum: element_spectrum
                    .remove(id.as_str())
                    .unwrap_or_else(|| vec![0.0; len]),
                quad: element_quad.remove(id.as_str()),
            });
        }
        items
    }

    /// Whether the locks fit the bounds (also of a dynamic model: the resolver clamps an
    /// over-bound lock, which would surface as a failed resolution instead of the typed
    /// `InfeasibleLocks`) and the sum caps, and the sum caps with the end-member cap.
    fn feasibility(
        &self,
        items: &[Item],
        treated0: &Treated,
        locked_em_sum: f64,
    ) -> (bool, Vec<SumCap>) {
        let within_bounds = self
            .locked
            .iter()
            .all(|(id, &amount)| amount >= 0.0 && amount <= self.treated_max(treated0, id));
        let mut sum_caps = self.sum_caps(items);
        if locked_em_sum > 0.0 || items.iter().any(|item| item.end_member) {
            sum_caps.push(SumCap {
                items: items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item.end_member)
                    .map(|(index, _)| (index, 1.0))
                    .collect(),
                maximum: 1.0,
                reserved: locked_em_sum,
            });
        }
        let caps_fit = sum_caps.iter().all(|cap| {
            crate::optics::chromophore::catalogue::free_scale(cap.maximum, cap.reserved, 0.0)
                .is_some()
        });
        (within_bounds && caps_fit, sum_caps)
    }

    /// The constant part of a model of `len` samples: the intrinsic spectra added up, and the
    /// IVCT pair terms whose elements are all `present`.
    fn base_and_pairs(
        &self,
        key: &str,
        treated0: &Treated,
        present: &[(&str, bool)],
        len: usize,
    ) -> (Vec<f64>, Vec<PairTerm<'a>>) {
        let mut base = vec![0.0; len];
        let mut pairs = Vec::new();
        for (idx, chromo) in self.host.chromophores.iter().enumerate() {
            if !chromo.is_offered() {
                continue;
            }
            match chromo.kind.as_str() {
                "intrinsic" => {
                    let u = self.unit_spectrum(key, idx, treated0.removals.get(&chromo.id));
                    add_scaled(&mut base, &u, 1.0);
                }
                "ivct_pair" if chromo.partners.len() == 2 => {
                    let elements: Vec<String> = chromo
                        .pair_elements()
                        .into_iter()
                        .map(str::to_string)
                        .collect();
                    if elements.iter().all(|e| present.iter().any(|(p, _)| p == e)) {
                        let spectrum =
                            self.unit_spectrum(key, idx, treated0.removals.get(&chromo.id));
                        pairs.push(PairTerm {
                            chromo,
                            elements,
                            spectrum,
                        });
                    }
                }
                _ => {}
            }
        }
        (base, pairs)
    }

    /// The unit spectrum and the unit `c^2` spectrum of every `present` element, found by probing
    /// the (linear) effective concentrations. `eps` holds every present element at an epsilon.
    fn element_spectra<'p>(
        &self,
        key: &str,
        stub: &ColorRecipe,
        eps: &BTreeMap<String, f64>,
        present: &[(&'p str, bool)],
        warnings: &mut Vec<ResolveWarning>,
    ) -> ElementSpectra<'p> {
        let host = self.host;
        let len = self.modes * N;
        let mut element_spectrum: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        let mut element_quad: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        for &(el, _) in present {
            let mut probe = eps.clone();
            probe.insert(el.to_string(), 1.0);
            let treated = apply_treatments(host, stub, &probe, warnings);
            let mut spectrum = vec![0.0; len];
            let mut quad = vec![0.0; len];
            let mut has_quad = false;
            for (idx, chromo) in host.chromophores.iter().enumerate() {
                if !chromo.is_offered() || matches!(chromo.kind.as_str(), "intrinsic" | "ivct_pair")
                {
                    continue;
                }
                let k = effective_concentration(host, chromo, &probe, &treated);
                if k.is_finite() && k > 1e-12 {
                    let u = self.unit_spectrum(key, idx, treated.removals.get(&chromo.id));
                    add_scaled(&mut spectrum, &u, k);
                    if chromo.usable_bands().any(|b| b.quadratic_coeff.is_some()) {
                        // c_eff = k * c, so the quadratic term is k^2 * c^2 * unit_quad.
                        let uq = unit_spectrum_of(
                            chromo,
                            treated.removals.get(&chromo.id),
                            &host.optical,
                            self.modes,
                            true,
                        );
                        add_scaled(&mut quad, &uq, k * k);
                        has_quad = true;
                    }
                }
            }
            element_spectrum.insert(el, spectrum);
            if has_quad {
                element_quad.insert(el, quad);
            }
        }
        (element_spectrum, element_quad)
    }

    /// The summed caps of the multi-element chromophores (`HostData::summed_caps`) that have at
    /// least one free item: the free items with their factor into the chromophore's unit, and
    /// the chromophore's `conc_max` minus what its locked elements already use.
    fn sum_caps(&self, items: &[Item]) -> Vec<SumCap> {
        let host = self.host;
        let mut out = Vec::new();
        for (chromo, n_own) in host.summed_caps() {
            let Some(max) = chromo.conc_max else { continue };
            let mut free = Vec::new();
            let mut reserved = 0.0;
            for (pos, element) in chromo.elements.iter().enumerate() {
                if chromo.elements[..pos].contains(element) {
                    continue;
                }
                let Some(factor) = host.to_unit_factor(element, n_own) else {
                    continue;
                };
                if let Some(idx) = items.iter().position(|item| &item.id == element) {
                    free.push((idx, factor));
                } else if let Some(&locked) = self.locked.get(element) {
                    let used = locked.max(0.0) * factor;
                    reserved += used;
                }
            }
            if !free.is_empty() || reserved > 0.0 {
                out.push(SumCap {
                    items: free,
                    maximum: max,
                    reserved,
                });
            }
        }
        out
    }
}
