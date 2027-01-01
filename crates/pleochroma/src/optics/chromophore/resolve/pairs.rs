//! Species-specific intervalence pair populations on validated site bases.

use std::collections::BTreeMap;

use super::{
    super::{
        catalogue::{ChromophoreData, HostData, PAIRING_LINEAR_FIRST_PARTNER, species_element},
        recipe::ResolveWarning,
    },
    Treated,
};

struct Inventory<'a> {
    host: &'a HostData,
    amounts: &'a BTreeMap<String, f64>,
    treated: &'a Treated,
}

impl Inventory<'_> {
    fn sites(&self, element: &str, species: Option<&str>) -> f64 {
        let amount = self.amounts.get(element).copied().unwrap_or(0.0);
        let unit = self
            .host
            .element_unit(element)
            .map_or(0.0, |unit| self.host.n_site_for_unit(&unit));
        amount * unit * HostData::valence_fraction(&self.treated.split, element, species)
    }

    fn both_elements_are_present(&self, donor: &str, acceptor: &str) -> bool {
        [donor, acceptor].into_iter().all(|species| {
            self.amounts
                .get(species_element(species))
                .is_some_and(|&amount| amount > 0.0)
        })
    }

    /// The pair yield and available acceptor sites. An occupancy outside the calibrated range
    /// provides no supported contribution. Populations are in ions per cubic centimeter.
    fn trial(&self, pair: &ChromophoreData) -> Option<(f64, f64)> {
        let [donor, acceptor] = pair.partners.as_slice() else {
            return Some((0.0, 0.0));
        };
        let single_partner = pair.pairing.as_deref() == Some(PAIRING_LINEAR_FIRST_PARTNER);
        let mut a = self.sites(species_element(donor), Some(donor));
        let mut b = self.sites(species_element(acceptor), Some(acceptor));
        if a <= 0.0 || (!single_partner && b <= 0.0) {
            return Some((0.0, b));
        }
        let density = if let Some(calibration) = &pair.pair_calibration {
            let sites = self.host.cation_site_density_cm3
                * (calibration.sites_per_fu / self.host.sites_per_fu);
            if a + b > sites * calibration.max_occupancy {
                return None;
            }
            sites
        } else {
            self.host.cation_site_density_cm3
        };
        if let Some(compensator) = &pair.compensator
            && !self.treated.charge_balanced
        {
            let bound = self.sites(&compensator.element, None);
            if compensator.subtract_from == *donor {
                a = (a - bound).max(0.0);
            } else if compensator.subtract_from == *acceptor {
                b = (b - bound).max(0.0);
            }
        }
        let yield_sites = match pair.pairing.as_deref() {
            Some("clustered" | "clustered_min") => a.min(b),
            Some(PAIRING_LINEAR_FIRST_PARTNER) => a,
            Some("random" | "product") if density > 0.0 => {
                let predicted = pair.pair_z.unwrap_or(0.0) * (a / density) * b;
                if self.shares_acceptor(pair) {
                    predicted.min(a).min(b)
                } else {
                    predicted
                }
            }
            _ => 0.0,
        };
        Some((yield_sites, b))
    }

    fn shares_acceptor(&self, pair: &ChromophoreData) -> bool {
        pair.pairing.as_deref() != Some(PAIRING_LINEAR_FIRST_PARTNER)
            && (self
                .host
                .uncalibrated_pairs
                .iter()
                .any(|unknown| pair.partners.get(1) == Some(&unknown.partners[1]))
                || self.host.chromophores.iter().any(|other| {
                    other.pair_calibration.is_some()
                        && other.is_offered()
                        && other.partners.get(1) == pair.partners.get(1)
                }))
    }
}

pub(super) fn concentration(
    host: &HostData,
    pair: &ChromophoreData,
    amounts: &BTreeMap<String, f64>,
    treated: &Treated,
) -> f64 {
    let inventory = Inventory {
        host,
        amounts,
        treated,
    };
    let unit_density = host.n_site_for_unit(&pair.conc_unit);
    let Some((mut yield_sites, available)) = inventory.trial(pair) else {
        return 0.0;
    };
    if unit_density <= 0.0 || yield_sites <= 0.0 {
        return 0.0;
    }
    if inventory.shares_acceptor(pair) {
        let competitors = host.chromophores.iter().filter(|other| {
            other.kind == "ivct_pair"
                && other.is_offered()
                && other.pairing.as_deref() != Some(PAIRING_LINEAR_FIRST_PARTNER)
                && other.partners.get(1) == pair.partners.get(1)
        });
        let wanted = competitors
            .filter_map(|chromo| inventory.trial(chromo))
            .map(|(yield_sites, _)| yield_sites)
            .sum::<f64>();
        if wanted > available {
            // Reserve the shared acceptor inventory proportionally to each pair's predicted yield.
            yield_sites *= available / wanted;
        }
    }
    yield_sites / unit_density
}

pub(super) fn warnings(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    treated: &Treated,
) -> Vec<ResolveWarning> {
    let inventory = Inventory {
        host,
        amounts,
        treated,
    };
    let mut warnings = Vec::new();
    for unknown in &host.uncalibrated_pairs {
        let [donor, acceptor] = &unknown.partners;
        if inventory.both_elements_are_present(donor, acceptor)
            && !host.chromophores.iter().any(|pair| {
                pair.is_offered()
                    && pair.pair_calibration.is_some()
                    && pair.partners.as_slice() == unknown.partners.as_slice()
            })
        {
            warnings.push(ResolveWarning::PairUnavailable {
                donor: donor.clone(),
                acceptor: acceptor.clone(),
                reason: unknown.reason.clone(),
            });
        }
    }
    for pair in &host.chromophores {
        if let [donor, acceptor] = pair.partners.as_slice()
            && pair.pair_calibration.is_some()
            && pair.is_offered()
            && inventory.trial(pair).is_none()
        {
            warnings.push(ResolveWarning::PairUnavailable {
                donor: donor.clone(),
                acceptor: acceptor.clone(),
                reason: "site occupancy exceeds the calibrated range".into(),
            });
        }
    }
    warnings
}
