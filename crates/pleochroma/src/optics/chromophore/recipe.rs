//! Color recipe and resolved band budget definitions.

use serde::{Deserialize, Deserializer, Serialize};

use crate::optics::absorption::{AbsorptionBand, AbsorptionTensor};

/// A physical chromophore recipe specifying host, concentration entries, treatments and scale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorRecipe {
    /// Host crystal identifier (e.g. `"corundum"`).
    pub host: String,
    /// Catalogue data version this recipe was built with.
    pub data_version: u32,
    /// Element and chromophore amounts, sorted by ID. Legacy duplicates are summed.
    #[serde(deserialize_with = "deserialize_entries")]
    pub entries: Vec<RecipeEntry>,
    /// Active treatments applied in catalogue order.
    pub treatments: Vec<String>,
    /// Global multiplier of every item's alpha (1.0 from `new`); must be finite.
    #[serde(deserialize_with = "finite_f64")]
    pub strength: f64,
    /// Reference stone path in mm for swatches and the solver (5.0 from `new`); must be finite.
    #[serde(deserialize_with = "finite_f32")]
    pub reference_path_mm: f32,
    /// Budgeted absorption bands; rendering reads these, so they are the single source of truth.
    pub resolved_bands: ResolvedBands,
    /// Growth chemistry: with it, a host with a Fermi model takes the charge states from the
    /// Fermi level ([`super::fermi`]); without it (every older recipe) the fixed valence split
    /// and the treatments' effects apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fermi: Option<super::fermi::FermiInput>,
}

impl ColorRecipe {
    /// Builds a new recipe with defaults (strength = 1.0, `reference_path_mm` = 5.0).
    #[must_use]
    pub fn new(host: impl Into<String>, data_version: u32) -> Self {
        Self {
            host: host.into(),
            data_version,
            entries: Vec::new(),
            treatments: Vec::new(),
            strength: 1.0,
            reference_path_mm: 5.0,
            resolved_bands: ResolvedBands::default(),
            fermi: None,
        }
    }

    /// Sets an element or end-member amount, maintaining sorted order.
    ///
    /// Non-finite amounts are rejected (the recipe is left unchanged and `false` is returned);
    /// negative amounts are stored as 0. The upper bound `conc_max` is applied by
    /// [`Self::clamp_amounts`] and by `resolve`, which know the host.
    pub fn set_amount(&mut self, id: &str, amount: f64) -> bool {
        if !amount.is_finite() {
            return false;
        }
        let amount = amount.max(0.0);
        if self.entries.iter().all(|entry| entry.amount.is_finite())
            && self.entries.windows(2).all(|pair| pair[0].id < pair[1].id)
        {
            match self
                .entries
                .binary_search_by(|entry| entry.id.as_str().cmp(id))
            {
                Ok(index) => self.entries[index].amount = amount,
                Err(index) => self.entries.insert(
                    index,
                    RecipeEntry {
                        id: id.to_owned(),
                        amount,
                    },
                ),
            }
            return true;
        }
        let mut entries = self.entries.clone();
        entries.retain(|entry| entry.id != id);
        entries.push(RecipeEntry {
            id: id.to_owned(),
            amount,
        });
        let Some(entries) = canonical_entries(entries) else {
            return false;
        };
        self.entries = entries;
        true
    }

    /// Sets the global strength; non-finite values are rejected and negative ones stored as 0.
    pub const fn set_strength(&mut self, strength: f64) -> bool {
        if !strength.is_finite() {
            return false;
        }
        self.strength = strength.max(0.0);
        true
    }

    /// Projects the requested amounts onto the active host and treatment bounds.
    ///
    /// Returns how many entries changed or were dropped. Legacy entries with the same ID are
    /// summed first. The recipe is left untouched if its host is absent or its amounts are
    /// non-finite.
    ///
    /// # Errors
    ///
    /// Returns a `ResolveError` for an unknown host or a non-finite amount or total.
    pub fn clamp_amounts(
        &mut self,
        catalogue: &super::catalogue::ChromophoreCatalogue,
    ) -> Result<usize, ResolveError> {
        let host = catalogue
            .host(&self.host)
            .ok_or_else(|| ResolveError::HostNotFound(self.host.clone()))?;
        let amounts = super::resolve::clamped_amounts(host, self, &mut Vec::new())?;
        let entries: Vec<_> = amounts
            .into_iter()
            .map(|(id, amount)| RecipeEntry { id, amount })
            .collect();
        let mut unmatched: Vec<_> = entries.iter().collect();
        let mut changed = 0;
        for previous in &self.entries {
            if let Some(position) = unmatched.iter().position(|&entry| entry == previous) {
                unmatched.swap_remove(position);
            } else {
                changed += 1;
            }
        }
        self.entries = entries;
        Ok(changed)
    }

