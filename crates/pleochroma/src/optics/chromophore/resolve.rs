//! Forward model resolution from [`ColorRecipe`] to [`AbsorptionTensor`].
//!
//! Dispatch is on the chromophore `kind` and its data fields (elements, partners, valence,
//! end member), never on id strings. Enforces:
//! - amounts clamped to `[0, conc_max]`, non-finite input rejected;
//! - explicit unit conversion between concentration bases through number densities;
//! - valence splits, treatments and centre intensities from the catalogue data;
//! - pairing law per pair: `clustered` / `clustered_min` give `min(cA, cB)`, `random` /
//!   `product` give `z * cA * cB * 1e-6` (both in `ppm_site`), and `linear_first_partner` gives
//!   `cA` (the second partner is a constituent of the host and is not a recipe input), with an
//!   optional data-driven
//!   compensator (`max(0, partner - compensator)`), active only when both partner elements are
//!   present;
//! - a data-driven quadratic term per band (`peak = k c + q c^2`, pair-enhanced Fe3+);
//! - end-member fractions with sum <= 1 and a colorless remainder;
//! - cm^-1 to mm^-1 unit conversion (divide by 10);
//! - GPU band budget of <= 8 bands per eigenmode: the cheapest pairs of energy Gaussians are
//!   merged first (color-weighted moment matching, `BandsMerged` with its dE00), whatever still
//!   exceeds the budget is dropped (CMF-weighted absorbance, `BandsDropped`); bands are emitted
//!   in `(centre, width, id)` order;
//! - pleochroic tensor construction according to host optical class (a missing pol key is
//!   weight 0, except for isotropic hosts).

mod amounts;
mod bands;
mod budget;
#[cfg(test)]
mod chemistry_tests;
mod pairs;
mod relations;
#[cfg(test)]
mod treatment_matrix_tests;

pub(super) use self::{
    amounts::{
        Treated, active_growth_treatments, apply_treatments, bound_split, clamped_amounts,
        effective_concentration,
    },
    bands::visit_bands,
    budget::{energy_params, merged_pair},
};
use self::{
    bands::{collect_bands, merge_bands, sorted, strip},
    budget::budget_bands,
    relations::relation_warnings,
};
use super::{
    catalogue::{BandData, ChromophoreCatalogue},
    recipe::{ColorRecipe, ResolveError, ResolveWarning},
};
use crate::optics::absorption::{AbsorptionBand, AbsorptionTensor};

/// A catalogue or solver value (`f64`) as the `f32` the band types hold.
fn f32_of(value: f64) -> f32 {
    crate::cast::f64_to_f32(value)
}

/// Upper bound on the `strength` multiplier.
pub(super) const MAX_STRENGTH: f64 = 1000.0;
/// Upper bound on a single band's peak in mm^-1 (keeps every `f32` cast finite).
pub(super) const MAX_PEAK_PER_MM: f64 = 1.0e4;

/// A band tagged with the id of the chromophore it came from.
pub(super) type TaggedBand = (AbsorptionBand, String);

/// Per-chromophore multipliers from `remove_centre` effects: `(bands_nm filter, factor)`.
pub(super) type Removal = (Vec<f64>, f64);

/// The product of the `remove_centre` factors that apply to `band`: a filter without centres hits
/// every band, otherwise a band within 1 nm of a listed centre. Shared by `resolve`, the
/// fluorescence excitation bands and the solver's unit spectra, so the three agree.
pub(super) fn removal_factor(band: &BandData, removals: Option<&Vec<Removal>>) -> f64 {
    let mut factor = 1.0;
    if let Some(rs) = removals {
        for (bands_nm, f) in rs {
            if bands_nm.is_empty() || bands_nm.iter().any(|c| (c - band.centre_nm).abs() < 1.0) {
                factor *= f;
            }
        }
    }
    factor
}

/// The polarisation weight of `band` under the first of `keys` it lists, `default` when none is
/// listed, never below 0.
pub(super) fn pol_weight(band: &BandData, keys: &[&str], default: f64) -> f64 {
    keys.iter()
        .find_map(|k| band.pol.get(*k).copied())
        .unwrap_or(default)
        .max(0.0)
}

