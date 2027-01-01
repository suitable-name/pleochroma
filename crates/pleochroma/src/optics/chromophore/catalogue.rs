//! Chromophore catalogue data structures, validation, and consistency checks.

use std::{collections::BTreeSet, sync::OnceLock};

use serde::{Deserialize, Serialize};

mod chromophore;
mod host;
#[cfg(test)]
mod tests;
mod treatments;

pub use chromophore::{
    BandData, ChromophoreData, FluorescenceData, PairCalibration, QuenchData, SidebandData,
};
pub use host::HostData;

/// Global chromophore catalogue instance.
static CATALOGUE: OnceLock<ChromophoreCatalogue> = OnceLock::new();

/// The root chromophore catalogue holding all gemstone hosts and their chromophore data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChromophoreCatalogue {
    /// Data schema version.
    pub data_version: u32,
    /// List of host crystal / glass definitions.
    #[serde(rename = "host")]
    pub hosts: Vec<HostData>,
}

impl ChromophoreCatalogue {
    /// Returns the global singleton instance parsed from the embedded `chromophores.toml`.
    ///
    /// # Panics
    ///
    /// Panics if the embedded catalogue fails to parse or validate (a build-time data error
    /// caught by the unit tests).
    #[must_use]
    pub fn global() -> &'static Self {
        CATALOGUE.get_or_init(|| {
            let toml_src = include_str!("../../../data/chromophores.toml");
            Self::from_toml(toml_src).expect("canonical chromophores.toml must parse and validate")
        })
    }

    /// Parses and validates a catalogue from TOML source text.
    ///
    /// Validation also performs the load-time band normalisation: `lorentzian` and `edge`
    /// bands are converted into the renderer's Gaussian-in-energy shape (see
    /// [`BandData::convert_shape`]).
    ///
    /// # Errors
    ///
    /// Returns an error string if TOML parsing fails or schema validation fails.
    pub fn from_toml(src: &str) -> Result<Self, String> {
        let mut cat: Self = toml::from_str(src).map_err(|e| format!("TOML parse error: {e}"))?;
        cat.validate_and_normalize()?;
        Ok(cat)
    }

    /// Finds a host by its stable lowercase identifier (e.g. `"corundum"`).
    #[must_use]
    pub fn host(&self, id: &str) -> Option<&HostData> {
        self.hosts.iter().find(|h| h.id == id)
    }

    /// Finds a host by its display name (e.g. `"Corundum"`).
    #[must_use]
    pub fn host_by_name(&self, name: &str) -> Option<&HostData> {
        self.hosts.iter().find(|h| h.name == name)
    }

    /// Finds the host corresponding to a built-in material name (e.g. `"Ruby"` -> Corundum).
    #[must_use]
    pub fn host_for_material(&self, material_name: &str) -> Option<&HostData> {
        self.hosts.iter().find(|h| {
            h.materials
                .iter()
                .any(|m| m.eq_ignore_ascii_case(material_name))
        })
    }

    /// Finds an end member by its id in any host (garnet end members appear in several hosts
    /// with identical data; the first in canonical host order wins).
    #[must_use]
    pub fn end_member(&self, id: &str) -> Option<&EndMemberData> {
        self.hosts
            .iter()
            .flat_map(|h| h.end_members.iter())
            .find(|m| m.id == id)
    }

    /// Returns the unique selectable ids offered for `host_id`, sorted.
    ///
    /// An id is an element symbol (`"Cr"`, `"Fe"`, ...) for ion, pair, colloid and color-centre
    /// chromophores, or an end-member id (`"almandine"`) for `end_member` chromophores. Suspect
    /// chromophores/bands are not offered. `intensity`-unit centres have no element basis and
    /// contribute no element. The recipe keys its entries by exactly these ids.
    #[must_use]
    pub fn selectable_elements(&self, host_id: &str) -> Vec<String> {
        let Some(host) = self.host(host_id) else {
            return Vec::new();
        };

        host.selectable_elements()
    }

    /// The selectable elements a recipe without growth chemistry can color with: on a host with
    /// a Fermi model, the Fermi-only elements (those the fixed `valence_split` does not list and
    /// that compensate no pair) are left out, since the fixed split keeps them near their
    /// undoped state. Other hosts: [`Self::selectable_elements`].
    #[must_use]
    pub fn fixed_split_elements(&self, host_id: &str) -> Vec<String> {
        let Some(host) = self.host(host_id) else {
            return Vec::new();
        };
        self.selectable_elements(host_id)
            .into_iter()
            .filter(|id| host.colors_without_growth_chemistry(id))
            .collect()
    }

    /// Treatments available under the host's default fixed split and a set of present elements.
    #[must_use]
    pub fn selectable_treatments(&self, host_id: &str, present: &[&str]) -> Vec<&TreatmentData> {
        let mut recipe = super::recipe::ColorRecipe::new(host_id, self.data_version);
        for id in present {
            recipe.set_amount(id, 1.0);
        }
        self.selectable_recipe_treatments(&recipe)
            .unwrap_or_default()
    }

    /// Treatments with an applicable effect or growth condition for this recipe.
    ///
    /// # Errors
    ///
    /// Returns a recipe error for an unknown host or invalid concentration.
    pub fn selectable_recipe_treatments(
        &self,
        recipe: &super::recipe::ColorRecipe,
    ) -> Result<Vec<&TreatmentData>, super::recipe::ResolveError> {
        use super::{
            recipe::{ResolveError, ResolveWarning},
            resolve::{apply_treatments, clamped_amounts},
        };

        let host = self
            .host(&recipe.host)
            .ok_or_else(|| ResolveError::HostNotFound(recipe.host.clone()))?;
        let mut stage = recipe.clone();
        let mut warnings = Vec::new();
        let mut eligible = Vec::new();
        for treatment in &host.treatments {
            stage.treatments.clone_from(&recipe.treatments);
            if !stage.treatments.contains(&treatment.id) {
                stage.treatments.push(treatment.id.clone());
            }
            warnings.clear();
            let amounts = clamped_amounts(host, &stage, &mut warnings)?;
            apply_treatments(host, &stage, &amounts, &mut warnings);
            if !warnings.iter().any(|warning| {
                matches!(
                    warning, ResolveWarning::TreatmentSkipped { id, .. } if id == &treatment.id
                )
            }) {
                eligible.push(treatment);
            }
        }
        Ok(eligible)
    }

    /// End-member fractions of a recipe for hosts with end members: the recipe's end-member
    /// entries plus the colorless remainder, so the fractions sum to exactly 1.
    ///
    /// Returns `None` for hosts without end members, or when the entries sum to more than 1.
    #[must_use]
    pub fn end_member_fractions(
        &self,
        recipe: &super::recipe::ColorRecipe,
    ) -> Option<Vec<(String, f64)>> {
        let host = self.host(&recipe.host)?;
        host.end_member_fractions(|id| recipe.amount(id))
    }

    /// Linearly interpolated `(ri, sg)` for a recipe on a host with end members.
    #[must_use]
    pub fn recipe_optics(&self, recipe: &super::recipe::ColorRecipe) -> Option<(f64, f64)> {
        self.host(&recipe.host)?
            .end_member_optics(|id| recipe.amount(id))
    }
}

