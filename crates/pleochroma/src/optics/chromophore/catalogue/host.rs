//! Host crystal / glass data and the host-level validation of the chromophore catalogue.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{
    ChromophoreData, EndMemberData, TreatmentData, oxide_data, species_element, unit_is_valid,
};
use crate::optics::chromophore::fermi::{FermiData, K_B_EV, shares_at};

/// Data for a host crystal or glass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostData {
    /// Stable lowercase identifier (e.g. `"corundum"`).
    pub id: String,
    /// Display name (e.g. `"Corundum"`).
    pub name: String,
    /// Chemical formula (e.g. `"Al2O3"`).
    pub formula: String,
    /// Optical class: `"isotropic"`, `"uniaxial"`, or `"biaxial"`.
    pub optical: String,
    /// Axis mapping confidence for biaxial hosts (`"verified"`, `"secondary"`, or `"unknown"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis_mapping_confidence: Option<String>,
    /// Biaxial hosts: the crystallographic axis length in angstrom along which each ray vibrates,
    /// keyed by the band `pol` key (`a` = alpha, `b` = beta, `g` = gamma, i.e. smallest to
    /// largest refractive index). The mapping is stored by axis length, not by the a/b/c letter,
    /// because the letters differ with the cell setting (Pnma, Pbnm, Pmnb) while the physics does
    /// not: chrysoberyl alpha 4.43, beta 9.40, gamma 5.48 angstrom; zoisite alpha 5.55,
    /// beta 10.0, gamma 16.2 angstrom; forsterite alpha 10.2, beta 6.0, gamma 4.76 angstrom.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ray_axis_angstrom: BTreeMap<String, f64>,
    /// Intrinsic UV cutoff edge wavelength in nm, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uv_edge_nm: Option<f64>,
    /// Built-in gemstone material names that map to this host.
    pub materials: Vec<String>,
    /// Density in g/cm^3.
    pub density_g_cm3: f64,
    /// Formula unit molecular weight in g/mol.
    pub formula_weight_g_mol: f64,
    /// Number of cation sites per formula unit.
    pub sites_per_fu: f64,
    /// Cation site density in cm^-3.
    pub cation_site_density_cm3: f64,
    /// Total atom density in cm^-3.
    pub total_atom_density_cm3: f64,
    /// Host-level compositional or spectroscopic rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
    /// Per-host valence split: element -> species label (e.g. `"Fe2+"`) -> fraction of that
    /// element in the species. An element with an entry only populates the listed species; an
    /// element without one is not split (every chromophore sees the full amount). This is the
    /// untreated state of the host. [`HostData::treated_split`] applies a recipe's treatments.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub valence_split: BTreeMap<String, BTreeMap<String, f64>>,
    /// Optional explicit input unit per element (otherwise derived from the host's chromophores).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub element_units: BTreeMap<String, String>,
    /// Solid-solution end members (garnet, olivine): sum of fractions is exactly 1 with a
    /// colorless remainder.
    #[serde(default, rename = "end_member", skip_serializing_if = "Vec::is_empty")]
    pub end_members: Vec<EndMemberData>,
    /// Treatments that can act on this host's recipe.
    #[serde(default, rename = "treatment", skip_serializing_if = "Vec::is_empty")]
    pub treatments: Vec<TreatmentData>,
    /// Chromophore definitions for this host.
    #[serde(default, rename = "chromophore", skip_serializing_if = "Vec::is_empty")]
    pub chromophores: Vec<ChromophoreData>,
    /// Reported pairs missing a calibration or the relevant site occupancy model.
    #[serde(
        default,
        rename = "uncalibrated_pair",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub uncalibrated_pairs: Vec<super::UncalibratedPair>,
    /// The Fermi-level charge-state model ([`crate::optics::chromophore::fermi`]), for hosts that
    /// have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fermi: Option<FermiData>,
}

impl HostData {
    /// Whether `id` belongs to the recipes without growth chemistry: always on a host without a
    /// Fermi model; otherwise when it is not in the Fermi model, the fixed `valence_split` lists
    /// it, or it compensates a pair.
    #[must_use]
    pub fn colors_without_growth_chemistry(&self, id: &str) -> bool {
        let Some(fermi) = &self.fermi else {
            return true;
        };
        fermi.element(id).is_none()
            || self.valence_split.contains_key(id)
            || self
                .chromophores
                .iter()
                .any(|c| c.compensator.as_ref().is_some_and(|k| k.element == id))
    }