    /// Gets the amount for an ID, summing legacy duplicates, or 0.0 if absent.
    #[must_use]
    pub fn amount(&self, id: &str) -> f64 {
        let mut values = self
            .entries
            .iter()
            .filter(|entry| entry.id == id)
            .map(|entry| entry.amount);
        let Some(first) = values.next() else {
            return 0.0;
        };
        let Some(second) = values.next() else {
            return first;
        };
        let mut duplicates: Vec<_> = values.collect();
        duplicates.extend([first, second]);
        duplicates.sort_by(f64::total_cmp);
        duplicates.into_iter().sum::<f64>() + 0.0
    }

    /// Removes all entries for an ID.
    pub fn remove_entry(&mut self, id: &str) {
        self.entries.retain(|e| e.id != id);
        if let Some(entries) = canonical_entries(self.entries.clone()) {
            self.entries = entries;
        }
    }
}

/// Sum duplicates in a deterministic order, rejecting invalid values and non-finite totals.
pub(super) fn canonical_entries(mut entries: Vec<RecipeEntry>) -> Option<Vec<RecipeEntry>> {
    if entries.iter().all(|entry| entry.amount.is_finite())
        && entries.windows(2).all(|pair| pair[0].id < pair[1].id)
    {
        return Some(entries);
    }
    entries.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.amount.total_cmp(&b.amount)));
    let mut merged: Vec<RecipeEntry> = Vec::with_capacity(entries.len());
    for mut entry in entries {
        if let Some(previous) = merged.last_mut().filter(|previous| previous.id == entry.id) {
            previous.amount += entry.amount;
            if !previous.amount.is_finite() {
                return None;
            }
        } else {
            if !entry.amount.is_finite() {
                return None;
            }
            entry.amount += 0.0;
            merged.push(entry);
        }
    }
    Some(merged)
}

fn deserialize_entries<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<RecipeEntry>, D::Error> {
    canonical_entries(Vec::<RecipeEntry>::deserialize(d)?)
        .ok_or_else(|| serde::de::Error::custom("non-finite total amount in color recipe"))
}

/// A single entry in a recipe: element/chromophore identifier and its numerical amount.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeEntry {
    /// Selectable identifier (e.g. `"Cr"`, `"Fe"`, or chromophore ID).
    pub id: String,
    /// Amount in the item's input unit; must be finite (deserialisation rejects NaN/inf).
    #[serde(deserialize_with = "finite_f64")]
    pub amount: f64,
}

fn finite_f64<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    let v = f64::deserialize(d)?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err(serde::de::Error::custom(
            "non-finite number in color recipe",
        ))
    }
}

fn finite_f32<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    let v = f32::deserialize(d)?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err(serde::de::Error::custom(
            "non-finite number in color recipe",
        ))
    }
}

/// A serialized snapshot of the budgeted [`AbsorptionTensor`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ResolvedBands {
    /// Ordinary ray / alpha bands.
    pub o_ray: Vec<AbsorptionBand>,
    /// Extraordinary ray / gamma bands.
    pub e_ray: Vec<AbsorptionBand>,
    /// Optional beta ray bands for trichroic biaxial materials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beta_ray: Option<Vec<AbsorptionBand>>,
    /// Whether the material has pleochroic absorption.
    pub is_pleochroic: bool,
}

impl ResolvedBands {
    /// Converts these budgeted bands into a live [`AbsorptionTensor`].
    #[must_use]
    pub fn to_tensor(&self) -> AbsorptionTensor {
        AbsorptionTensor::from_parts(
            self.o_ray.clone(),
            self.e_ray.clone(),
            self.beta_ray.clone(),
            false,
        )
    }

    /// Captures bands from an [`AbsorptionTensor`].
    #[must_use]
    pub fn from_tensor(tensor: &AbsorptionTensor) -> Self {
        Self {
            o_ray: tensor.o_ray.clone(),
            e_ray: tensor.e_ray.clone(),
            beta_ray: tensor.beta_ray.clone(),
            is_pleochroic: tensor.beta_ray.is_some() || tensor.o_ray != tensor.e_ray,
        }
    }
}

/// Warnings produced during forward model band budgeting.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolveWarning {
    /// Bands exceeded the GPU budget of 8 per eigenmode and the weakest were dropped.
    BandsDropped {
        /// Mode name (`"o_ray"`, `"e_ray"`, or `"beta_ray"`).
        mode: String,
        /// Number of dropped bands.
        count: usize,
        /// color difference Delta E 2000 caused by dropping them.
        delta_e: f64,
    },
    /// Bands exceeded the GPU budget of 8 per eigenmode and the cheapest pairs were merged into
    /// single energy Gaussians (moment matching, least color error first).
    BandsMerged {
        /// Mode name (`"o_ray"`, `"e_ray"`, or `"beta_ray"`).
        mode: String,
        /// Number of merges performed (each removes one band).
        count: usize,
        /// color difference Delta E 2000 caused by the merges.
        delta_e: f64,
    },
    /// A treatment was ignored because a required element is absent or the id is unknown.
    TreatmentSkipped {
        /// Treatment id.
        id: String,
        /// Why it was skipped.
        reason: String,
    },
    /// A reported site-specific pair could not be modeled for the present inventory.
    PairUnavailable {
        /// Donor species.
        donor: String,
        /// Acceptor species.
        acceptor: String,
        /// Missing calibration or the occupancy failure.
        reason: String,
    },
    /// A recipe entry that is not selectable in the host was ignored.
    UnknownEntry {
        /// Entry id.
        id: String,
    },
    /// A catalogue `requires` / `excludes` relation is violated: an active chromophore `id` whose
    /// `relation` partner `other` is active (`"excludes"`) or absent (`"requires"`). Advisory.
    Relation {
        /// The active chromophore carrying the relation.
        id: String,
        /// `"requires"` or `"excludes"`.
        relation: &'static str,
        /// The chromophore the relation names.
        other: String,
    },
    /// An amount above the host's bound under the recipe's treatments was clamped, or scaled down
    /// with its partner elements to the summed `conc_max` of a multi-element chromophore.
    AmountClamped {
        /// Entry id.
        id: String,
        /// Requested amount.
        requested: f64,
        /// Amount used.
        used: f64,
    },
}