impl HostData {
    /// Interpolates refractive index and specific gravity from this host's end members.
    #[must_use]
    pub fn end_member_optics(&self, amount: impl Fn(&str) -> f64) -> Option<(f64, f64)> {
        let (ri, sg, total) = self.end_member_fractions(amount)?.into_iter().try_fold(
            (0.0, 0.0, 0.0),
            |(ri, sg, total), (id, fraction)| {
                let member = self.end_members.iter().find(|member| member.id == id)?;
                Some((
                    fraction.mul_add(member.ri, ri),
                    fraction.mul_add(member.sg, sg),
                    total + fraction,
                ))
            },
        )?;
        Some((ri / total, sg / total))
    }
}

impl ChromophoreCatalogue {
    /// Validates all fields, sorts entries canonically, and performs consistency checks.
    fn validate_and_normalize(&mut self) -> Result<(), String> {
        let mut host_ids = BTreeSet::new();
        for host in &self.hosts {
            if !host_ids.insert(host.id.clone()) {
                return Err(format!("Duplicate host id: {}", host.id));
            }
        }

        // Sort hosts by ID for canonical order
        self.hosts.sort_by(|a, b| a.id.cmp(&b.id));

        for host in &mut self.hosts {
            host.validate_and_normalize()?;
        }

        Ok(())
    }
}

