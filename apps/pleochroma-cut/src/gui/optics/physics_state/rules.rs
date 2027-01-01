use super::{absorbers, drivers};
use pleochroma::optics::chromophore::{
    ChromophoreCatalogue, ChromophoreData, ColorRecipe, HostData, TreatmentData,
    fermi::{self, Atmosphere},
};
use std::{collections::BTreeSet, fmt::Write as _};

/// The elements the add list offers: for a host with a Fermi model, all of them with growth
/// chemistry and only the elements of the fixed valence split without it. A missing recipe
/// counts as one with growth chemistry (a new recipe of such a host starts with it).
pub(super) fn offered_elements(
    catalogue: &ChromophoreCatalogue,
    host_id: &str,
    recipe: Option<&ColorRecipe>,
) -> Vec<String> {
    let has_fermi = catalogue.host(host_id).is_some_and(|h| h.fermi.is_some());
    if has_fermi && recipe.is_some_and(|r| r.fermi.is_none()) {
        catalogue.fixed_split_elements(host_id)
    } else {
        catalogue.selectable_elements(host_id)
    }
}

/// Treatment choices from the same constrained recipe and mode as optical resolution.
pub(super) fn valid_treatments<'a>(
    catalogue: &'a ChromophoreCatalogue,
    recipe: &ColorRecipe,
) -> Vec<&'a TreatmentData> {
    catalogue
        .selectable_recipe_treatments(recipe)
        .unwrap_or_default()
}

/// The word of an atmosphere in the UI.
#[must_use]
pub const fn atmosphere_label(atmosphere: Atmosphere) -> &'static str {
    match atmosphere {
        Atmosphere::Reducing => "Reducing",
        Atmosphere::Neutral => "Neutral",
        Atmosphere::Oxidizing => "Oxidizing",
        Atmosphere::StronglyOxidizing => "Strongly Oxidizing",
    }
}

/// The gas of an atmosphere: hydrogen, argon, air, oxygen.
const fn atmosphere_gas(atmosphere: Atmosphere) -> &'static str {
    match atmosphere {
        Atmosphere::Reducing => "H2",
        Atmosphere::Neutral => "Ar",
        Atmosphere::Oxidizing => "air",
        Atmosphere::StronglyOxidizing => "O2",
    }
}

/// Kelvin to degrees Celsius.
pub(super) const fn celsius(kelvin: f64) -> f64 {
    kelvin - 273.15
}

/// The hint of a treatment that sets growth-chemistry conditions: "Re-sets the charge states at
/// 1750 °C in O2."
pub(super) fn treatment_hint(t: &TreatmentData) -> Option<String> {
    let c = t.fermi?;
    Some(format!(
        "Re-sets the charge states at {:.0} \u{b0}C in {}.",
        celsius(c.temperature_k),
        atmosphere_gas(c.atmosphere)
    ))
}

/// The largest common total that keeps all positive shares within their own ppma limits.
pub(super) fn total_max_ppma(host: &HostData, recipe: &ColorRecipe) -> f64 {
    let Some(model) = &host.fermi else {
        return 0.0;
    };
    let positive: Vec<_> = recipe
        .entries
        .iter()
        .filter(|entry| entry.amount > 0.0)
        .collect();
    let total: f64 = positive
        .iter()
        .map(|entry| entry.amount / super::share_unit_size(host, &entry.id, true))
        .sum();
    let split = fermi::Split::new();
    let individual = positive
        .iter()
        .map(|entry| {
            let size = super::share_unit_size(host, &entry.id, true);
            let optical = host.element_conc_max_split(&entry.id, &split);
            let inventory = model
                .element(&entry.id)
                .map_or(0.0, |element| element.max_ppma * size);
            optical.min(inventory) / entry.amount
        })
        .reduce(f64::min)
        .unwrap_or(0.0);
    let common = host
        .summed_caps()
        .into_iter()
        .filter_map(|(center, basis)| {
            let amount: f64 = positive
                .iter()
                .filter(|entry| center.elements.contains(&entry.id))
                .filter_map(|entry| {
                    host.element_unit(&entry.id)
                        .map(|unit| entry.amount * host.n_site_for_unit(&unit) / basis)
                })
                .sum();
            (amount > 0.0).then(|| center.conc_max.unwrap_or_default() / amount)
        })
        .fold(individual, f64::min);
    total * common
}

