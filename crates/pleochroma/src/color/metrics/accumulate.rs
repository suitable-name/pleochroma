//! The per-pose accumulators of the grid pass and the step that turns them into one pose's
//! [`GemOpticalMetrics`].
//!
//! Split out of `evaluate` (which owns the grid loop that fills [`MetricsAccumulators`]) so
//! each file stays within the house size limit.

use super::{
    aset::{AsetAccumulator, AsetZoneWeights},
    classify::RayClassification,
    doubling::{DoublingSums, WeightedCounts},
    evaluate::{MetricsWanted, placeholder_metrics},
    scintillation::{
        combine_scintillation_pct, spatial_scintillation_pct, temporal_scintillation_pct,
    },
    types::GemOpticalMetrics,
};

/// Converts the energy-weighted mean F/C exit separation, in degrees (typically 0.4 to 10,
/// depending on material, cut and angle), into the display range of `fire_index`.
///
/// This is a display scale, not a fit: values are comparable only between stones measured by
/// the same build. The emerald-cut ordering it was chosen against is documented on
/// `evaluate_gem_optical_metrics`.
const FIRE_DEGREES_TO_DISPLAY_SCALE: f32 = 275.0;

/// Accumulators of the grid pass in `evaluate_pose`, bundled in one struct to keep the pass
/// functions under clippy's line-count limit. The rationale of each field is on the field.
#[derive(Default)]
pub(super) struct MetricsAccumulators {
    pub(super) total_rays: u32,
    pub(super) windowed_rays: u32,
    pub(super) extinct_rays: u32,
    pub(super) returned_rays: u32,
    /// ENERGY-WEIGHTED sum of per-ray F-line/C-line exit angular separations (degrees),
    /// over rays that exit upward through the crown at the d-line, pass the same
    /// illumination test as brilliance, and whose F-line/C-line companion traces also
    /// both exit upward. Each contribution is weighted by that ray's own Fresnel
    /// entry*exit transmittance, and the sum is normalized by TOTAL incident rays
    /// (`n_total`) rather than the count of qualifying rays -- so a stone that returns
    /// little light cannot score highly on a small, wide-angle survivor population.
    pub(super) fire_energy_weighted_sum_deg: f32,
    /// Diagnostic-only accumulators for the `DIAG_FIRE_DEBUG` eprintln block, gated
    /// behind `diag_fire_debug` in the hot loop so a normal run pays no extra cost.
    pub(super) dbg_fire_qualifying: u32,
    pub(super) dbg_fire_angle_sum_unweighted: f32,
    pub(super) dbg_fire_transmittance_sum: f32,
    /// Scintillation accumulators: per-grid-cell fraction of aperture samples that
    /// returned illuminated brilliance, aggregated into a coefficient of variation
    /// across the 18x18 grid at the end.
    pub(super) cell_fraction_sum: f32,
    pub(super) cell_fraction_sum_sq: f32,
    pub(super) cell_count: u32,
    /// Scintillation TEMPORAL accumulator: per visited cell, the variance
    /// (max 0.24 at this sample count -- see `cell_returned_at_pose`) of that
    /// cell's returned weight across `SCINT_ROCK_SAMPLES`, summed and
    /// averaged by `cell_count` after the loop. A cell returning light identically at
    /// every rock sample contributes 0; one that flips contributes up to 0.24. Stays 0 on the
    /// Fire-less fast path, which skips the temporal sub-poses.
    pub(super) temporal_variance_sum: f32,
    /// The mode-weighted windowed / extinct / returned shares of an anisotropic stone
    /// ([`super::doubling`]); `None` for an isotropic one, whose integer counters above are
    /// the shares (the integer fast path, bit for bit as before). The Fire sum and the cell
    /// fractions take the mode weights directly.
    pub(super) weighted: Option<WeightedCounts>,
    /// The sums behind the Doubling figure; all zero for an isotropic stone.
    pub(super) doubling: DoublingSums,
    /// The ASET-style zone sums and the per-spot Blue shares behind Contrast; filled from the
    /// d-line classification of every ray, by [`Self::fold_aset`].
    pub(super) aset: AsetAccumulator,
}

impl MetricsAccumulators {
    /// Folds one classified ray of grid spot `spot` (`ix * 18 + iz`) into the zone sums,
    /// weighted by `mode_weight` (`1.0` for an isotropic ray, one half per eigenmode).
    ///
    /// A returned ray and a head-shadowed upward exit count in the zones their exit direction
    /// falls in; a windowed ray is Leak; a ray without an upward exit is Lost. A ray blocked
    /// at entry or non-finite counts as a hit of the spot but in no zone.
    pub(super) fn fold_aset(&mut self, spot: usize, class: &RayClassification, mode_weight: f32) {
        let weights = match class {
            RayClassification::Invalid | RayClassification::EntryBlocked => {
                AsetZoneWeights::default()
            }
            RayClassification::Windowed => AsetZoneWeights::LEAK,
            RayClassification::Extinct { exit_dir: None } => AsetZoneWeights::LOST,
            RayClassification::Extinct {
                exit_dir: Some(exit_dir),
            } => AsetZoneWeights::from_exit(*exit_dir),
            RayClassification::Returned(ray) => AsetZoneWeights::from_exit(ray.exit_dir),
        };
        self.aset.add(spot, weights, mode_weight);
    }
}

