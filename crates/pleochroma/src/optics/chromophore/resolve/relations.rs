//! `requires` / `excludes` relation warnings of a resolved recipe.

use std::collections::BTreeMap;

use super::{
    super::{
        catalogue::{ChromophoreData, HostData},
        recipe::ResolveWarning,
    },
    Treated, effective_concentration,
};

/// The chromophore of `host` that a catalogue `requires` / `excludes` entry names, if any.
///
/// Only an exact id names a chromophore. Other entries (`"oxidising melt"`, an element symbol,
/// a qualified note such as `"Fe2+ (almandine) when x_Alm > 0.10"`) are documentation only:
/// a prefix match would bind them to a chromophore they merely mention.
pub(super) fn named_chromophore<'a>(host: &'a HostData, text: &str) -> Option<&'a ChromophoreData> {
    host.chromophores.iter().find(|c| c.id == text)
}

/// Reports `requires` / `excludes` relations that the recipe violates: an active chromophore
/// whose excluded partner is also active, or whose required partner is absent. Advisory only
/// (the bands are untouched), because the relations are free text in the data.
///
/// A mutual exclusion is reported once, from the smaller id. A one-sided exclusion is reported
/// from the side that lists it, whatever the ids sort like.
///
/// A chromophore whose bands a treatment removes entirely (`remove_centre` with no band filter
/// and factor 0) is not active, so a centre annealed away triggers no exclusion.
pub(super) fn relation_warnings(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    treated: &Treated,
) -> Vec<ResolveWarning> {
    let fully_removed = |c: &ChromophoreData| {
        treated.removals.get(&c.id).is_some_and(|rs| {
            rs.iter()
                .any(|(bands, factor)| bands.is_empty() && *factor <= 0.0)
        })
    };
    let active = |c: &ChromophoreData| {
        c.is_offered() && !fully_removed(c) && {
            let c_eff = effective_concentration(host, c, amounts, treated);
            c_eff.is_finite() && c_eff > 1e-12
        }
    };
    let lists_back = |other: &ChromophoreData, me: &ChromophoreData| {
        other
            .excludes
            .iter()
            .any(|t| named_chromophore(host, t).is_some_and(|c| c.id == me.id))
    };
    let mut out = Vec::new();
    for chromo in host.chromophores.iter().filter(|c| active(c)) {
        for text in &chromo.excludes {
            if let Some(other) = named_chromophore(host, text)
                && other.id != chromo.id
                && active(other)
                && (other.id > chromo.id || !lists_back(other, chromo))
            {
                out.push(ResolveWarning::Relation {
                    id: chromo.id.clone(),
                    relation: "excludes",
                    other: other.id.clone(),
                });
            }
        }
        for text in &chromo.requires {
            if let Some(other) = named_chromophore(host, text)
                && other.id != chromo.id
                && !active(other)
            {
                out.push(ResolveWarning::Relation {
                    id: chromo.id.clone(),
                    relation: "requires",
                    other: other.id.clone(),
                });
            }
        }
    }
    out
}
