//! Fermi-level model of the charge states of dopants in a host crystal (sapphire).
//!
//! A host with a `[host.fermi]` block in `chromophores.toml` can work out the charge state of
//! every dopant from the Fermi level instead of a fixed valence split. The Fermi level is set by
//! charge neutrality between the dopants (each charge state has an effective charge relative to
//! the site it replaces), the native defects (oxygen and aluminium vacancies, whose formation
//! energy depends on the oxygen potential of the growth atmosphere) and the free carriers, at the
//! temperature where the charge states freeze in (growth or the last anneal). Or the user fixes
//! the Fermi level and the model reports which co-dopant amount reaches it.
//!
//! The result is the same `element -> species -> fraction` map as
//! [`HostData::treated_split`](super::HostData::treated_split), so the resolver and every other
//! reader of the split need no new species logic. [`check`] judges whether such a crystal grows
//! cleanly.
//!
//! Energies are in eV above the valence-band maximum. Every level names its source and tier in
//! the data; the model never invents a number.

pub mod check;
mod solve;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use super::{ChromophoreCatalogue, ColorRecipe, HostData};

pub use check::{CheckReason, CrystalCheck, Verdict};
pub use solve::{
    CoDopantMove, DefectState, ElementState, FermiState, Reach, SpeciesShare, Split,
    co_dopant_towards, effective_conditions, natural_ef, shares_at, solve, split_for, undoped_ef,
};

/// Boltzmann constant in eV/K.
pub const K_B_EV: f64 = 8.617_333_262e-5;

/// The growth chemistry of a recipe with the amounts the resolver uses (clamped to the host's
/// bounds), with the co-dopant reach and the crystal check.
///
/// `None` when the recipe has no growth chemistry or its host no Fermi model.
#[must_use]
pub fn recipe_state(catalogue: &ChromophoreCatalogue, recipe: &ColorRecipe) -> Option<FermiState> {
    let input = recipe.fermi.as_ref()?;
    let host = catalogue.host(&recipe.host)?;
    let mut warnings = Vec::new();
    let amounts = super::resolve::clamped_amounts(catalogue, host, recipe, &mut warnings);
    solve(host, &amounts, input, &recipe.treatments)
}

/// The valence split a recipe resolves with: the Fermi model's for a recipe with growth
/// chemistry on a host that has one, else the host's fixed split under the recipe's treatments.
#[must_use]
pub fn recipe_split(host: &HostData, recipe: &ColorRecipe) -> Split {
    if let (Some(input), Some(_)) = (&recipe.fermi, &host.fermi) {
        let mut amounts = std::collections::BTreeMap::new();
        for e in &recipe.entries {
            *amounts.entry(e.id.clone()).or_insert(0.0) += e.amount;
        }
        split_for(host, &amounts, input, &recipe.treatments)
    } else {
        host.treated_split(&recipe.treatments, &|x| recipe.amount(x) > 0.0)
    }
}

/// Growth or anneal atmosphere; it sets the oxygen partial pressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Atmosphere {
    /// Hydrogen or forming gas (very low oxygen pressure).
    Reducing,
    /// Argon or nitrogen with a trace of oxygen.
    #[default]
    Neutral,
    /// Air.
    Oxidizing,
    /// Pure oxygen.
    StronglyOxidizing,
}

impl Atmosphere {
    /// Every atmosphere, from reducing to strongly oxidizing (the order of the UI choice).
    pub const ALL: [Self; 4] = [
        Self::Reducing,
        Self::Neutral,
        Self::Oxidizing,
        Self::StronglyOxidizing,
    ];

    /// The stable id the data and the files use.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Reducing => "reducing",
            Self::Neutral => "neutral",
            Self::Oxidizing => "oxidizing",
            Self::StronglyOxidizing => "strongly_oxidizing",
        }
    }

    /// The atmosphere with this id.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }
}

/// How the crystal is grown; it sets the temperature where the charge states freeze in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Growth {
    /// From the melt (Czochralski, Verneuil, floating zone).
    #[default]
    Melt,
    /// From a flux at a lower temperature.
    Flux,
}