/// Prints the `DIAG_FIRE_DEBUG` Fire diagnostic line. Pure formatting over
/// already-computed values, extracted to keep the `eprintln!`'s argument list out of
/// the main function's line count.
fn log_fire_diagnostics(
    material_name: &str,
    n_total: f32,
    fire_index: f32,
    acc: &MetricsAccumulators,
) {
    let mean_angle_unweighted = if acc.dbg_fire_qualifying > 0 {
        acc.dbg_fire_angle_sum_unweighted / acc.dbg_fire_qualifying as f32
    } else {
        0.0
    };
    let mean_transmittance = if acc.dbg_fire_qualifying > 0 {
        acc.dbg_fire_transmittance_sum / acc.dbg_fire_qualifying as f32
    } else {
        0.0
    };
    eprintln!(
        "DIAG material={material_name} n_total={n_total} returned_rays={} fire_qualifying={} mean_angle_unweighted={mean_angle_unweighted:.4} mean_transmittance={mean_transmittance:.4} weighted_sum={:.4} fire_index={fire_index:.4}",
        acc.returned_rays, acc.dbg_fire_qualifying, acc.fire_energy_weighted_sum_deg
    );
}

/// Prints the `DIAG_FIRE_DEBUG` Scintillation diagnostic line. Same rationale as
/// [`log_fire_diagnostics`].
fn log_scintillation_diagnostics(
    material_name: &str,
    spatial_scint_pct: f32,
    temporal_pct: f32,
    scintillation_pct: f32,
) {
    eprintln!(
        "DIAG-SCINT material={material_name} spatial={spatial_scint_pct:.4} temporal={temporal_pct:.4} combined={scintillation_pct:.4}"
    );
}

/// Turns the finished accumulators into the pose's [`GemOpticalMetrics`]. `diag_material`
/// is the material name when `DIAG_FIRE_DEBUG` is on. With Fire and Scintillation not
/// wanted, those two fields are the [`placeholder_metrics`] values.
pub(super) fn finish_metrics(
    acc: &MetricsAccumulators,
    diag_material: Option<&str>,
    wanted: MetricsWanted,
) -> GemOpticalMetrics {
    let n_total = acc.total_rays.max(1) as f32;
    // The integer counters, or an anisotropic stone's mode-weighted shares of the same rays.
    let (windowed, extinct, returned) = acc.weighted.map_or(
        (
            acc.windowed_rays as f32,
            acc.extinct_rays as f32,
            acc.returned_rays as f32,
        ),
        |w| (w.windowed, w.extinct, w.returned),
    );
    let windowing_pct = (windowed / n_total * 100.0).clamp(0.0, 100.0);
    let extinction_pct = (extinct / n_total * 100.0).clamp(0.0, 100.0);
    let brilliance_pct = (returned / n_total * 100.0).clamp(0.0, 100.0);

    let (fire_index, scintillation_pct) = if wanted.fire_and_scintillation {
        fire_and_scintillation(acc, n_total, diag_material)
    } else {
        let placeholder = placeholder_metrics();
        (placeholder.fire_index, placeholder.scintillation_pct)
    };

    GemOpticalMetrics {
        brilliance_pct,
        fire_index,
        scintillation_pct,
        windowing_pct,
        extinction_pct,
        doubling_arcmin: acc.doubling.arcmin(),
        aset: Some(acc.aset.finish(n_total)),
        // `total_rays` counts hits of the stone: a pose that hit nothing measured nothing.
        measured: acc.total_rays > 0,
        fire_and_scintillation_measured: wanted.fire_and_scintillation,
    }
}

/// The `(fire_index, scintillation_pct)` pair of the finished accumulators; the full
/// path's two derived metrics, with their `DIAG_FIRE_DEBUG` diagnostics.
fn fire_and_scintillation(
    acc: &MetricsAccumulators,
    n_total: f32,
    diag_material: Option<&str>,
) -> (f32, f32) {
    // Fire: energy-weighted F/C angular separation, normalized by TOTAL incident rays
    // (n_total), like brilliance, windowing and extinction. A shrinking denominator would
    // let a few wide-angle survivors of a leaky cut inflate the mean. See
    // `MetricsAccumulators::fire_energy_weighted_sum_deg`. The `max(0.1)` floor covers a
    // zero sum.
    let fire_index =
        (acc.fire_energy_weighted_sum_deg / n_total * FIRE_DEGREES_TO_DISPLAY_SCALE).max(0.1);
    if let Some(material_name) = diag_material {
        log_fire_diagnostics(material_name, n_total, fire_index, acc);
    }

    let spatial_scint_pct = spatial_scintillation_pct(
        acc.cell_fraction_sum,
        acc.cell_fraction_sum_sq,
        acc.cell_count,
    );
    let temporal_pct = temporal_scintillation_pct(acc.temporal_variance_sum, acc.cell_count);
    let scintillation_pct = combine_scintillation_pct(spatial_scint_pct, temporal_pct);
    if let Some(material_name) = diag_material {
        log_scintillation_diagnostics(
            material_name,
            spatial_scint_pct,
            temporal_pct,
            scintillation_pct,
        );
    }
    (fire_index, scintillation_pct)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pose that hit nothing (no ray counted) measured nothing, whichever metrics were asked.
    #[test]
    fn accumulators_without_a_hit_are_not_measured() {
        for wanted in [MetricsWanted::ALL, MetricsWanted::CONSUMED_ONLY] {
            let metrics = finish_metrics(&MetricsAccumulators::default(), None, wanted);
            assert!(!metrics.measured);
            assert_eq!(
                metrics.fire_and_scintillation_measured,
                wanted.fire_and_scintillation
            );
        }
        let hit = MetricsAccumulators {
            total_rays: 1,
            ..MetricsAccumulators::default()
        };
        assert!(finish_metrics(&hit, None, MetricsWanted::CONSUMED_ONLY).measured);
    }
}