impl HostData {
    pub(super) fn selectable_elements(&self) -> Vec<String> {
        let mut ids: BTreeSet<String> = BTreeSet::new();
        for chromo in &self.chromophores {
            if !chromo.is_offered() {
                continue;
            }
            if chromo.kind == "end_member" {
                if let Some(em) = &chromo.end_member {
                    ids.insert(em.clone());
                }
                continue;
            }
            if chromo.kind == "ivct_pair" {
                for el in chromo.pair_elements() {
                    ids.insert(el.to_string());
                }
                if let Some(comp) = &chromo.compensator {
                    ids.insert(comp.element.clone());
                }
                continue;
            }
            if chromo.conc_unit == "intensity" {
                continue;
            }
            for el in &chromo.elements {
                ids.insert(el.clone());
            }
        }
        // Every element of the Fermi model is selectable, the colorless co-dopants included.
        if let Some(fermi) = &self.fermi {
            ids.extend(fermi.elements.iter().map(|e| e.element.clone()));
        }
        ids.into_iter().collect()
    }
}

/// Leading element symbol of a species label (`"Fe2+"` -> `"Fe"`, `"Ti4+"` -> `"Ti"`).
#[must_use]
pub fn species_element(species: &str) -> &str {
    let end = species
        .char_indices()
        .find(|(_, c)| !c.is_ascii_alphabetic())
        .map_or(species.len(), |(i, _)| i);
    &species[..end]
}

/// Linearly interpolated refractive index and specific gravity over garnet (or any) end-member
/// fractions, using the end-member data of the global catalogue.
///
/// `fractions` are `(end_member_id, mole_fraction)` pairs. Unknown ids are ignored; negative or
/// non-finite fractions count as 0. If the sum is below 1 the remainder is pyrope (the
/// colorless garnet remainder); if it exceeds 1 the fractions are renormalised. An empty input
/// is pure pyrope.
#[must_use]
pub fn garnet_optics(fractions: &[(&str, f64)]) -> (f64, f64) {
    let cat = ChromophoreCatalogue::global();
    let mut used: Vec<(&EndMemberData, f64)> = Vec::new();
    let mut sum = 0.0;
    for (id, x) in fractions {
        let x = if x.is_finite() { x.max(0.0) } else { 0.0 };
        if x <= 0.0 {
            continue;
        }
        if let Some(em) = cat.end_member(id) {
            used.push((em, x));
            sum += x;
        }
    }
    if sum < 1.0
        && let Some(pyrope) = cat.end_member("pyrope")
    {
        used.push((pyrope, 1.0 - sum));
        sum = 1.0;
    }
    if used.is_empty() || sum <= 0.0 {
        return (1.714, 3.58);
    }
    let (ri, sg) = used
        .iter()
        .fold((0.0, 0.0), |(r, s), (em, x)| (r + em.ri * x, s + em.sg * x));
    (ri / sum, sg / sum)
}

/// Scale the free portion of a concentration constraint after reserving the locked amount.
pub(super) fn free_scale(maximum: f64, locked: f64, free: f64) -> Option<f64> {
    if !locked.is_finite() || locked > maximum * (1.0 + 1e-9) {
        return None;
    }
    if locked + free > maximum * (1.0 + 1e-9) && free > 0.0 {
        Some((maximum - locked).max(0.0) / free)
    } else {
        Some(1.0)
    }
}