/// Errors during forward model resolution.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolveError {
    /// The specified host crystal was not found in the catalogue.
    HostNotFound(String),
    /// An amount, the strength or the reference path is NaN or infinite.
    NonFinite(String),
    /// Garnet-style end-member fractions sum to more than 1.
    EndMemberSumExceeded(f64),
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HostNotFound(h) => write!(f, "Host crystal '{h}' not found in catalog"),
            Self::NonFinite(what) => write!(f, "Non-finite value in color recipe: {what}"),
            Self::EndMemberSumExceeded(sum) => write!(f, "End-member fractions sum to {sum} > 1"),
        }
    }
}

impl std::error::Error for ResolveError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optics::chromophore::{ChromophoreCatalogue, resolve};

    #[test]
    fn legacy_recipe_duplicates_canonicalize_and_replace_logical_amount() {
        let catalogue = ChromophoreCatalogue::global();
        let mut recipe = ColorRecipe::new("andalusite", catalogue.data_version);
        for (id, amount) in [("V", 0.125), ("Cr", 0.125), ("V", 0.25), ("Cr", 0.0)] {
            recipe.entries.push(RecipeEntry {
                id: id.into(),
                amount,
            });
        }
        let round_trip = |recipe: &ColorRecipe| -> ColorRecipe {
            toml::from_str(&toml::to_string(recipe).unwrap()).unwrap()
        };
        let mut merged = round_trip(&recipe);
        recipe.entries.reverse();
        assert_eq!(round_trip(&recipe), merged);
        assert_eq!(merged.entries.len(), 2);
        assert_eq!(merged.amount("V"), 0.375);
        assert_eq!(merged.amount("Cr"), 0.125);

        assert!(recipe.set_amount("V", 0.25));
        assert_eq!(recipe.entries.len(), 2);
        assert_eq!(recipe.amount("V"), 0.25);
        assert!(merged.set_amount("V", 0.4375));
        assert_eq!(merged.clamp_amounts(catalogue), Ok(2));
        let clamped = merged.clone();
        assert_eq!(merged.clamp_amounts(catalogue), Ok(0));
        assert_eq!(merged, clamped);
        let mut invalid = clamped;
        invalid
            .entries
            .extend([f64::MAX; 2].map(|amount| RecipeEntry {
                id: "V".to_owned(),
                amount,
            }));
        let serialized = toml::to_string(&invalid).unwrap();
        assert!(toml::from_str::<ColorRecipe>(&serialized).is_err());
        assert!(matches!(
            resolve(&invalid, catalogue),
            Err(ResolveError::NonFinite(_))
        ));
        let before = invalid.clone();
        assert!(matches!(
            invalid.clamp_amounts(catalogue),
            Err(ResolveError::NonFinite(_))
        ));
        assert_eq!(invalid, before);
    }

    #[test]
    fn resolved_band_snapshot_rebuilds_every_axis_and_derived_pleochroism() {
        let band = AbsorptionBand::new(500.0, 40.0, 2.0);
        let mut recipe = ColorRecipe::new("andalusite", 1);
        recipe.resolved_bands.e_ray.push(band);
        let decoded: ColorRecipe = toml::from_str(&toml::to_string(&recipe).unwrap()).unwrap();
        assert_eq!(
            decoded.resolved_bands.to_tensor(),
            AbsorptionTensor::from_parts(Vec::new(), vec![band], None, true),
        );
        recipe.resolved_bands.e_ray.clear();
        recipe.resolved_bands.beta_ray = Some(vec![band]);
        assert_eq!(
            recipe.resolved_bands.to_tensor(),
            AbsorptionTensor::biaxial(Vec::new(), vec![band], Vec::new()),
        );
        recipe.resolved_bands.beta_ray = None;
        recipe.resolved_bands.is_pleochroic = true;
        assert_eq!(
            recipe.resolved_bands.to_tensor(),
            AbsorptionTensor::isotropic(Vec::new())
        );
    }
}