    /// Calculates the number density of absorbing sites in cm^-3 for one concentration unit.
    ///
    /// Returns 0.0 for an unknown unit (the validator rejects those at load time) and 1.0 for the
    /// dimensionless `intensity` unit.
    #[must_use]
    pub fn n_site_for_unit(&self, unit: &str) -> f64 {
        const N_AVOGADRO: f64 = 6.022_140_76e23;

        if let Some(oxide) = unit.strip_prefix("wt_pct_oxide:") {
            let Some((m_ox, num_cations)) = oxide_data(oxide) else {
                return 0.0;
            };
            let mass_ox_per_cm3 = 0.01 * self.density_g_cm3;
            (num_cations * mass_ox_per_cm3 / m_ox) * N_AVOGADRO
        } else {
            match unit {
                "ppma_all" => 1e-6 * self.total_atom_density_cm3,
                "mol_fraction" => self.cation_site_density_cm3,
                "ppm_site" => 1e-6 * self.cation_site_density_cm3,
                "intensity" => 1.0,
                _ => 0.0,
            }
        }
    }

    /// Whether a treatment of this host creates (or removes) the chromophore `chromo_id`.
    #[must_use]
    pub fn is_treatment_created(&self, chromo_id: &str) -> bool {
        self.treatments.iter().any(|t| {
            t.effects.iter().any(|e| {
                e.effect_type == "create_centre" && e.centre_id.as_deref() == Some(chromo_id)
            })
        })
    }

    /// Input unit of an element amount in a recipe for this host.
    ///
    /// Explicit `element_units` entry first; otherwise the unit of the first (canonical order)
    /// offered chromophore that is driven by the element, preferring plain ions over pairs and
    /// centres, and never `intensity`.
    #[must_use]
    pub fn element_unit(&self, element: &str) -> Option<String> {
        if let Some(u) = self.element_units.get(element) {
            return Some(u.clone());
        }
        for rank in ["ion", "colloid", "color_centre", "ivct_pair"] {
            for c in &self.chromophores {
                if c.kind == rank
                    && c.conc_unit != "intensity"
                    && c.is_offered()
                    && c.elements.iter().any(|e| e == element)
                {
                    return Some(c.conc_unit.clone());
                }
            }
        }
        None
    }

    /// Fraction of `element` in the species `species` (`None` species or an unsplit element
    /// give 1.0; a split element not listing the species gives 0.0).
    #[must_use]
    pub fn valence_fraction(
        split: &BTreeMap<String, BTreeMap<String, f64>>,
        element: &str,
        species: Option<&str>,
    ) -> f64 {
        let Some(species) = species else {
            return 1.0;
        };
        split
            .get(element)
            .map_or(1.0, |m| m.get(species).copied().unwrap_or(0.0))
    }

    /// The valence split after the `valence_shift` effects of `treatments`, applied in catalogue
    /// order; a treatment whose `requires` names an element that `present` reports absent is
    /// skipped (the same rule as `resolve::apply_treatments`, which uses this function).
    ///
    /// Treatments the host does not know are ignored here (the resolver warns about them
    /// separately). The other effect types (`create_centre`, `remove_centre`) do not touch the
    /// split.
    #[must_use]
    pub fn treated_split(
        &self,
        treatments: &[String],
        present: &dyn Fn(&str) -> bool,
    ) -> BTreeMap<String, BTreeMap<String, f64>> {
        let mut split = self.valence_split.clone();
        // A host with a Fermi model splits the elements its `valence_split` leaves out at the
        // undoped reference Fermi level and the melt temperature, so a species-bound chromophore
        // of such an element does not see the whole amount.
        if let Some(fermi) = &self.fermi {
            let kt = K_B_EV * fermi.melt_temperature_k;
            for e in &fermi.elements {
                if !split.contains_key(&e.element) {
                    let shares = shares_at(e, fermi.reference_ef_ev, kt);
                    split.insert(
                        e.element.clone(),
                        e.species.iter().cloned().zip(shares).collect(),
                    );
                }
            }
        }
        for treatment in &self.treatments {
            if !treatments.iter().any(|t| t == &treatment.id) {
                continue;
            }
            if !treatment.requires.iter().all(|r| present(r.as_str())) {
                continue;
            }
            for eff in &treatment.effects {
                if eff.effect_type != "valence_shift" {
                    continue;
                }
                let (Some(el), Some(from), Some(to), Some(frac)) =
                    (&eff.element, &eff.from, &eff.to, eff.fraction)
                else {
                    continue;
                };
                let m = split.entry(el.clone()).or_default();
                let moved = m.get(from).copied().unwrap_or(0.0) * frac.clamp(0.0, 1.0);
                *m.entry(from.clone()).or_insert(0.0) -= moved;
                *m.entry(to.clone()).or_insert(0.0) += moved;
            }
        }
        split
    }

