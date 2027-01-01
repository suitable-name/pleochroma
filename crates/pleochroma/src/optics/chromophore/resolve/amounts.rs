//! Clamped recipe amounts, treatments and the effective concentration of a chromophore.

use std::collections::BTreeMap;

use super::{
    super::{
        catalogue::{ChromophoreData, HostData, TreatmentEffectData},
        fermi,
        recipe::{ColorRecipe, ResolveError, ResolveWarning, canonical_entries},
    },
    Removal,
};

/// The recipe amounts keyed by selectable id, each clamped to `[0, conc_max]` and then capped
/// together (`HostData::cap_summed_amounts`).
///
/// The bound is read under the split the recipe resolves with
/// (`HostData::element_conc_max_split`): the Fermi model's for a recipe with growth chemistry,
/// else the fixed split under the recipe's treatments. The cap scales the elements of a
/// multi-element chromophore down together where they exceed its `conc_max`. Unselectable ids
/// and clamped amounts are reported in `warnings`.
pub(in super::super) fn clamped_amounts(
    host: &HostData,
    recipe: &ColorRecipe,
    warnings: &mut Vec<ResolveWarning>,
) -> Result<BTreeMap<String, f64>, ResolveError> {
    let selectable = host.selectable_elements();
    let entries = canonical_entries(recipe.entries.clone())
        .ok_or_else(|| ResolveError::NonFinite("entry amount or total".to_owned()))?;
    let mut requested = BTreeMap::new();
    for entry in entries {
        if selectable.binary_search(&entry.id).is_err() {
            warnings.push(ResolveWarning::UnknownEntry { id: entry.id });
        } else {
            requested.insert(entry.id, entry.amount);
        }
    }
    let mut amounts = requested.clone();
    for amount in amounts.values_mut() {
        *amount = amount.max(0.0);
    }
    // A cap can deactivate a treatment by removing the last of a precursor.
    // Re-evaluate the active limits after any projection that changes the inventory.
    for _ in 0..=2 * amounts.len() {
        let split = bound_split(host, recipe, &amounts);
        let mut changed = false;
        for (id, amount) in &mut amounts {
            let maximum = host.element_conc_max_split(id, &split);
            changed |= *amount > maximum;
            *amount = amount.min(maximum);
        }
        changed |= !host.cap_summed_amounts(&mut amounts).is_empty();
        if !changed {
            break;
        }
    }
    for (id, amount) in requested {
        let used = amounts[&id];
        if used < amount {
            warnings.push(ResolveWarning::AmountClamped {
                id,
                requested: amount,
                used,
            });
        }
    }
    Ok(amounts)
}

/// Structural concentration bounds in the active treatment mode.
pub(in super::super) fn bound_split(
    host: &HostData,
    recipe: &ColorRecipe,
    amounts: &BTreeMap<String, f64>,
) -> fermi::Split {
    if recipe.fermi.is_some() && host.fermi.is_some() {
        // Growth inventory can populate any known species. Solve its charge state after capping.
        BTreeMap::new()
    } else if recipe.treatments.is_empty() {
        host.treated_split(&[], &|_| false)
    } else {
        apply_treatments(host, recipe, amounts, &mut Vec::new()).split
    }
}

/// Valence split and treatment effects of a recipe, from the host data.
pub(in super::super) struct Treated {
    /// Valence split after `valence_shift` effects.
    pub(in super::super) split: BTreeMap<String, BTreeMap<String, f64>>,
    /// Intensities of centres created by treatments, keyed by chromophore id.
    pub(in super::super) created: BTreeMap<String, f64>,
    /// `remove_centre` multipliers keyed by chromophore id.
    pub(in super::super) removals: BTreeMap<String, Vec<Removal>>,
    /// Whether the split comes from the Fermi model. Charge neutrality already accounts for the
    /// compensators there, so a pair's compensator is not subtracted again, and the split holds
    /// the real share of every species, so a chromophore's `growth_chemistry_scale` applies.
    pub(in super::super) charge_balanced: bool,
}