/// Why `id` cannot be added to the recipe right now (`None`: it can). Derived only from the
/// catalogue and the recipe: a missing usable range (under the recipe's split: the Fermi model's
/// for a recipe with growth chemistry, else the host's under its treatments), a full
/// end-member budget, partner elements that already fill a range they share with `id`, a
/// chromophore whose `requires` / `excludes` name another chromophore of the host by id, or a
/// centre only a treatment creates. An element of the growth-chemistry model needs no color of
/// its own.
#[must_use]
pub fn impossible_reason(host: &HostData, recipe: &ColorRecipe, id: &str) -> Option<String> {
    impossible_reason_in(host, recipe, id, &fermi::recipe_split(host, recipe))
}

/// [`impossible_reason`] with the recipe's split already worked out (one neutrality solve serves
/// every item of the add list).
pub(super) fn impossible_reason_in(
    host: &HostData,
    recipe: &ColorRecipe,
    id: &str,
    split: &fermi::Split,
) -> Option<String> {
    let chromos: Vec<&ChromophoreData> = host
        .chromophores
        .iter()
        .filter(|c| c.is_offered() && drivers(c).iter().any(|d| d == id))
        .collect();
    let moves_the_fermi_level = recipe.fermi.is_some()
        && host.fermi.as_ref().is_some_and(|f| f.element(id).is_some());
    if (chromos.is_empty() && !moves_the_fermi_level)
        || host.element_conc_max_split(id, split) <= 0.0
    {
        return Some("no usable concentration range in the data".to_string());
    }
    let present: BTreeSet<&str> = recipe
        .entries
        .iter()
        .filter(|e| e.amount > 0.0)
        .map(|e| e.id.as_str())
        .collect();
    if host.end_members.iter().any(|m| m.id == id) {
        let sum: f64 = host
            .end_members
            .iter()
            .filter(|m| !m.colorless)
            .map(|m| recipe.amount(&m.id))
            .sum();
        if sum >= 1.0 - 1e-9 {
            return Some("end-member fractions already add up to 100 %".to_string());
        }
    }
    if host
        .summed_room(id, &|x| recipe.amount(x))
        .is_some_and(|room| room <= 0.0)
    {
        return Some("its partner elements already fill the shared range".to_string());
    }
    let chromophore_present = |other: &ChromophoreData| -> bool {
        absorbers(other)
            .iter()
            .any(|d| present.contains(d.as_str()))
    };
    let mut first_reason: Option<String> = None;
    for c in &chromos {
        // A chromophore with no block makes the item possible (`?` returns `None`).
        let reason = chromophore_block(host, recipe, c, &chromophore_present)?;
        first_reason.get_or_insert(reason);
    }
    first_reason
}

fn chromophore_block(
    host: &HostData,
    recipe: &ColorRecipe,
    c: &ChromophoreData,
    present: &dyn Fn(&ChromophoreData) -> bool,
) -> Option<String> {
    for req in &c.requires {
        if let Some(other) = host.chromophores.iter().find(|o| &o.id == req)
            && !present(other)
        {
            return Some(format!("needs {} first", other.id));
        }
    }
    for exc in &c.excludes {
        if let Some(other) = host.chromophores.iter().find(|o| &o.id == exc)
            && present(other)
        {
            return Some(format!("excluded by {}", other.id));
        }
    }
    if host.is_treatment_created(&c.id) {
        let creators: Vec<_> = host
            .treatments
            .iter()
            .filter(|t| {
                t.effects.iter().any(|e| {
                    e.effect_type == "create_centre" && e.centre_id.as_deref() == Some(&c.id)
                })
            })
            .collect();
        if !creators.iter().any(|t| recipe.treatments.contains(&t.id)) {
            let name = creators.first().map_or("a treatment", |t| t.name.as_str());
            return Some(format!("only exists after treatment: {name}"));
        }
    }
    None
}

/// Confidence ranking, worst first. The growth-chemistry tiers sit where their meaning puts
/// them: a grower's description is an estimate, a derived or transferred value is secondary.
pub(super) fn confidence_rank(confidence: &str) -> u8 {
    match confidence {
        "unknown" => 0,
        "estimate" | "described" => 1,
        "secondary" | "derived" | "transferred" => 2,
        "measured" => 3,
        _ => 4,
    }
}