    /// Upper bound of a selectable id's amount in its input unit, under the host's untreated
    /// valence split.
    ///
    /// End members: 1.0. Elements: the largest `conc_max` of the offered chromophores driven
    /// by the element, converted into its input unit; hosts without any `conc_max` fall back to
    /// full occupation of the cation sites. This is [`Self::element_conc_max_split`] with
    /// [`Self::valence_split`]; a recipe with treatments is bounded by the split its treatments
    /// produce, see [`Self::treated_split`].
    #[must_use]
    pub fn element_conc_max(&self, id: &str) -> f64 {
        self.element_conc_max_split(id, &self.valence_split)
    }

    /// `element_conc_max` under a given valence split (the recipe's treated split): a chromophore
    /// that represents one valence species (`valence` set) whose fraction is 0 under `split`
    /// cannot absorb and contributes no bound. Everything else as `element_conc_max`.
    #[must_use]
    pub fn element_conc_max_split(
        &self,
        id: &str,
        split: &BTreeMap<String, BTreeMap<String, f64>>,
    ) -> f64 {
        if self.end_members.iter().any(|m| m.id == id) {
            return 1.0;
        }
        let Some(unit) = self.element_unit(id) else {
            return 0.0;
        };
        let n_in = self.n_site_for_unit(&unit);
        if n_in <= 0.0 {
            return 0.0;
        }
        let mut best: f64 = 0.0;
        for c in &self.chromophores {
            if c.is_offered()
                && c.compensator.as_ref().is_some_and(|k| k.element == id)
                && let Some(m) = c.conc_max
            {
                // A compensator can cancel at most the whole partner it subtracts from.
                best = best.max(m * self.n_site_for_unit(&c.conc_unit) / n_in);
            }
            if !c.is_offered() || c.conc_unit == "intensity" || !c.elements.iter().any(|e| e == id)
            {
                continue;
            }
            if let Some(species) = &c.valence
                && c.elements.len() == 1
                && Self::valence_fraction(split, id, Some(species.as_str())) <= 0.0
            {
                continue;
            }
            if let Some(m) = c.conc_max {
                best = best.max(m * self.n_site_for_unit(&c.conc_unit) / n_in);
            }
        }
        // An element no chromophore bounds (a co-dopant such as Si, or one whose colored species
        // is empty under `split`) takes the Fermi model's limit.
        if best <= 0.0
            && let Some(e) = self.fermi.as_ref().and_then(|f| f.element(id))
        {
            best = e.max_ppma * 1e-6 * self.total_atom_density_cm3 / n_in;
        }
        let site_bound = self.cation_site_density_cm3 / n_in;
        if best > 0.0 {
            best.min(site_bound)
        } else {
            site_bound
        }
    }

    /// The offered multi-element chromophores whose `conc_max` bounds the SUM of their elements,
    /// each with its `n_site_for_unit(conc_unit)`.
    ///
    /// A chromophore qualifies when it is of kind `ion`, `colloid` or `color_centre`, lists two or
    /// more different elements, has a unit other than `intensity`, a `conc_max` and a positive
    /// site density for its unit. Pairs, end members and intensity centres are not included (a
    /// pair is bounded through its partners, an intensity centre has no element amount). A
    /// suspect chromophore is not offered and caps nothing (tanzanite's heated V3+ / Ti4+ row).
    #[must_use]
    pub fn summed_caps(&self) -> Vec<(&ChromophoreData, f64)> {
        self.chromophores
            .iter()
            .filter_map(|c| {
                if !super::carries_concentration(&c.kind)
                    || c.conc_unit == "intensity"
                    || !c.elements.iter().any(|e| *e != c.elements[0])
                    || !c.is_offered()
                    || c.conc_max.is_none()
                {
                    return None;
                }
                let n_own = self.n_site_for_unit(&c.conc_unit);
                (n_own > 0.0).then_some((c, n_own))
            })
            .collect()
    }