/// Resolves a [`ColorRecipe`] into an [`AbsorptionTensor`].
///
/// # Errors
///
/// - [`ResolveError::HostNotFound`] if the recipe's host is not in the catalogue;
/// - [`ResolveError::NonFinite`] for a NaN/infinite amount, strength or reference path;
/// - [`ResolveError::EndMemberSumExceeded`] if end-member fractions sum to more than 1.
pub fn resolve(
    recipe: &ColorRecipe,
    catalogue: &ChromophoreCatalogue,
) -> Result<(AbsorptionTensor, Vec<ResolveWarning>), ResolveError> {
    resolve_impl(recipe, catalogue, true)
}

/// [`resolve`] without the <= 8 band budget (exact duplicates are still merged): the tensor
/// the solver's linear forward model corresponds to. Not for rendering (more than 8 bands).
#[cfg(test)]
pub(super) fn resolve_unbudgeted(
    recipe: &ColorRecipe,
    catalogue: &ChromophoreCatalogue,
) -> Result<AbsorptionTensor, ResolveError> {
    resolve_impl(recipe, catalogue, false).map(|(t, _)| t)
}

fn resolve_impl(
    recipe: &ColorRecipe,
    catalogue: &ChromophoreCatalogue,
    budget: bool,
) -> Result<(AbsorptionTensor, Vec<ResolveWarning>), ResolveError> {
    let host = catalogue
        .host(&recipe.host)
        .ok_or_else(|| ResolveError::HostNotFound(recipe.host.clone()))?;

    if !recipe.strength.is_finite() {
        return Err(ResolveError::NonFinite("strength".to_string()));
    }
    if !recipe.reference_path_mm.is_finite() {
        return Err(ResolveError::NonFinite("reference_path_mm".to_string()));
    }
    if let Some(e) = recipe.entries.iter().find(|e| !e.amount.is_finite()) {
        return Err(ResolveError::NonFinite(format!("amount of {}", e.id)));
    }
    if let Some(super::fermi::FermiInput {
        mode: super::fermi::FermiMode::Fixed { ef_ev },
        ..
    }) = recipe.fermi
        && !ef_ev.is_finite()
    {
        return Err(ResolveError::NonFinite("fermi ef_ev".to_string()));
    }
    let strength = recipe.strength.clamp(0.0, MAX_STRENGTH);

    let mut warnings = Vec::new();

    // 1. Clamped amounts keyed by selectable id.
    let amounts = clamped_amounts(host, recipe, &mut warnings)?;

    // 2. End members: fractions sum <= 1, colorless remainder (not absorbing).
    if !host.end_members.is_empty() {
        let sum: f64 = host
            .end_members
            .iter()
            .filter(|m| !m.colorless)
            .map(|m| amounts.get(&m.id).copied().unwrap_or(0.0))
            .sum();
        if sum > 1.0 + 1e-9 {
            return Err(ResolveError::EndMemberSumExceeded(sum));
        }
    }

    // 3. Valence split and treatments, all from data.
    let treated = apply_treatments(host, recipe, &amounts, &mut warnings);

    // 4. Chromophores -> tagged bands per eigenmode.
    let (raw_o, raw_e, raw_b) = collect_bands(host, &amounts, &treated, strength);
    let is_biaxial = host.optical == "biaxial";
    let is_uniaxial = host.optical == "uniaxial";

    warnings.extend(relation_warnings(host, &amounts, &treated));
    warnings.extend(pairs::warnings(host, &amounts, &treated));

    // Merge bands with the same centre and width, then budget each mode to <= 8 bands.
    let ref_path = f64::from(recipe.reference_path_mm);
    let fit = |raw: Vec<TaggedBand>, mode: &str| {
        let merged = merge_bands(sorted(raw));
        if budget {
            budget_bands(merged, mode, ref_path)
        } else {
            (merged, Vec::new())
        }
    };
    let (budgeted_o, warn_o) = fit(raw_o, "o_ray");
    let (budgeted_e, warn_e) = fit(raw_e, "e_ray");
    let (budgeted_b, warn_b) = fit(raw_b, "beta_ray");
    warnings.extend(warn_o.into_iter().chain(warn_e).chain(warn_b));

    let tensor = if is_biaxial {
        AbsorptionTensor::biaxial(strip(budgeted_o), strip(budgeted_b), strip(budgeted_e))
    } else if is_uniaxial {
        AbsorptionTensor::from_parts(strip(budgeted_o), strip(budgeted_e), None, false)
    } else {
        AbsorptionTensor::isotropic(strip(budgeted_o))
    };

    Ok((tensor, warnings))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod treatment_tests;