/// The tier word shown on a chromophore row for the growth-chemistry tiers of the data
/// (`measured`, `derived`, `transferred`, `described`); `None` for every older confidence value.
#[must_use]
pub fn tier_label(confidence: &str) -> Option<&'static str> {
    match confidence {
        "measured" => Some("Measured"),
        "derived" | "transferred" => Some("Estimated"),
        "described" => Some("From a grower's description"),
        _ => None,
    }
}

/// Whether the data behind a confidence value are an estimate (the amber note on a row).
pub(super) fn is_estimated_confidence(confidence: &str) -> bool {
    matches!(
        confidence,
        "estimate" | "unknown" | "derived" | "transferred" | "described"
    )
}

/// Per-item data confidence: the worst confidence of the offered chromophores/bands that
/// `id` drives, plus the Sources popover text. An element without a color of its own names the
/// source of its charge states.
#[must_use]
pub fn item_sources(host: &HostData, id: &str) -> (String, String) {
    let mut worst = "verified".to_string();
    let mut text = String::new();
    for c in &host.chromophores {
        if !c.is_offered() || !drivers(c).iter().any(|d| d == id) {
            continue;
        }
        let mut conf = c.confidence.clone();
        for b in c.usable_bands() {
            if let Some(bc) = &b.confidence
                && confidence_rank(bc) < confidence_rank(&conf)
            {
                conf.clone_from(bc);
            }
        }
        if confidence_rank(&conf) < confidence_rank(&worst) {
            worst.clone_from(&conf);
        }
        let _ = writeln!(text, "{} - confidence: {conf}", c.id);
        let mut seen = BTreeSet::new();
        for b in c.usable_bands() {
            if let Some(src) = &b.source
                && seen.insert(src.clone())
                && seen.len() <= 6
            {
                let _ = writeln!(text, "  \u{2022} {src}");
            }
        }
        if seen.len() > 6 {
            let _ = writeln!(text, "  ... and {} more sources", seen.len() - 6);
        }
        let skipped = c.bands.len() - c.usable_bands().count();
        if skipped > 0 {
            let bands = if skipped == 1 { "band" } else { "bands" };
            let _ = writeln!(
                text,
                "  {skipped} {bands} skipped (suspect or no coefficient)"
            );
        }
    }
    if text.is_empty()
        && let Some(element) = host.fermi.as_ref().and_then(|f| f.element(id))
    {
        let mut tiers: Vec<&str> = Vec::new();
        for tier in &element.level_tiers {
            if !tiers.contains(&tier.as_str()) {
                tiers.push(tier);
            }
        }
        let _ = writeln!(text, "{id} - charge states: {}", tiers.join(", "));
        if !element.level_source.is_empty() {
            let _ = writeln!(text, "  \u{2022} {}", element.level_source);
        }
    }
    if text.is_empty() {
        text.push_str("No sources recorded.");
    }
    (worst, text.trim_end().to_string())
}

/// The data-confidence banner of a host: `Some` text only when some offered coefficient is not
/// `verified`/`measured`.
#[must_use]
pub fn host_banner(host: &HostData) -> Option<String> {
    let offered: Vec<&ChromophoreData> = host
        .chromophores
        .iter()
        .filter(|c| c.is_offered())
        .collect();
    let weak = offered
        .iter()
        .filter(|c| !matches!(c.confidence.as_str(), "verified" | "measured"))
        .count();
    if weak == 0 {
        return None;
    }
    let estimates = offered
        .iter()
        .filter(|c| is_estimated_confidence(&c.confidence))
        .count();
    let noun = if offered.len() == 1 {
        "chromophore"
    } else {
        "chromophores"
    };
    let verb = if weak == 1 { "is" } else { "are" };
    let subject = format!("{weak} of {} {noun} {verb} secondary-source", offered.len());
    let detail = if estimates > 0 {
        format!("{subject} or estimated ({estimates} estimated)")
    } else {
        subject
    };
    // The warning icon is drawn by the banner itself (`chromophore_picker.slint`): the UI
    // font has no glyph for the warning sign.
    Some(format!(
        "Strengths uncalibrated \u{2014} approximate. {detail}."
    ))
}
