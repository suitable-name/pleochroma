//! Validate the species and band references used by the treatment executor.

use std::collections::BTreeSet;

use super::{ChromophoreData, HostData, TreatmentData, TreatmentEffectData};

impl HostData {
    pub(super) fn validate_treatments(&self) -> Result<(), String> {
        let selectable = self.selectable_elements();
        let physical_element = |element: &str| {
            selectable.iter().any(|id| id == element)
                && self.element_unit(element).is_some_and(|unit| {
                    let density = self.n_site_for_unit(&unit);
                    density.is_finite() && density > 0.0 && unit != "intensity"
                })
        };
        let fixed_species = |element: &str, species: &str| {
            self.valence_split.get(element).map_or_else(
                || {
                    self.fermi
                        .as_ref()
                        .and_then(|fermi| fermi.element(element))
                        .is_some_and(|inventory| inventory.species.iter().any(|id| id == species))
                },
                |inventory| inventory.contains_key(species),
            )
        };
        for treatment in &self.treatments {
            let at = format!("{}/treatment/{}", self.id, treatment.id);
            self.validate_treatment_prerequisites(treatment, &physical_element)
                .map_err(|why| format!("{at}: {why}"))?;
            for effect in &treatment.effects {
                self.validate_treatment_effect(effect, &physical_element, &fixed_species)
                    .map_err(|why| format!("{at}: {why}"))?;
            }
        }
        Ok(())
    }

    fn validate_treatment_prerequisites(
        &self,
        treatment: &TreatmentData,
        physical_element: &impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        if treatment.id.trim().is_empty()
            || (treatment.effects.is_empty() && treatment.fermi.is_none())
        {
            return Err(
                "needs a nonempty id and an executable effect or growth condition".to_owned(),
            );
        }
        if !treatment.requires.is_empty() && treatment.effects.is_empty() {
            return Err("fixed prerequisites need fixed effects".to_owned());
        }
        if !treatment.growth_requires.is_empty() && treatment.fermi.is_none() {
            return Err("growth prerequisites need growth conditions".to_owned());
        }
        let mut fixed = BTreeSet::new();
        for element in &treatment.requires {
            if !physical_element(element) || !fixed.insert(element) {
                return Err(format!("invalid fixed precursor element {element:?}"));
            }
        }
        let mut growth = BTreeSet::new();
        for element in &treatment.growth_requires {
            let known = self
                .fermi
                .as_ref()
                .and_then(|fermi| fermi.element(element))
                .is_some();
            if !physical_element(element) || !known || !growth.insert(element) {
                return Err(format!("invalid growth precursor element {element:?}"));
            }
        }
        Ok(())
    }

    fn validate_treatment_effect(
        &self,
        effect: &TreatmentEffectData,
        physical_element: &impl Fn(&str) -> bool,
        fixed_species: &impl Fn(&str, &str) -> bool,
    ) -> Result<(), String> {
        for (field, value) in [
            ("fraction", effect.fraction),
            ("max_intensity", effect.max_intensity),
            ("factor", effect.factor),
        ] {
            if let Some(value) = value
                && !(0.0..=1.0).contains(&value)
            {
                return Err(format!(
                    "{field} must be finite and between 0 and 1, got {value}"
                ));
            }
        }
        match effect.effect_type.as_str() {
            "valence_shift" => validate_shift(effect, physical_element, fixed_species),
            "create_centre" => {
                let centre = self.treatment_target(effect)?;
                if !centre.is_offered() {
                    return Err(format!(
                        "chromophore {:?} is not offered or has no usable band",
                        centre.id
                    ));
                }
                validate_creation(effect, centre, self, physical_element, fixed_species)
            }
            "remove_centre" => validate_removal(effect, self.treatment_target(effect)?),
            other => Err(format!("unknown effect {other:?}")),
        }
    }

    fn treatment_target(&self, effect: &TreatmentEffectData) -> Result<&ChromophoreData, String> {
        let id = effect
            .centre_id
            .as_deref()
            .ok_or_else(|| "missing centre_id".to_owned())?;
        self.chromophores
            .iter()
            .find(|row| row.id == id)
            .ok_or_else(|| format!("unknown chromophore {id:?}"))
    }
}

fn validate_shift(
    effect: &TreatmentEffectData,
    physical_element: &impl Fn(&str) -> bool,
    fixed_species: &impl Fn(&str, &str) -> bool,
) -> Result<(), String> {
    let (Some(element), Some(from), Some(to), Some(_)) =
        (&effect.element, &effect.from, &effect.to, effect.fraction)
    else {
        return Err("valence_shift needs element, from, to and fraction".to_owned());
    };
    if !physical_element(element)
        || !fixed_species(element, from)
        || !fixed_species(element, to)
        || from == to
    {
        return Err(format!(
            "invalid valence_shift species {from:?} -> {to:?} for {element:?}"
        ));
    }
    if effect.centre_id.is_some()
        || effect.precursor.is_some()
        || effect.max_intensity.is_some()
        || effect.factor.is_some()
        || !effect.bands_nm.is_empty()
    {
        return Err(
            "valence_shift cannot carry a centre, species precursor, or band effect".to_owned(),
        );
    }
    Ok(())
}

fn validate_creation(
    effect: &TreatmentEffectData,
    centre: &ChromophoreData,
    host: &HostData,
    physical_element: &impl Fn(&str) -> bool,
    fixed_species: &impl Fn(&str, &str) -> bool,
) -> Result<(), String> {
    if !super::carries_concentration(&centre.kind)
        || effect.element.is_some()
        || effect.to.is_some()
        || effect.factor.is_some()
        || !effect.bands_nm.is_empty()
    {
        return Err(format!("invalid creation effect for {:?}", centre.id));
    }
    let element = match (&effect.from, &effect.precursor) {
        (None, None) if effect.fraction.is_none() => return Ok(()),
        (Some(element), None) => element,
        (None, Some(source))
            if source.atoms_per_centre > 0 && fixed_species(&source.element, &source.species) =>
        {
            &source.element
        }
        _ => {
            return Err(format!(
                "invalid species precursor or stoichiometry for {:?}",
                centre.id
            ));
        }
    };
    let density = host.n_site_for_unit(&centre.conc_unit);
    if effect.max_intensity.is_some()
        || !physical_element(element)
        || !centre.elements.contains(element)
        || !density.is_finite()
        || density <= 0.0
        || centre.conc_unit == "intensity"
    {
        return Err(format!(
            "invalid precursor element or concentration unit for {:?}",
            centre.id
        ));
    }
    Ok(())
}

fn validate_removal(effect: &TreatmentEffectData, centre: &ChromophoreData) -> Result<(), String> {
    if effect.factor.is_none()
        || effect.element.is_some()
        || effect.from.is_some()
        || effect.to.is_some()
        || effect.fraction.is_some()
        || effect.precursor.is_some()
        || effect.max_intensity.is_some()
    {
        return Err(format!(
            "remove_centre needs a factor and band targets for {:?}",
            centre.id
        ));
    }
    for &wavelength in &effect.bands_nm {
        if !wavelength.is_finite()
            || wavelength <= 0.0
            || !centre
                .usable_bands()
                .any(|band| (band.centre_nm - wavelength).abs() < 1.0)
        {
            return Err(format!(
                "no usable band near {wavelength} nm in {:?}",
                centre.id
            ));
        }
    }
    Ok(())
}