/// Applies the recipe's treatments in catalogue order; skips (with a warning) unknown ones and
/// those whose required elements are absent.
pub(in super::super) fn apply_treatments(
    host: &HostData,
    recipe: &ColorRecipe,
    amounts: &BTreeMap<String, f64>,
    warnings: &mut Vec<ResolveWarning>,
) -> Treated {
    let present = |id: &str| amounts.get(id).is_some_and(|&amount| amount > 0.0);
    if let (Some(input), Some(_)) = (&recipe.fermi, &host.fermi) {
        let active = active_growth_treatments(host, amounts, &recipe.treatments);
        for id in &recipe.treatments {
            if !active.contains(id) {
                skipped(
                    warnings,
                    id,
                    "growth conditions or a required precursor are absent",
                );
            }
        }
        return Treated {
            split: fermi::split_for(host, amounts, input, &active),
            created: BTreeMap::new(),
            removals: BTreeMap::new(),
            charge_balanced: true,
        };
    }

    let mut treated = Treated {
        split: host.treated_split(&[], &present),
        created: BTreeMap::new(),
        removals: BTreeMap::new(),
        charge_balanced: false,
    };
    for treatment in &host.treatments {
        if !recipe.treatments.contains(&treatment.id) {
            continue;
        }
        let mut changed = false;
        if treatment.allowed(false, present) {
            for effect in &treatment.effects {
                changed |= apply_fixed_effect(host, amounts, &mut treated, effect);
            }
        }
        if !changed {
            // The reason names the absent required element when that is why.
            let reason = treatment
                .requires
                .iter()
                .find(|id| !present(id))
                .map_or_else(
                    || "no eligible precursor or active absorption centre".to_owned(),
                    |missing| format!("required element {missing} is absent"),
                );
            skipped(warnings, &treatment.id, &reason);
        }
    }
    for id in &recipe.treatments {
        if !host.treatments.iter().any(|t| &t.id == id) {
            skipped(warnings, id, "unknown treatment for this host");
        }
    }
    treated
}

pub(in super::super) fn active_growth_treatments(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    treatments: &[String],
) -> Vec<String> {
    host.treatments
        .iter()
        .filter(|t| {
            treatments.contains(&t.id)
                && t.allowed(true, |id| {
                    amounts.get(id).is_some_and(|&amount| amount > 0.0)
                })
        })
        .map(|t| t.id.clone())
        .collect()
}

fn skipped(warnings: &mut Vec<ResolveWarning>, id: &str, reason: &str) {
    warnings.push(ResolveWarning::TreatmentSkipped {
        id: id.to_owned(),
        reason: reason.to_owned(),
    });
}

fn apply_fixed_effect(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    treated: &mut Treated,
    effect: &TreatmentEffectData,
) -> bool {
    if effect.effect_type == "valence_shift" {
        let (Some(element), Some(from), Some(to), Some(fraction)) =
            (&effect.element, &effect.from, &effect.to, effect.fraction)
        else {
            return false;
        };
        if !amounts.get(element).is_some_and(|&amount| amount > 0.0) {
            return false;
        }
        let species = treated.split.entry(element.clone()).or_default();
        let moved = species.get(from).copied().unwrap_or(0.0) * fraction;
        if moved > 0.0 {
            *species.entry(from.clone()).or_insert(0.0) -= moved;
            *species.entry(to.clone()).or_insert(0.0) += moved;
        }
        return moved > 0.0;
    }
    let Some(id) = &effect.centre_id else {
        return false;
    };
    let Some(chromo) = host.chromophores.iter().find(|c| &c.id == id) else {
        return false;
    };
    match effect.effect_type.as_str() {
        "create_centre" => {
            let value = created_intensity(host, amounts, effect, chromo, treated);
            if value > 0.0 {
                treated.created.insert(id.clone(), value);
            }
            value > 0.0
        }
        "remove_centre" => {
            if effective_concentration(host, chromo, amounts, treated) <= 0.0 {
                return false;
            }
            let Some(factor) = effect.factor else {
                return false;
            };
            if factor == 0.0 && effect.bands_nm.is_empty() {
                treated.created.remove(id);
            }
            treated
                .removals
                .entry(id.clone())
                .or_default()
                .push((effect.bands_nm.clone(), factor.clamp(0.0, 1.0)));
            true
        }
        _ => false,
    }
}