/// Fixed list of concentration unit names.
const FIXED_UNITS: [&str; 4] = ["ppm_site", "ppma_all", "mol_fraction", "intensity"];

/// Oxide table: name, molar mass in g/mol, cations per formula unit.
const OXIDES: [(&str, f64, f64); 15] = [
    ("Cr2O3", 151.99, 2.0),
    ("Fe2O3", 159.69, 2.0),
    ("FeO", 71.84, 1.0),
    ("V2O3", 149.88, 2.0),
    ("MnO", 70.94, 1.0),
    ("Mn2O3", 157.90, 2.0),
    ("CoO", 74.93, 1.0),
    ("CuO", 79.55, 1.0),
    ("NiO", 74.69, 1.0),
    ("Nd2O3", 336.48, 2.0),
    ("Er2O3", 382.56, 2.0),
    ("CeO2", 172.11, 1.0),
    ("Pr6O11", 1021.44, 6.0),
    ("TiO2", 79.87, 1.0),
    ("UO3", 286.03, 1.0),
];

/// Returns `(molar mass, cations per formula unit)` for a known oxide name.
fn oxide_data(name: &str) -> Option<(f64, f64)> {
    OXIDES
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|&(_, m, k)| (m, k))
}

/// Whether `unit` is in the fixed unit list (`wt_pct_oxide:<known oxide>` included).
#[must_use]
pub fn unit_is_valid(unit: &str) -> bool {
    if let Some(ox) = unit.strip_prefix("wt_pct_oxide:") {
        return oxide_data(ox).is_some();
    }
    FIXED_UNITS.contains(&unit)
}

/// Default FWHM in cm^-1 given to an `edge` band that carries none (a soft absorption edge of
/// about 0.37 eV).
pub const EDGE_DEFAULT_FWHM_CM1: f64 = 3000.0;

/// Chromophore kinds the validator accepts.
const KINDS: [&str; 6] = [
    "ion",
    "ivct_pair",
    "end_member",
    "color_centre",
    "colloid",
    "intrinsic",
];

/// Whether a chromophore of this kind carries a concentration of its own (`ion`, `color_centre`,
/// `colloid`). `intrinsic` rows are the host matrix, `end_member` rows carry a mole fraction of
/// the host and `ivct_pair` rows are counted through their partners. One list for the summed
/// caps and for the targets a treatment may create, so the two cannot drift.
pub(super) fn carries_concentration(kind: &str) -> bool {
    matches!(kind, "ion" | "color_centre" | "colloid")
}

/// Pairing law of an `ivct_pair` that counts the first partner only (the second is a constituent
/// of the host formula).
pub(super) const PAIRING_LINEAR_FIRST_PARTNER: &str = "linear_first_partner";

/// A solid-solution end member (garnet pyrope, almandine, ...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndMemberData {
    /// Stable id used as the recipe entry id (`"almandine"`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Refractive index (sodium D) of the pure end member.
    pub ri: f64,
    /// Specific gravity of the pure end member.
    pub sg: f64,
    /// Whether this is the colorless remainder end member (exactly one per host).
    #[serde(default)]
    pub colorless: bool,
}

/// A treatment that modifies the recipe or valence state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreatmentData {
    /// Stable identifier (e.g. `"reducing_anneal"`).
    pub id: String,
    /// Human-readable title.
    pub name: String,
    /// Physical conditions (e.g. `"1400°C, H2"`).
    pub conditions: String,
    /// Required precursor elements (e.g. `["Fe", "Ti"]`); the `effects` do nothing, with a
    /// warning, unless all are present in the recipe.
    ///
    /// They guard the fixed `effects` only. A recipe with growth chemistry takes the `fermi`
    /// conditions whatever it holds: an anneal's atmosphere and temperature act on every dopant.
    #[serde(default)]
    pub requires: Vec<String>,
    /// List of effects produced by this treatment.
    #[serde(default, rename = "effect")]
    pub effects: Vec<TreatmentEffectData>,
    /// Conditions the treatment sets in the Fermi model (a recipe with growth chemistry uses
    /// these instead of `effects`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fermi: Option<super::fermi::TreatmentFermi>,
    /// Additional element prerequisites specific to growth chemistry, such as a diffusion source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub growth_requires: Vec<String>,
}