/// Whether the Fermi level follows from the dopants or is set by the user.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FermiMode {
    /// Charge neutrality of dopants, native defects and carriers sets the Fermi level.
    #[default]
    FromDopants,
    /// The user's Fermi level in eV above the valence-band maximum.
    Fixed {
        /// The Fermi level in eV above the valence-band maximum.
        ef_ev: f64,
    },
}

/// A recipe's growth chemistry: the input of [`solve`].
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct FermiInput {
    /// How the Fermi level is found.
    #[serde(default)]
    pub mode: FermiMode,
    /// Growth atmosphere (an anneal treatment with its own conditions replaces it).
    #[serde(default)]
    pub atmosphere: Atmosphere,
    /// Growth method.
    #[serde(default)]
    pub growth: Growth,
}

/// The `[host.fermi]` block of a host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FermiData {
    /// Band gap in eV (the conduction-band minimum above the valence-band maximum).
    pub band_gap_ev: f64,
    /// Undoped Fermi level the data aim for, in eV (documentation and the legacy split).
    pub reference_ef_ev: f64,
    /// Where the reference Fermi level comes from.
    #[serde(default)]
    pub reference_ef_source: String,
    /// Temperature in K where charge states freeze in after melt growth.
    pub melt_temperature_k: f64,
    /// Temperature in K where charge states freeze in after flux growth.
    pub flux_temperature_k: f64,
    /// The oxygen chemical potential model.
    pub oxygen: OxygenPotential,
    /// Oxygen partial pressure per atmosphere.
    #[serde(rename = "atmosphere")]
    pub atmospheres: Vec<AtmosphereData>,
    /// Native defects that compensate the dopants.
    #[serde(rename = "native")]
    pub natives: Vec<NativeDefectData>,
    /// Dopants and co-dopants with their charge states and levels.
    #[serde(rename = "element")]
    pub elements: Vec<FermiElementData>,
    /// Free-carrier densities.
    pub carriers: CarrierData,
    /// Limits of the crystal check.
    pub check: CheckLimits,
}

impl FermiData {
    /// The element block of `element`, if the model knows it.
    #[must_use]
    pub fn element(&self, element: &str) -> Option<&FermiElementData> {
        self.elements.iter().find(|e| e.element == element)
    }

    /// Oxygen partial pressure of `atmosphere` in atm.
    #[must_use]
    pub fn po2_atm(&self, atmosphere: Atmosphere) -> f64 {
        self.atmospheres
            .iter()
            .find(|a| a.id == atmosphere.id())
            .map_or(1e-6, |a| a.po2_atm)
    }

    /// Freeze-in temperature in K of `growth`.
    #[must_use]
    pub const fn growth_temperature_k(&self, growth: Growth) -> f64 {
        match growth {
            Growth::Melt => self.melt_temperature_k,
            Growth::Flux => self.flux_temperature_k,
        }
    }

    /// Checks the block on load: the charge ladders, and that every number the model divides by
    /// or takes a logarithm of is finite and in its range.
    ///
    /// A ladder has its levels inside the gap, one level between neighbouring charge states and
    /// charges in steps of one.
    ///
    /// # Errors
    ///
    /// Returns a message naming the first inconsistent entry.
    pub fn validate(&self, host: &str) -> Result<(), String> {
        self.validate_conditions(host)?;
        self.validate_ladders(host)
    }