    /// Factor that converts an amount of `element` in its input unit into the unit whose site
    /// density is `n_own`; `None` when the element has no input unit.
    pub(in crate::optics::chromophore) fn to_unit_factor(
        &self,
        element: &str,
        n_own: f64,
    ) -> Option<f64> {
        let unit = self.element_unit(element)?;
        Some(self.n_site_for_unit(&unit) / n_own)
    }

    /// The distinct elements of `chromo` (those with an input unit) with their factor into the
    /// unit whose site density is `n_own`, in the order the chromophore lists them.
    fn element_factors<'a>(&self, chromo: &'a ChromophoreData, n_own: f64) -> Vec<(&'a str, f64)> {
        let mut out: Vec<(&str, f64)> = Vec::new();
        for element in &chromo.elements {
            if out.iter().any(|(seen, _)| *seen == element.as_str()) {
                continue;
            }
            if let Some(factor) = self.to_unit_factor(element, n_own) {
                out.push((element.as_str(), factor));
            }
        }
        out
    }

    /// Scales down, proportionally, the elements of every offered chromophore of kind `ion`,
    /// `colloid` or `color_centre` that lists two or more elements, has a non-`intensity` unit and
    /// a `conc_max` (see [`Self::summed_caps`]), when their summed amount (each converted from the
    /// element's input unit into the chromophore's unit) exceeds `conc_max`. Returns
    /// `(id, before, after)` for each changed amount, in catalogue order. Pairs, end members and
    /// intensity centres are untouched.
    pub fn cap_summed_amounts(
        &self,
        amounts: &mut BTreeMap<String, f64>,
    ) -> Vec<(String, f64, f64)> {
        let mut changed = Vec::new();
        for (chromo, n_own) in self.summed_caps() {
            let Some(max) = chromo.conc_max else { continue };
            // (element, amount, factor into the chromophore's unit) of the elements in the recipe.
            let parts: Vec<(&str, f64, f64)> = self
                .element_factors(chromo, n_own)
                .into_iter()
                .filter_map(|(element, factor)| {
                    let amount = amounts.get(element).copied().unwrap_or(0.0);
                    (amount > 0.0).then_some((element, amount, factor))
                })
                .collect();
            let sum: f64 = parts
                .iter()
                .map(|&(_, amount, factor)| amount * factor)
                .sum();
            if let Some(scale) = super::free_scale(max, 0.0, sum)
                && scale < 1.0
            {
                for (element, before, _) in parts {
                    let after = before * scale;
                    amounts.insert(element.to_string(), after);
                    changed.push((element.to_string(), before, after));
                }
            }
        }
        changed
    }

    /// The room `id` has left in the multi-element chromophores it drives (see
    /// [`Self::cap_summed_amounts`]): the smallest `conc_max` minus the partner elements' amounts,
    /// converted into `id`'s input unit and floored at 0. `None` when `id` drives no such
    /// chromophore.
    #[must_use]
    pub fn summed_room(&self, id: &str, amount_of: &dyn Fn(&str) -> f64) -> Option<f64> {
        let n_in = self.n_site_for_unit(&self.element_unit(id)?);
        if n_in <= 0.0 {
            return None;
        }
        let mut room: Option<f64> = None;
        for (chromo, n_own) in self.summed_caps() {
            let Some(max) = chromo.conc_max else { continue };
            if !chromo.elements.iter().any(|element| element == id) {
                continue;
            }
            let partners: f64 = self
                .element_factors(chromo, n_own)
                .into_iter()
                .filter(|&(element, _)| element != id)
                .map(|(element, factor)| amount_of(element).max(0.0) * factor)
                .sum();
            let in_id_unit = (max - partners) * n_own / n_in;
            room = Some(room.map_or(in_id_unit, |prev| prev.min(in_id_unit)));
        }
        room.map(|left| left.max(0.0))
    }

    /// End-member fractions with the colorless remainder, `None` if the host has no end members
    /// or the entries sum to more than 1 (tolerance 1e-9).
    #[must_use]
    pub fn end_member_fractions(&self, amount: impl Fn(&str) -> f64) -> Option<Vec<(String, f64)>> {
        if self.end_members.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        let mut sum = 0.0;
        let mut remainder_id = None;
        for m in &self.end_members {
            if m.colorless {
                remainder_id = Some(m.id.clone());
                continue;
            }
            let x = amount(&m.id);
            let x = if x.is_finite() {
                x.clamp(0.0, 1.0)
            } else {
                0.0
            };
            sum += x;
            out.push((m.id.clone(), x));
        }
        if sum > 1.0 + 1e-9 {
            return None;
        }
        if let Some(r) = remainder_id {
            out.push((r, (1.0 - sum).max(0.0)));
        }
        Some(out)
    }

    pub(super) fn validate_and_normalize(&mut self) -> Result<(), String> {
        let host_id = self.id.clone();
        if !matches!(self.optical.as_str(), "isotropic" | "uniaxial" | "biaxial") {
            return Err(format!(
                "Host {host_id}: unknown optical class {}",
                self.optical
            ));
        }

        let host_numbers = [
            ("density_g_cm3", self.density_g_cm3),
            ("formula_weight_g_mol", self.formula_weight_g_mol),
            ("sites_per_fu", self.sites_per_fu),
            ("cation_site_density_cm3", self.cation_site_density_cm3),
            ("total_atom_density_cm3", self.total_atom_density_cm3),
        ];
        for (name, value) in host_numbers {
            if !value.is_finite() || value <= 0.0 {
                return Err(format!(
                    "Host {host_id}: {name} must be finite and positive, got {value}"
                ));
            }
        }

        let mut chromo_ids = BTreeSet::new();
        for chromo in &self.chromophores {
            if !chromo_ids.insert(chromo.id.clone()) {
                return Err(format!(
                    "Duplicate chromophore id {} in host {host_id}",
                    chromo.id
                ));
            }
        }

        // Ray axis lengths: biaxial hosts only, keys a/b/g, positive finite lengths.
        if !self.ray_axis_angstrom.is_empty() {
            if self.optical != "biaxial" {
                return Err(format!(
                    "Host {host_id}: ray_axis_angstrom is for biaxial hosts only"
                ));
            }
            if self
                .ray_axis_angstrom
                .iter()
                .any(|(k, v)| !matches!(k.as_str(), "a" | "b" | "g") || !v.is_finite() || *v <= 0.0)
            {
                return Err(format!("Host {host_id}: invalid ray_axis_angstrom"));
            }
        }

        // Valence splits: fractions in [0, 1], total at most 1.
        for (el, split) in &self.valence_split {
            let total: f64 = split.values().sum();
            if split
                .values()
                .any(|f| !f.is_finite() || !(0.0..=1.0).contains(f))
                || total > 1.0 + 1e-9
            {
                return Err(format!("Host {host_id}: invalid valence split for {el}"));
            }
        }
        for (el, unit) in &self.element_units {
            // An `intensity` amount has no site density, so it is never a recipe element unit.
            if !unit_is_valid(unit) || unit == "intensity" {
                return Err(format!(
                    "Host {host_id}: invalid element unit {unit} for {el}"
                ));
            }
        }

        // End members: unique ids, exactly one colorless remainder.
        if !self.end_members.is_empty() {
            let mut ids = BTreeSet::new();
            for m in &self.end_members {
                if !ids.insert(m.id.clone()) {
                    return Err(format!("Host {host_id}: duplicate end member {}", m.id));
                }
                if !m.ri.is_finite() || !m.sg.is_finite() || m.ri <= 1.0 || m.sg <= 0.0 {
                    return Err(format!(
                        "Host {host_id}: end member {} has invalid ri/sg",
                        m.id
                    ));
                }
            }
            if self.end_members.iter().filter(|m| m.colorless).count() != 1 {
                return Err(format!(
                    "Host {host_id}: exactly one colorless end member required"
                ));
            }
            self.end_members.sort_by(|a, b| a.id.cmp(&b.id));
        }

        // Sort chromophores by ID
        let mut chromophores = std::mem::take(&mut self.chromophores);
        chromophores.sort_by(|a, b| a.id.cmp(&b.id));

        let optical = self.optical.clone();
        for chromo in &mut chromophores {
            chromo.validate_and_normalize(self, &optical)?;
        }
        self.chromophores = chromophores;
        for chromo in &self.chromophores {
            chromo.validate_pair_calibration(self)?;
        }

        self.validate_pair_inventory()?;
        self.validate_labels()?;
        self.validate_treatments()?;
        self.validate_growth_scales()?;
        self.validate_fermi()
    }

    /// A chromophore's `growth_chemistry_scale` is above 0 and at most 1, and it belongs to one
    /// species the host's Fermi model knows.
    fn validate_growth_scales(&self) -> Result<(), String> {
        for c in &self.chromophores {
            let Some(scale) = c.growth_chemistry_scale else {
                continue;
            };
            let what = format!("{}/{}: growth_chemistry_scale", self.id, c.id);
            if !scale.is_finite() || scale <= 0.0 || scale > 1.0 {
                return Err(format!("{what} must be above 0 and at most 1, got {scale}"));
            }
            let species = c.valence.as_deref().filter(|_| c.elements.len() == 1);
            let known = species
                .zip(c.elements.first())
                .is_some_and(|(species, element)| {
                    self.fermi
                        .as_ref()
                        .and_then(|fermi| fermi.element(element))
                        .is_some_and(|e| e.species.iter().any(|s| s == species))
                });
            if !known {
                return Err(format!(
                    "{what} needs a valence that is a species of the host's growth chemistry"
                ));
            }
        }
        Ok(())
    }

    /// The Fermi block is consistent and names only species the chromophores can read, and
    /// every treatment's growth-chemistry conditions are usable.
    pub(super) fn validate_fermi(&self) -> Result<(), String> {
        for t in &self.treatments {
            let Some(conditions) = &t.fermi else {
                continue;
            };
            let what = format!("{}/treatment/{}", self.id, t.id);
            if self.fermi.is_none() {
                return Err(format!(
                    "{what}: growth-chemistry conditions need a [host.fermi] block"
                ));
            }
            conditions.validate(&what)?;
        }
        let Some(fermi) = &self.fermi else {
            return Ok(());
        };
        fermi.validate(&self.id)?;
        for e in &fermi.elements {
            if self.element_unit(&e.element).is_none() {
                return Err(format!(
                    "{}/fermi/{}: the element needs an input unit (element_units)",
                    self.id, e.element
                ));
            }
            if let Some(split) = self.valence_split.get(&e.element)
                && let Some(missing) = split.keys().find(|s| !e.species.contains(s))
            {
                return Err(format!(
                    "{}/fermi/{}: valence split species {missing:?} is not a Fermi species",
                    self.id, e.element
                ));
            }
        }
        Ok(())
    }

    /// Valence and partner labels name species of the host's split, and treatment ids are unique.
    ///
    /// A label is checked where its element has a split in the host (an unsplit element gives
    /// every species the whole amount) and only for chromophores that are not created by a
    /// treatment or an `intensity` centre, which never read the split.
    fn validate_labels(&self) -> Result<(), String> {
        let host_id = &self.id;
        let mut treatment_ids = BTreeSet::new();
        for t in &self.treatments {
            if !treatment_ids.insert(t.id.as_str()) {
                return Err(format!("Duplicate treatment id {} in host {host_id}", t.id));
            }
        }
        let in_split = |element: &str, species: &str| {
            self.valence_split
                .get(element)
                .is_none_or(|m| m.contains_key(species))
        };
        for c in &self.chromophores {
            if c.conc_unit == "intensity" || self.is_treatment_created(&c.id) {
                continue;
            }
            let labels = c
                .partners
                .iter()
                .map(|p| (species_element(p), p.as_str()))
                .chain(
                    c.valence
                        .as_deref()
                        .zip(c.elements.first())
                        .filter(|_| c.elements.len() == 1)
                        .map(|(v, el)| (el.as_str(), v)),
                );
            for (element, species) in labels {
                if !in_split(element, species) {
                    return Err(format!(
                        "{host_id}/{}: label {species:?} is not a species of the {element} valence split",
                        c.id
                    ));
                }
            }
        }
        Ok(())
    }
}