/// A specific effect produced by a treatment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreatmentEffectData {
    /// Effect type: `"valence_shift"`, `"create_centre"`, or `"remove_centre"`.
    #[serde(rename = "type")]
    pub effect_type: String,
    /// Element whose valence split is shifted (`valence_shift` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<String>,
    /// `valence_shift`: source species label (`"Fe3+"`). `create_centre`: precursor element
    /// whose amount bounds the centre (absent: no precursor, intensity is `max_intensity` of the
    /// centre's `conc_max`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Target species label for `valence_shift`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// `valence_shift`: fraction of the source species converted. `create_centre` with a
    /// precursor: fraction of the precursor converted into the centre (default 1.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fraction: Option<f64>,
    /// Id of the target chromophore (`create_centre`, `remove_centre`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub centre_id: Option<String>,
    /// `create_centre` without precursor: centre intensity as a fraction of its `conc_max`
    /// (1.0 if the chromophore has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_intensity: Option<f64>,
    /// A specific species inventory consumed by a centre-forming effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precursor: Option<SpeciesPrecursor>,
    /// Multiplier on the target's coefficient for `remove_centre`; polarization weights are
    /// untouched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub factor: Option<f64>,
    /// `remove_centre`: restrict the factor to bands with these centres in nm (1 nm tolerance);
    /// empty means every band of the target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands_nm: Vec<f64>,
}

/// A calibrated precursor pool counted in atoms of a named species.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeciesPrecursor {
    /// The selectable element that supplies the inventory.
    pub element: String,
    /// The species label in that element's valence split.
    pub species: String,
    /// Precursor atoms consumed by each created centre.
    pub atoms_per_centre: u8,
}

impl TreatmentData {
    pub(super) fn allowed(&self, growth: bool, present: impl Fn(&str) -> bool) -> bool {
        if growth {
            self.fermi.is_some() && self.growth_requires.iter().all(|id| present(id))
        } else {
            !self.effects.is_empty() && self.requires.iter().all(|id| present(id))
        }
    }
}

/// A reported pair for which this host lacks a calibrated model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UncalibratedPair {
    /// Distinct donor and acceptor species, written in that order.
    pub partners: [String; 2],
    /// What evidence is missing.
    pub reason: String,
}

impl HostData {
    fn validate_pair_inventory(&self) -> Result<(), String> {
        let known_species = |symbol: &str| {
            let element = species_element(symbol);
            !element.is_empty() && element != symbol && self.element_unit(element).is_some()
        };
        let mut seen = BTreeSet::new();
        for pair in &self.uncalibrated_pairs {
            if pair.reason.trim().is_empty()
                || !pair.partners.iter().all(|species| known_species(species))
                || pair.partners[0] == pair.partners[1]
                || !seen.insert(&pair.partners)
            {
                return Err(format!(
                    "{}: invalid uncalibrated pair {:?}",
                    self.id, pair.partners
                ));
            }
        }
        Ok(())
    }
}

/// A compensating element of an `ivct_pair`: the partner species it is subtracted from.
///
/// The active partner concentration is `max(0, c_partner - c_compensator)`, both converted to
/// the same basis (sites per cm^3) through the host's number densities. The subtract rule is
/// the only one defined (`rule = "subtract"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompensatorData {
    /// Compensating element symbol (`"Mg"`).
    pub element: String,
    /// Partner species label it is subtracted from (`"Ti4+"`).
    pub subtract_from: String,
    /// Rule name; only `"subtract"` exists.
    #[serde(default = "default_compensator_rule")]
    pub rule: String,
}

fn default_compensator_rule() -> String {
    "subtract".to_string()
}