    /// The scalar part of [`Self::validate`]: gap, temperatures, reference level, oxygen
    /// potential, atmospheres, carriers and the limits of the crystal check.
    fn validate_conditions(&self, host: &str) -> Result<(), String> {
        let gap = self.band_gap_ev;
        if !positive(gap) {
            return Err(format!("{host}/fermi: band_gap_ev must be > 0"));
        }
        if !(0.0..=gap).contains(&self.reference_ef_ev) {
            return Err(format!(
                "{host}/fermi: reference_ef_ev must lie inside the gap"
            ));
        }
        let oxygen = &self.oxygen;
        for t in [
            self.melt_temperature_k,
            self.flux_temperature_k,
            oxygen.ref_temperature_k,
        ] {
            if !positive(t) {
                return Err(format!("{host}/fermi: temperatures must be > 0 K"));
            }
        }
        // `OxygenPotential::at` holds the potential between `min_ev` and 0, so the reference
        // lies between them too.
        if !(positive(oxygen.ref_po2_atm)
            && oxygen.slope_ev_per_k.is_finite()
            && oxygen.min_ev.is_finite()
            && oxygen.min_ev <= oxygen.ref_ev
            && oxygen.ref_ev <= 0.0)
        {
            return Err(format!(
                "{host}/fermi: oxygen needs ref_po2_atm > 0, a finite slope and \
                 min_ev <= ref_ev <= 0"
            ));
        }
        for a in &self.atmospheres {
            if Atmosphere::from_id(&a.id).is_none() || !positive(a.po2_atm) {
                return Err(format!("{host}/fermi: atmosphere {:?} is invalid", a.id));
            }
        }
        if !(positive(self.carriers.nc_300k_cm3) && positive(self.carriers.nv_300k_cm3)) {
            return Err(format!(
                "{host}/fermi: the carrier densities of states must be > 0"
            ));
        }
        let check = &self.check;
        let limits = [
            check.vacancy_fail_ppma,
            check.vacancy_risk_ppma,
            check.total_dopant_risk_ppma,
            check.radius_mismatch,
            check.radius_min_ppma,
            check.metal_reduction_ef_ev,
            check.ef_tolerance_ev,
            check.solubility_trust_k,
        ];
        if !(limits.iter().all(|v| v.is_finite() && *v >= 0.0)
            && positive(check.host_radius_angstrom))
        {
            return Err(format!(
                "{host}/fermi: the check limits must be finite and not negative, and \
                 host_radius_angstrom > 0"
            ));
        }
        Ok(())
    }

    /// The species part of [`Self::validate`]: the charge ladders of the native defects and of
    /// the elements, and each one's own numbers.
    fn validate_ladders(&self, host: &str) -> Result<(), String> {
        let gap = self.band_gap_ev;
        let ladder = |what: &str, charges: &[i32], levels: &[f64]| -> Result<(), String> {
            if charges.is_empty() || levels.len() + 1 != charges.len() {
                return Err(format!(
                    "{host}/fermi/{what}: needs one level between neighbouring charge states"
                ));
            }
            if charges.windows(2).any(|w| w[1] - w[0] != 1) {
                return Err(format!(
                    "{host}/fermi/{what}: charges must rise in steps of one"
                ));
            }
            if levels
                .iter()
                .any(|l| !l.is_finite() || *l < 0.0 || *l > gap)
            {
                return Err(format!(
                    "{host}/fermi/{what}: levels must lie inside the gap"
                ));
            }
            Ok(())
        };
        for n in &self.natives {
            ladder(&n.id, &n.charges, &n.levels_ev)?;
            if !n.charges.contains(&n.anchor_charge) {
                return Err(format!(
                    "{host}/fermi/{}: anchor_charge is not a charge",
                    n.id
                ));
            }
            if !(positive(n.sites_cm3) && n.anchor_ev.is_finite() && n.mu_o_factor.is_finite()) {
                return Err(format!(
                    "{host}/fermi/{}: sites_cm3 must be > 0, anchor_ev and mu_o_factor finite",
                    n.id
                ));
            }
        }
        for e in &self.elements {
            ladder(&e.element, &e.charges, &e.levels_ev)?;
            if e.species.len() != e.charges.len() {
                return Err(format!(
                    "{host}/fermi/{}: one species per charge state",
                    e.element
                ));
            }
            if !positive(e.max_ppma) {
                return Err(format!("{host}/fermi/{}: max_ppma must be > 0", e.element));
            }
            if e.co_dopant && e.charges.iter().any(|c| *c < 0) && e.charges.iter().any(|c| *c > 0) {
                return Err(format!(
                    "{host}/fermi: co-dopant {} must be a pure donor or a pure acceptor",
                    e.element
                ));
            }
            e.validate_limits(host)?;
        }
        Ok(())
    }
}

/// Whether `x` is a finite number above zero.
const fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.0
}