/// Convert the available precursor inventory into calibrated per-centre units.
/// Specific species are consumed by the stoichiometric number of atoms used.
fn created_intensity(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    effect: &TreatmentEffectData,
    chromo: &ChromophoreData,
    treated: &mut Treated,
) -> f64 {
    let fraction = effect.fraction.unwrap_or(1.0);
    let maximum = chromo.conc_max.unwrap_or(f64::INFINITY);
    let n_centre = host.n_site_for_unit(&chromo.conc_unit);
    if let Some(precursor) = &effect.precursor {
        let amount = amounts.get(&precursor.element).copied().unwrap_or(0.0);
        let unit_density = host
            .element_unit(&precursor.element)
            .map_or(0.0, |unit| host.n_site_for_unit(&unit));
        let atoms = amount * unit_density;
        let sites = f64::from(precursor.atoms_per_centre) * n_centre;
        let Some(share) = treated
            .split
            .get_mut(&precursor.element)
            .and_then(|species| species.get_mut(&precursor.species))
        else {
            return 0.0;
        };
        if atoms <= 0.0 || sites <= 0.0 {
            return 0.0;
        }
        let centres = (atoms * *share * fraction / sites).min(maximum);
        *share = (*share - centres * sites / atoms).max(0.0);
        return centres;
    }
    let Some(element) = &effect.from else {
        return effect.max_intensity.unwrap_or(1.0) * chromo.conc_max.unwrap_or(1.0);
    };
    let amount = amounts.get(element).copied().unwrap_or(0.0);
    let unit_density = host
        .element_unit(element)
        .map_or(0.0, |unit| host.n_site_for_unit(&unit));
    if n_centre > 0.0 {
        (fraction * amount * unit_density / n_centre).min(maximum)
    } else {
        0.0
    }
}

/// Effective concentration of one chromophore in its own `conc_unit`.
pub(in super::super) fn effective_concentration(
    host: &HostData,
    chromo: &ChromophoreData,
    amounts: &BTreeMap<String, f64>,
    treated: &Treated,
) -> f64 {
    let (split, created) = (&treated.split, &treated.created);
    let n_own = host.n_site_for_unit(&chromo.conc_unit);
    // Sites per cm^3 of element `el` in species `species` (None: all of it).
    let n_species = |el: &str, species: Option<&str>| -> f64 {
        let amount = amounts.get(el).copied().unwrap_or(0.0);
        let Some(unit) = host.element_unit(el) else {
            return 0.0;
        };
        amount * host.n_site_for_unit(&unit) * HostData::valence_fraction(split, el, species)
    };

    match chromo.kind.as_str() {
        "intrinsic" => 1.0,
        "end_member" => chromo
            .end_member
            .as_ref()
            .and_then(|id| amounts.get(id))
            .copied()
            .unwrap_or(0.0),
        "ivct_pair" => super::pairs::concentration(host, chromo, amounts, treated),
        _ => {
            if let Some(&c) = created.get(&chromo.id) {
                return c;
            }
            if host.is_treatment_created(&chromo.id)
                || chromo.conc_unit == "intensity"
                || n_own <= 0.0
            {
                return 0.0; // only exists once a treatment creates it
            }
            let total: f64 = chromo
                .elements
                .iter()
                .map(|el| n_species(el, chromo.valence.as_deref()))
                .sum();
            // Bands fitted for another share of the element than the stones of the fit hold
            // carry the factor between the two; it applies where the split is the real one.
            let scale = if treated.charge_balanced {
                chromo.growth_chemistry_scale.unwrap_or(1.0)
            } else {
                1.0
            };
            scale * total / n_own
        }
    }
}
