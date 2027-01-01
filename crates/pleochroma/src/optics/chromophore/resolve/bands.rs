//! Tagged bands of the active chromophores: collection per eigenmode, ordering and merging.

use std::collections::BTreeMap;

use super::{
    super::catalogue::HostData, MAX_PEAK_PER_MM, TaggedBand, Treated, effective_concentration,
    f32_of, pol_weight, removal_factor,
};
use crate::optics::absorption::AbsorptionBand;

/// Materialize tagged bands only where the forward band budget needs them.
pub(super) fn collect_bands(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    treated: &Treated,
    strength: f64,
) -> (Vec<TaggedBand>, Vec<TaggedBand>, Vec<TaggedBand>) {
    let (mut ordinary, mut extraordinary, mut beta) = (Vec::new(), Vec::new(), Vec::new());
    visit_bands(host, amounts, treated, strength, |axis, band, id| {
        let target = match axis {
            0 => &mut ordinary,
            1 => &mut extraordinary,
            _ => &mut beta,
        };
        target.push((band, id.to_owned()));
    });
    (ordinary, extraordinary, beta)
}

/// Visit each evaluated band with a borrowed ID, in axis order ordinary, extraordinary, beta.
pub(in crate::optics::chromophore) fn visit_bands(
    host: &HostData,
    amounts: &BTreeMap<String, f64>,
    treated: &Treated,
    strength: f64,
    mut record: impl FnMut(usize, AbsorptionBand, &str),
) {
    for chromo in host
        .chromophores
        .iter()
        .filter(|chromo| chromo.is_offered())
    {
        let c_eff = effective_concentration(host, chromo, amounts, treated);
        if !c_eff.is_finite() || c_eff <= 1e-12 {
            continue;
        }
        let removals = treated.removals.get(&chromo.id);
        for band in chromo.usable_bands() {
            let (Some(fwhm), Some(peak_coeff)) = (band.fwhm_cm1, band.peak_coeff) else {
                continue;
            };
            let absorption_cm =
                peak_coeff.mul_add(c_eff, band.quadratic_coeff.unwrap_or(0.0) * c_eff * c_eff);
            let factor = removal_factor(band, removals);
            let peak_per_mm = (absorption_cm * strength * factor / 10.0).min(MAX_PEAK_PER_MM);
            if !peak_per_mm.is_finite() || peak_per_mm <= 1e-12 {
                continue;
            }
            let weight = |key| pol_weight(band, &[key], 0.0);
            let weights = match host.optical.as_str() {
                "biaxial" => [weight("a"), weight("g"), weight("b")],
                "uniaxial" => [weight("o"), weight("e"), 0.0],
                _ => [pol_weight(band, &["o"], 1.0), 0.0, 0.0],
            };
            for (axis, weight) in weights.into_iter().enumerate() {
                if weight > 0.0 {
                    record(
                        axis,
                        AbsorptionBand::energy(
                            f32_of(band.centre_nm),
                            f32_of(fwhm),
                            f32_of(peak_per_mm * weight),
                        ),
                        &chromo.id,
                    );
                }
            }
        }
    }
}

pub(super) fn sorted(mut v: Vec<TaggedBand>) -> Vec<TaggedBand> {
    v.sort_by(cmp_tagged);
    v
}

pub(super) fn strip(v: Vec<TaggedBand>) -> Vec<AbsorptionBand> {
    v.into_iter().map(|(b, _)| b).collect()
}

/// Canonical band order: centre, then width, then chromophore id.
pub(super) fn cmp_tagged(a: &TaggedBand, b: &TaggedBand) -> std::cmp::Ordering {
    a.0.center_nm
        .total_cmp(&b.0.center_nm)
        .then(a.0.width_nm.total_cmp(&b.0.width_nm))
        .then_with(|| a.1.cmp(&b.1))
}

/// Merges bands whose centre (nm) and stored width agree within 0.1 and whose shapes match,
/// summing their peaks; the earlier band keeps its id. For an energy band the stored width is a
/// sigma in cm^-1, so the width tolerance is 0.1 cm^-1 there, not 0.1 nm.
pub(super) fn merge_bands(bands: Vec<TaggedBand>) -> Vec<TaggedBand> {
    let mut out: Vec<TaggedBand> = Vec::new();
    for (b, id) in bands {
        if let Some((existing, _)) = out.iter_mut().find(|(e, _)| {
            (e.center_nm - b.center_nm).abs() < 0.1
                && (e.width_nm - b.width_nm).abs() < 0.1
                && e.shape == b.shape
        }) {
            existing.peak += b.peak;
        } else {
            out.push((b, id));
        }
    }
    out
}