/// The oxygen chemical potential `Δμ_O(T, pO2)` relative to half an O2 molecule.
///
/// `Δμ_O = ref_ev + slope_ev_per_k (T - T_ref) + (k/2) (T ln pO2 - T_ref ln pO2_ref)`, held
/// between `min_ev` (the metal / oxide limit) and 0 (oxygen gas).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OxygenPotential {
    /// `Δμ_O` at the reference temperature and pressure, in eV.
    pub ref_ev: f64,
    /// Reference temperature in K.
    pub ref_temperature_k: f64,
    /// Reference oxygen pressure in atm.
    pub ref_po2_atm: f64,
    /// Temperature slope of the standard oxygen potential in eV/K.
    pub slope_ev_per_k: f64,
    /// Lowest `Δμ_O` (equilibrium with the metal), in eV.
    pub min_ev: f64,
    /// Where the numbers come from.
    #[serde(default)]
    pub source: String,
}

impl OxygenPotential {
    /// `Δμ_O` at `temperature_k` and `po2_atm`.
    #[must_use]
    pub fn at(&self, temperature_k: f64, po2_atm: f64) -> f64 {
        let k2 = 0.5 * K_B_EV;
        let shift = k2
            * temperature_k.mul_add(
                po2_atm.max(1e-300).ln(),
                -self.ref_temperature_k * self.ref_po2_atm.max(1e-300).ln(),
            );
        // Not `clamp`, which panics on a floor above its ceiling: the load check keeps `min_ev`
        // at or below 0, and a block built by hand with a higher one gets 0 here.
        self.slope_ev_per_k
            .mul_add(temperature_k - self.ref_temperature_k, self.ref_ev + shift)
            .max(self.min_ev)
            .min(0.0)
    }
}

/// One atmosphere's oxygen pressure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtmosphereData {
    /// Atmosphere id (`"reducing"`, `"neutral"`, `"oxidizing"`, `"strongly_oxidizing"`).
    pub id: String,
    /// Oxygen partial pressure in atm.
    pub po2_atm: f64,
}

/// A native point defect: charge states, levels and formation energy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeDefectData {
    /// Stable id (`"V_O"`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Site density per cm^3 (oxygen or aluminium sites).
    pub sites_cm3: f64,
    /// Charge states, rising in steps of one.
    pub charges: Vec<i32>,
    /// Transition level between each pair of neighbouring charges, eV above the VBM.
    pub levels_ev: Vec<f64>,
    /// The charge state whose formation energy is given.
    pub anchor_charge: i32,
    /// Formation energy of the anchor charge at `E_F = 0` and the reference `Δμ_O`, in eV.
    pub anchor_ev: f64,
    /// Change of the formation energy per eV of `Δμ_O - Δμ_O,ref` (+1 for `V_O`, -3/2 for
    /// `V_Al`).
    pub mu_o_factor: f64,
    /// Where the numbers come from.
    #[serde(default)]
    pub source: String,
}

/// A dopant or co-dopant in the Fermi model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FermiElementData {
    /// Element symbol (`"Fe"`).
    pub element: String,
    /// Species labels per charge state (`["Fe2+", "Fe3+", "Fe4+"]`), the labels the
    /// chromophores' `valence` uses.
    pub species: Vec<String>,
    /// Effective charge of each species relative to the site it replaces.
    pub charges: Vec<i32>,
    /// Transition level between each pair of neighbouring species, eV above the VBM.
    pub levels_ev: Vec<f64>,
    /// Tier per level: `"measured"`, `"derived"`, `"estimated"`.
    #[serde(default)]
    pub level_tiers: Vec<String>,
    /// Where the levels come from.
    #[serde(default)]
    pub level_source: String,
    /// Largest amount a recipe may hold, in ppma of all atoms.
    pub max_ppma: f64,
    /// Whether the element is offered as a co-dopant that moves the Fermi level (Mg, Be, Si, Ge).
    #[serde(default)]
    pub co_dopant: bool,
    /// Solubility points `[temperature K, ppma]`, interpolated in `ln` against `1/T`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solubility: Vec<[f64; 2]>,
    /// The second phase that forms above the solubility (`"MgAl2O4 spinel"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_phase: Option<String>,
    /// Where the solubility comes from.
    #[serde(default)]
    pub solubility_source: String,
    /// Risk tags: `"metal_reduction"`, `"volatile"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub risks: Vec<String>,
    /// Amount in ppma above which the crystal is at risk for a reason named in `risk_note`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk_ppma: Option<f64>,
    /// What happens above `risk_ppma`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk_note: Option<String>,
    /// Six-coordinate ionic radius of the usual species in angstrom (Shannon 1976).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius_angstrom: Option<f64>,
}

