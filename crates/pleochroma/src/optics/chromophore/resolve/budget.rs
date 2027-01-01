//! The GPU band budget: energy-Gaussian pair merging and dropping down to 8 bands per mode.

use super::{super::recipe::ResolveWarning, TaggedBand, bands::cmp_tagged, f32_of};
use crate::{
    color::{
        body_color::{Illuminant, body_color, delta_e_2000},
        cie1931::cie_1931_cmf,
    },
    optics::absorption::AbsorptionBand,
};

/// Maximum bands per eigenmode (the GPU material layout).
const MAX_BANDS: usize = 8;

/// `(nu0, sigma, peak)` of an energy-domain band in cm^-1.
pub(in super::super) fn energy_params(b: &AbsorptionBand) -> (f64, f64, f64) {
    (
        1e7 / f64::from(b.center_nm),
        f64::from(b.width_nm),
        f64::from(b.peak),
    )
}

/// The single energy Gaussian that replaces `a` and `b`: area preserving, centred on the
/// area-weighted mean energy, with the variance of the pair (moment matching).
pub(in super::super) fn merged_pair(a: &AbsorptionBand, b: &AbsorptionBand) -> AbsorptionBand {
    let (na, sa, pa) = energy_params(a);
    let (nb, sb, pb) = energy_params(b);
    let (area_a, area_b) = (pa * sa, pb * sb);
    let area = area_a + area_b;
    let moment_a = area_a * na;
    let moment_b = area_b * nb;
    let nu = (moment_a + moment_b) / area;
    let spread_first = sa * sa;
    let spread_second = sb * sb;
    let offset_first = (na - nu).powi(2);
    let offset_second = (nb - nu).powi(2);
    let var_a = area_a * (spread_first + offset_first);
    let var_b = area_b * (spread_second + offset_second);
    let var = (var_a + var_b) / area;
    let sigma = var.sqrt();
    AbsorptionBand {
        center_nm: f32_of(1e7 / nu),
        width_nm: f32_of(sigma),
        peak: f32_of(area / sigma),
        shape: a.shape,
    }
}

/// color-weighted squared error (absorbance units over the reference path, weighted by
/// `xbar + ybar + zbar`) of replacing `a` and `b` by `m`, on a 5 nm grid over 380-780 nm.
fn merge_cost(a: &AbsorptionBand, b: &AbsorptionBand, m: &AbsorptionBand, path_mm: f64) -> f64 {
    (0..=80)
        .map(|index| {
            let offset = 5.0 * f64::from(index);
            let lambda = 380.0 + offset;
            let cmf = cie_1931_cmf(f32_of(lambda));
            let weight = f64::from(cmf[0] + cmf[1] + cmf[2]);
            let diff = f64::from(
                a.evaluate(f32_of(lambda)) + b.evaluate(f32_of(lambda))
                    - m.evaluate(f32_of(lambda)),
            ) * path_mm;
            weight * diff * diff
        })
        .sum()
}

/// Reduces a mode to <= 8 bands. First the two bands whose replacement by one energy Gaussian
/// (moment matching, see [`merged_pair`]) costs the least color error are merged, repeatedly;
/// bands that are not both energy Gaussians are never merged. Whatever still exceeds the budget
/// is dropped (weakest CMF-weighted absorbance first, ties by id). The warnings carry the
/// CIEDE2000 change of the whole step at the reference path under D65.
pub(super) fn budget_bands(
    mut bands: Vec<TaggedBand>,
    mode_name: &str,
    ref_path_mm: f64,
) -> (Vec<TaggedBand>, Vec<ResolveWarning>) {
    if bands.len() <= MAX_BANDS {
        return (bands, Vec::new());
    }
    let eval = |set: &[TaggedBand], lambda: f64| -> f64 {
        f64::from(
            set.iter()
                .map(|(b, _)| b.evaluate(f32_of(lambda)))
                .sum::<f32>(),
        )
    };
    let original = bands.clone();
    let col_pre = body_color(|l| eval(&original, l), ref_path_mm, Illuminant::D65);

    let mut warnings = Vec::new();
    let mut merged_count = 0usize;
    while bands.len() > MAX_BANDS {
        let mut best: Option<(usize, usize, AbsorptionBand, f64)> = None;
        for i in 0..bands.len() {
            for j in (i + 1)..bands.len() {
                let (a, b) = (&bands[i].0, &bands[j].0);
                if a.shape != b.shape
                    || a.shape != crate::optics::absorption::BandShape::GaussianEnergy
                {
                    continue;
                }
                let m = merged_pair(a, b);
                if !(m.peak.is_finite() && m.width_nm.is_finite() && m.width_nm > 0.0) {
                    continue;
                }
                let cost = merge_cost(a, b, &m, ref_path_mm);
                if best.as_ref().is_none_or(|(_, _, _, c)| cost < *c) {
                    best = Some((i, j, m, cost));
                }
            }
        }
        let Some((i, j, m, _)) = best else { break };
        let id = if bands[i].0.peak >= bands[j].0.peak {
            bands[i].1.clone()
        } else {
            bands[j].1.clone()
        };
        bands.remove(j);
        bands[i] = (m, id);
        merged_count += 1;
    }
    if merged_count > 0 {
        bands.sort_by(cmp_tagged);
        let col_mid = body_color(|l| eval(&bands, l), ref_path_mm, Illuminant::D65);
        warnings.push(ResolveWarning::BandsMerged {
            mode: mode_name.to_string(),
            count: merged_count,
            delta_e: delta_e_2000(col_pre.lab, col_mid.lab),
        });
    }

    if bands.len() > MAX_BANDS {
        let before = bands.clone();
        let col_before = body_color(|l| eval(&before, l), ref_path_mm, Illuminant::D65);
        let score = |b: &AbsorptionBand| {
            let cmf = cie_1931_cmf(b.center_nm);
            b.peak * b.width_nm * (cmf[0] + cmf[1] + cmf[2])
        };
        bands.sort_by(|a, b| {
            score(&b.0)
                .total_cmp(&score(&a.0))
                .then_with(|| a.1.cmp(&b.1))
        });
        let dropped_count = bands.len() - MAX_BANDS;
        bands.truncate(MAX_BANDS);
        bands.sort_by(cmp_tagged);
        let col_post = body_color(|l| eval(&bands, l), ref_path_mm, Illuminant::D65);
        warnings.push(ResolveWarning::BandsDropped {
            mode: mode_name.to_string(),
            count: dropped_count,
            delta_e: delta_e_2000(col_before.lab, col_post.lab),
        });
    }
    (bands, warnings)
}