impl FermiElementData {
    /// Whether any of the element's levels is only an estimate.
    #[must_use]
    pub fn has_estimated_level(&self) -> bool {
        self.level_tiers.iter().any(|t| t == "estimated")
    }

    /// The solubility points, the risk amount and the radius are numbers the check can use.
    ///
    /// Two solubility points at one temperature leave the slope between them undefined, so the
    /// temperatures must differ.
    fn validate_limits(&self, host: &str) -> Result<(), String> {
        let element = &self.element;
        if self
            .solubility
            .iter()
            .any(|[t, s]| !(positive(*t) && positive(*s)))
        {
            return Err(format!(
                "{host}/fermi/{element}: solubility points need T > 0 and a value > 0"
            ));
        }
        let mut temperatures: Vec<f64> = self.solubility.iter().map(|point| point[0]).collect();
        temperatures.sort_by(f64::total_cmp);
        if temperatures.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(format!(
                "{host}/fermi/{element}: solubility points need different temperatures"
            ));
        }
        if [self.risk_ppma, self.radius_angstrom]
            .into_iter()
            .flatten()
            .any(|v| !positive(v))
        {
            return Err(format!(
                "{host}/fermi/{element}: risk_ppma and radius_angstrom must be > 0"
            ));
        }
        Ok(())
    }
}

/// Free-carrier effective densities of states at 300 K (they scale with `T^1.5`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CarrierData {
    /// Conduction-band effective density of states at 300 K, cm^-3.
    pub nc_300k_cm3: f64,
    /// Valence-band effective density of states at 300 K, cm^-3.
    pub nv_300k_cm3: f64,
}

/// Limits of the crystal check (section 5 of the plan), all from the data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckLimits {
    /// Native vacancies (ppma) above which the crystal fails.
    pub vacancy_fail_ppma: f64,
    /// Native vacancies (ppma) above which the crystal is at risk.
    pub vacancy_risk_ppma: f64,
    /// Total dopants (ppma) above which the color prediction is less reliable.
    pub total_dopant_risk_ppma: f64,
    /// Relative radius mismatch above which an element without solubility data is at risk.
    pub radius_mismatch: f64,
    /// Amount (ppma) from which the radius rule applies.
    pub radius_min_ppma: f64,
    /// Fermi level (eV) above which metals that reduce easily may precipitate.
    pub metal_reduction_ef_ev: f64,
    /// Ionic radius of the replaced ion (Al3+) in angstrom.
    pub host_radius_angstrom: f64,
    /// How far a fixed Fermi level may sit from the dopants' own before a co-dopant is needed.
    pub ef_tolerance_ev: f64,
    /// How far (K) outside an element's measured solubility temperatures the solubility rule
    /// still says "Fails"; farther out the solubility is an extrapolation and it says "Risk".
    pub solubility_trust_k: f64,
    /// Where the limits come from.
    #[serde(default)]
    pub source: String,
}

/// Conditions an anneal treatment sets in the Fermi model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TreatmentFermi {
    /// Atmosphere of the anneal.
    pub atmosphere: Atmosphere,
    /// Temperature of the anneal in K (the charge states freeze in here).
    pub temperature_k: f64,
}

impl TreatmentFermi {
    /// Checks the conditions on load: the temperature is a finite number above 0 K.
    ///
    /// # Errors
    ///
    /// Returns a message that starts with `what` (the host and the treatment).
    pub fn validate(&self, what: &str) -> Result<(), String> {
        if positive(self.temperature_k) {
            Ok(())
        } else {
            Err(format!(
                "{what}: the growth-chemistry temperature must be > 0 K"
            ))
        }
    }
}
