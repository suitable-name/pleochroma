//! [`evaluate_gem_optical_metrics`]: the main analytical-ray-fan grid loop
//! that fires every ray this module's other files classify, and aggregates
//! their results into one pose's [`GemOpticalMetrics`].
//!
//! The same pass can also measure the face-up tone ([`evaluate_gem_optical_metrics_with_tone`]):
//! every returned ray's Fresnel weight and internal path length go into a fixed histogram
//! (see the private `tone` module), turned into a CIELAB colour under the environment's
//! lighting preset at the end. The plain entry points run the identical code with the tone
//! switched off, so their metrics are bit-for-bit unchanged.

use super::{
    accumulate::{MetricsAccumulators, finish_metrics},
    aset::{ASET_GRID, AsetSpotGrid},
    camera::camera_view_basis,
    classify::{ApertureSampleContext, RayClassification, classify_aperture_sample},
    doubling::accumulate_sample_pair,
    fan::GRID_DISC_RADIUS_SQ,
    finished::FinishedStone,
    prepared::PreparedEval,
    scintillation::{TemporalPoseContext, cell_temporal_variance},
    tone::{FaceUpTone, ToneAccumulator, ToneIlluminant},
    types::GemOpticalMetrics,
};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
};

/// Which outputs of a pose evaluation the caller reads.
///
/// `brilliance_pct`, `extinction_pct` and `windowing_pct` come from the d-line trace alone;
/// `fire_index` needs two more full traces per returned ray and `scintillation_pct` five
/// more single-ray traces per grid cell (about 65% of an evaluation's traces together). The
/// tilt sweep, the optimiser and the AI environment read only the first three, so they ask
/// for [`MetricsWanted::CONSUMED_ONLY`]; the editor's HUD and sweep rows ask for
/// [`MetricsWanted::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MetricsWanted {
    /// Trace the Fire companions and the temporal scintillation sub-poses.
    pub(super) fire_and_scintillation: bool,
}

impl MetricsWanted {
    /// Every metric, the full path.
    pub(super) const ALL: Self = Self {
        fire_and_scintillation: true,
    };
    /// Brilliance, extinction and windowing only: `fire_index` and `scintillation_pct` are
    /// not computed and carry the neutral placeholder values.
    pub(super) const CONSUMED_ONLY: Self = Self {
        fire_and_scintillation: false,
    };
}

/// The grid side of the pass; the zone grid ([`ASET_GRID`]) has the same side, so a spot's
/// index is `ix * ASET_GRID + iz`.
const GRID_SIZE: i32 = 18;
const _: () = assert!(GRID_SIZE == 18 && ASET_GRID == 18);

/// Everything the main grid loop needs that is fixed across the whole pose: the sampling
/// grid resolution, the sub-aperture jitter bundle, and the two per-ray contexts
/// ([`TemporalPoseContext`], [`ApertureSampleContext`]). The temporal context exists only
/// on the full path.
struct GridEvalSetup<'p> {
    grid_size: i32,
    aperture_samples: [(f32, f32); 5],
    temporal_ctx: Option<TemporalPoseContext<'p>>,
    aperture_ctx: ApertureSampleContext<'p>,
}

/// Builds [`GridEvalSetup`] for one pose from the pose-independent `prepared` state. Only
/// the camera frame (and the five temporal frames) depend on the pose.
fn build_grid_eval_setup<'p>(
    prepared: &'p PreparedEval<'_>,
    cam_yaw: f32,
    cam_pitch: f32,
    wanted: MetricsWanted,
    with_principal: bool,
) -> GridEvalSetup<'p> {
    // Matches the real render camera's frame exactly (see `camera_view_basis`).
    let (cam_forward, cam_right, cam_up) = camera_view_basis(cam_yaw, cam_pitch);
    let stone = prepared.stone();
    // Only the d-line classification reads the per-axis path of a returned ray (the Fire
    // companions trace this arena without its frame); the temporal sub-poses keep the plain one.
    let aperture_stone = if with_principal {
        prepared.stone_with_principal()
    } else {
        stone
    };

    // 5-point bundle: the axis plus four offsets of atan(0.08) ≈ 4.6° (within the GIA 0-6°
    // eye cone)
    let aperture_samples = [
        (0.0f32, 0.0f32),
        (0.08, 0.0),
        (-0.08, 0.0),
        (0.0, 0.08),
        (0.0, -0.08),
    ];

    // Shared context for the Scintillation temporal sub-poses (see
    // `TemporalPoseContext`'s doc): identical across every grid cell and offset sample.
    let temporal_ctx = wanted.fire_and_scintillation.then(|| {
        TemporalPoseContext::new(
            stone,
            prepared.nd,
            cam_yaw,
            cam_pitch,
            prepared.fan,
            &prepared.lighting,
        )
    });

    // Shared context for the per-aperture-sample classification (see
    // `ApertureSampleContext`'s doc): identical across every grid cell and sample.
    let aperture_ctx = ApertureSampleContext {
        stone: aperture_stone,
        nd: prepared.nd,
        n_f: prepared.n_f,
        n_c: prepared.n_c,
        cam_forward,
        cam_right,
        cam_up,
        fan: prepared.fan,
        lighting: &prepared.lighting,
        want_fire: wanted.fire_and_scintillation,
    };

    GridEvalSetup {
        grid_size: GRID_SIZE,
        aperture_samples,
        temporal_ctx,
        aperture_ctx,
    }
}

/// Evaluates true GIA / AGSL optical gemological metrics by firing an analytical grid
/// of rays with viewing aperture cone from the observer's **Point of View (`PoV`)**.
///
/// Rays are fired from (`cam_yaw`, `cam_pitch`) through the 3D cutting instructions' facet
/// geometry, dynamically accounting for:
/// 1. Gemstone refractive index n(λ) from Sellmeier / Cauchy equations
/// 2. Snell's law refraction at inclined crown & girdle facet entry points
/// 3. Total Internal Reflection (TIR) vs bottom leakage (Windowing) on pavilion facets
/// 4. The scene's illumination (`environment`: the radiance the tracer lights the image
///    with, relative to its ambient level) vs head-shadow extinction
/// 5. Fire: the angular separation between the F-line and C-line images of each ray that
///    is actually visibly returned (same illumination test as brilliance), so a
///    high-leakage cut with a few stray near-critical-angle rays cannot outscore a
///    well-performing one on angle alone
/// 6. Scintillation: the spatial contrast (coefficient of variation) of light return
///    across the 18x18 sampling grid over the stone's face
///
/// ## Fire on step cuts
///
/// F-line and C-line traces that exit through a different facet or bounce count measure
/// unrelated exit directions, so such pairs are discarded by the F/C gate in
/// `classify::fire_sample`. A capped credit for them put Quartz above Sapphire on the emerald
/// cut, where Sapphire's dispersion is the higher.
///
/// ## Quartz vs. Topaz on the emerald cut
///
/// Quartz scores a higher `fire_index` than Topaz at the canonical pose, although Topaz
/// disperses more. The gap changes sign with camera pitch and quadrupling `grid_size`
/// collapses it near zero, so it is grid quantization, not a material ordering. Topaz's
/// higher index also lowers its Fresnel transmittance, which Fire weights by design. To test
/// this, raise `grid_size`; do not retune the F/C gate or `FIRE_DEGREES_TO_DISPLAY_SCALE`.
#[must_use]
pub fn evaluate_gem_optical_metrics(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    evaluate_gem_optical_metrics_geom(
        StoneGeometry::planes_only(planes),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics`] plus the [`FaceUpTone`] of the returned light.
///
/// Taken at the same pose, from the same grid pass (the metrics are bit-identical to the
/// plain entry point). The tone is taken under the lighting preset of `environment` (see
/// [`ToneIlluminant::for_environment`]).
#[must_use]
pub fn evaluate_gem_optical_metrics_with_tone(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, FaceUpTone) {
    evaluate_gem_optical_metrics_with_tone_geom(
        StoneGeometry::planes_only(planes),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics_with_tone`] for a stone with tools.
///
/// Every facet is polished; [`evaluate_gem_optical_metrics_with_tone_finished`] takes the
/// finishes too.
#[must_use]
pub fn evaluate_gem_optical_metrics_with_tone_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, FaceUpTone) {
    evaluate_gem_optical_metrics_with_tone_finished(
        FinishedStone::polished(geom),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics_with_tone_geom`] for a stone with facet finishes.
///
/// A frosted facet scatters the traced light diffusely, the way the render tracer's frosted
/// bounce does, so the metrics and the tone of a frosted design differ from its polished ones.
/// With no frosted facet in `stone.finishes` (including an empty list) this IS the polished
/// call, bit for bit. A frosted stone's figures are a Monte Carlo estimate, reproducible:
/// the draws are a pure function of each ray.
#[must_use]
pub fn evaluate_gem_optical_metrics_with_tone_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, FaceUpTone) {
    with_tone(
        stone,
        material,
        cam_yaw,
        cam_pitch,
        environment,
        MetricsWanted::ALL,
    )
}

/// [`evaluate_gem_optical_metrics_with_tone_geom`] without Fire and Scintillation.
///
/// `brilliance_pct`, `extinction_pct` and `windowing_pct` and the [`FaceUpTone`] are
/// bit-identical to the full path's (same counters, same tone offers, same order); the two
/// companion traces per returned ray and the 900 temporal-scintillation traces are skipped,
/// about a 2-3x saving. `fire_index` and `scintillation_pct` are NOT computed: they carry
/// the neutral "no geometry" placeholders (25 and 75), so a caller that displays them must
/// use the full entry point. For the optimiser's Fast and Full objectives, which read only
/// the three percentages and the tone.
#[must_use]
pub fn evaluate_gem_optical_metrics_with_tone_geom_core(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, FaceUpTone) {
    evaluate_gem_optical_metrics_with_tone_finished_core(
        FinishedStone::polished(geom),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics_with_tone_geom_core`] for a stone with facet finishes.
///
/// The Fire-less pass of [`evaluate_gem_optical_metrics_with_tone_finished`]: the same three
/// percentages and tone, bit for bit, without Fire and Scintillation.
#[must_use]
pub fn evaluate_gem_optical_metrics_with_tone_finished_core(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, FaceUpTone) {
    with_tone(
        stone,
        material,
        cam_yaw,
        cam_pitch,
        environment,
        MetricsWanted::CONSUMED_ONLY,
    )
}

/// The tone entry points' shared body; `wanted` picks the full or the Fire-less pass.
fn with_tone(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
    wanted: MetricsWanted,
) -> (GemOpticalMetrics, FaceUpTone) {
    let Some(prepared) =
        PreparedEval::new_finished(stone.geom, stone.finishes, material, environment)
    else {
        return (placeholder_metrics(), FaceUpTone::NONE);
    };
    // A pleochroic material keeps the per-ray axis paths; every other one the histogram.
    let mut tone = if prepared.is_pleochroic() {
        ToneAccumulator::with_principal_paths(prepared.fan.half_width())
    } else {
        ToneAccumulator::new(prepared.fan.half_width())
    };
    let metrics = evaluate_pose(&prepared, cam_yaw, cam_pitch, wanted, Some(&mut tone));
    let illuminant = ToneIlluminant::for_environment(environment);
    (metrics, tone.finish(material, illuminant))
}

/// Display defaults for "no geometry loaded", not measurements: `measured` is `false`. Also
/// what the Fire-less fast path reports for the two metrics it does not compute.
pub(super) const fn placeholder_metrics() -> GemOpticalMetrics {
    GemOpticalMetrics {
        brilliance_pct: 85.0,
        fire_index: 25.0,
        scintillation_pct: 75.0,
        windowing_pct: 5.0,
        extinction_pct: 5.0,
        doubling_arcmin: 0.0,
        aset: None,
        measured: false,
        fire_and_scintillation_measured: false,
    }
}

/// The Blue-zone share of every grid spot of one pose. `None` without geometry.
///
/// These are the per-spot values the Contrast figure is computed from (`pattern_contrast` of
/// this grid equals `GemOpticalMetrics::aset`'s `contrast`, bit for bit).
///
/// Runs the Fire-less pass: the zones read only the d-line trace.
#[must_use]
pub fn evaluate_aset_spot_grid_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> Option<AsetSpotGrid> {
    let prepared = PreparedEval::new_finished(stone.geom, stone.finishes, material, environment)?;
    let setup = build_grid_eval_setup(
        &prepared,
        cam_yaw,
        cam_pitch,
        MetricsWanted::CONSUMED_ONLY,
        false,
    );
    let mut acc = MetricsAccumulators::default();
    run_grid(&setup, &mut acc, None, false);
    Some(acc.aset.spots())
}

/// [`evaluate_gem_optical_metrics`] for a stone with tools.
///
/// Every ray goes through the one stone intersector, so the tools are subtracted from
/// the polyhedron `geom.planes` define; with no tools the result is
/// [`evaluate_gem_optical_metrics`]'s, bit for bit. The fan origins sit outside the
/// stone because the fan is scaled to the polyhedron alone (a cavity only removes material,
/// so the girdle width bounds the stone). The traced ray follows the same refract-then-bounce
/// loop as the planar case, so a path that leaves through a groove wall and would re-enter
/// across the cavity is scored as having left, a simplification shared with the tracer's
/// exit split.
///
/// Every facet is polished; [`evaluate_gem_optical_metrics_finished`] takes the finishes too.
#[must_use]
pub fn evaluate_gem_optical_metrics_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    evaluate_gem_optical_metrics_finished(
        FinishedStone::polished(geom),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics_geom`] for a stone with facet finishes.
///
/// A frosted facet scatters the traced light diffusely, the way the render tracer's frosted
/// bounce does (see the private `frosted` module), so a frosted design's figures differ from
/// its polished ones. With no frosted facet in `stone.finishes` (including an empty list) this
/// IS the polished call, bit for bit. A frosted stone's figures are a Monte Carlo estimate over
/// the fan's rays, reproducible: the draws are a pure function of each ray, so they do not
/// depend on the thread count. Fire and Scintillation take part, with independent draws per
/// temporal sub-pose.
#[must_use]
pub fn evaluate_gem_optical_metrics_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    PreparedEval::new_finished(stone.geom, stone.finishes, material, environment)
        .map_or_else(placeholder_metrics, |prepared| {
            evaluate_pose(&prepared, cam_yaw, cam_pitch, MetricsWanted::ALL, None)
        })
}

/// [`evaluate_gem_optical_metrics_geom`] without Fire and Scintillation.
///
/// `brilliance_pct`, `extinction_pct` and `windowing_pct` are bit-identical to the full
/// path's: they are counted before and independently of the Fire companion traces and the
/// temporal-scintillation sub-poses, which are skipped here (about a 2-3x saving per
/// evaluation). `fire_index` and `scintillation_pct` are NOT computed: they carry the
/// neutral placeholder values (25 and 75) the full path reports for "no geometry". For the
/// tilt sweep, the optimiser and the AI environment; anything that displays Fire or
/// Scintillation uses [`evaluate_gem_optical_metrics_geom`].
#[must_use]
pub fn evaluate_gem_optical_metrics_geom_core(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    evaluate_gem_optical_metrics_finished_core(
        FinishedStone::polished(geom),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics_geom_core`] for a stone with facet finishes.
///
/// The Fire-less pass of [`evaluate_gem_optical_metrics_finished`]: brilliance, extinction and
/// windowing bit-identical to it, `fire_index` and `scintillation_pct` the placeholders. With
/// no frosted facet in `stone.finishes` this IS the polished core call, bit for bit.
#[must_use]
pub fn evaluate_gem_optical_metrics_finished_core(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    PreparedEval::new_finished(stone.geom, stone.finishes, material, environment).map_or_else(
        placeholder_metrics,
        |prepared| {
            evaluate_pose(
                &prepared,
                cam_yaw,
                cam_pitch,
                MetricsWanted::CONSUMED_ONLY,
                None,
            )
        },
    )
}

/// The one grid pass behind every entry point, at one camera pose of an already
/// [`PreparedEval`]. `tone`, when present, also collects the returned rays' Fresnel weights
/// and internal paths (one `if let` per returned ray); `wanted` picks whether Fire and
/// Scintillation are traced (see [`MetricsWanted`]).
pub(super) fn evaluate_pose(
    prepared: &PreparedEval<'_>,
    cam_yaw: f32,
    cam_pitch: f32,
    wanted: MetricsWanted,
    tone: Option<&mut ToneAccumulator>,
) -> GemOpticalMetrics {
    let with_principal = tone
        .as_deref()
        .is_some_and(ToneAccumulator::wants_principal_paths);
    let setup = build_grid_eval_setup(prepared, cam_yaw, cam_pitch, wanted, with_principal);
    let mut acc = MetricsAccumulators::default();
    // Gated behind `diag_fire_debug` in the hot loop so a normal run pays no cost for the
    // extra additions; the env lookup itself happened once, in `PreparedEval::new`.
    run_grid(&setup, &mut acc, tone, prepared.diag_material.is_some());
    finish_metrics(&acc, prepared.diag_material.as_deref(), wanted)
}

/// The temporal scintillation percentage of the main grid pass at one pose (the full path), for
/// the test that pins the calibration pass's rock value to it.
#[cfg(test)]
pub(super) fn main_pass_temporal_pct(
    prepared: &PreparedEval<'_>,
    cam_yaw: f32,
    cam_pitch: f32,
) -> f32 {
    let setup = build_grid_eval_setup(prepared, cam_yaw, cam_pitch, MetricsWanted::ALL, false);
    let mut acc = MetricsAccumulators::default();
    run_grid(&setup, &mut acc, None, false);
    super::scintillation::temporal_scintillation_pct(acc.temporal_variance_sum, acc.cell_count)
}

/// Fires every grid cell inside the fan's disc and folds the classified rays into `acc`
/// (and `tone`). The Fire accumulator update is applied here, not inside
/// `classify_aperture_sample`, so the sum runs in cell order across the grid.
fn run_grid(
    setup: &GridEvalSetup<'_>,
    acc: &mut MetricsAccumulators,
    mut tone: Option<&mut ToneAccumulator>,
    diag_fire_debug: bool,
) {
    for ix in 0..setup.grid_size {
        for iz in 0..setup.grid_size {
            let u = ((ix as f32 + 0.5) / (setup.grid_size as f32)) * 2.0 - 1.0;
            let v = ((iz as f32 + 0.5) / (setup.grid_size as f32)) * 2.0 - 1.0;
            if v * v + u * u > GRID_DISC_RADIUS_SQ {
                continue; // Stay within the fan's disc
            }

            // Per-cell counters for the Scintillation spatial-contrast measurement:
            // how many aperture samples hit the stone, and how many returned brilliance.
            let spot = usize::try_from(ix * setup.grid_size + iz).unwrap_or(0);
            let (cell_total, cell_returned) = sample_cell(
                setup,
                acc,
                tone.as_deref_mut(),
                diag_fire_debug,
                (u, v),
                spot,
            );

            if cell_total > 0.0 {
                let frac = cell_returned / cell_total;
                acc.cell_fraction_sum += frac;
                acc.cell_fraction_sum_sq += frac * frac;
                acc.cell_count += 1;
                if let Some(temporal) = &setup.temporal_ctx {
                    acc.temporal_variance_sum += cell_temporal_variance(temporal, u, v);
                }
            }
        }
    }
}

/// Classifies the cell's sub-aperture bundle at `(u, v)`, updating the ray counters, the
/// tone offers and the Fire sum; returns how many samples hit the stone and how many of
/// those were visibly returned (whole numbers for an isotropic stone; an anisotropic one
/// counts each of the two modes of a sample as half, see [`super::doubling`]). Every ray is
/// also folded into the zone sums under the grid spot index `spot`.
fn sample_cell(
    setup: &GridEvalSetup<'_>,
    acc: &mut MetricsAccumulators,
    mut tone: Option<&mut ToneAccumulator>,
    diag_fire_debug: bool,
    (u, v): (f32, f32),
    spot: usize,
) -> (f32, f32) {
    if setup.aperture_ctx.stone.modes.is_some() {
        let (mut cell_total, mut cell_returned) = (0.0f32, 0.0f32);
        for &sample in &setup.aperture_samples {
            let share = accumulate_sample_pair(
                &setup.aperture_ctx,
                acc,
                tone.as_deref_mut(),
                diag_fire_debug,
                (u, v),
                spot,
                sample,
            );
            if let Some(share) = share {
                cell_total += 1.0;
                cell_returned += share;
            }
        }
        return (cell_total, cell_returned);
    }

    let mut cell_total = 0u32;
    let mut cell_returned = 0u32;

    for &(dx_sub, dz_sub) in &setup.aperture_samples {
        let Some(classification) =
            classify_aperture_sample(&setup.aperture_ctx, u, v, dx_sub, dz_sub)
        else {
            continue;
        };

        acc.total_rays += 1;
        cell_total += 1;
        if let Some(t) = tone.as_deref_mut() {
            t.count_total();
        }

        acc.fold_aset(spot, &classification, 1.0);

        match classification {
            RayClassification::EntryBlocked | RayClassification::Invalid => {}
            RayClassification::Windowed => acc.windowed_rays += 1,
            RayClassification::Extinct { .. } => acc.extinct_rays += 1,
            RayClassification::Returned(ray) => {
                acc.returned_rays += 1;
                cell_returned += 1;
                if let Some(t) = tone.as_deref_mut() {
                    t.offer_principal(ray.transmittance, ray.path_len, ray.principal_path);
                }

                if let Some((angle_deg, weight)) = ray.fire {
                    acc.fire_energy_weighted_sum_deg += angle_deg * weight;
                    if diag_fire_debug {
                        acc.dbg_fire_qualifying += 1;
                        acc.dbg_fire_angle_sum_unweighted += angle_deg;
                        acc.dbg_fire_transmittance_sum += weight;
                    }
                }
            }
        }
    }
    (cell_total as f32, cell_returned as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry::{cuts::StandardGemCuts, tool::ToolPrimitive},
        optics::raytracer::LightingPreset,
    };
    use glam::Vec3;

    fn bits(m: GemOpticalMetrics) -> [u32; 5] {
        [
            m.brilliance_pct.to_bits(),
            m.fire_index.to_bits(),
            m.scintillation_pct.to_bits(),
            m.windowing_pct.to_bits(),
            m.extinction_pct.to_bits(),
        ]
    }

    use crate::optics::materials::body_color::BODY_COLOR_PRESETS;
    use std::f32::consts::FRAC_PI_2;

    fn tone_bits(t: FaceUpTone) -> [u32; 7] {
        [
            t.l_star.to_bits(),
            t.chroma.to_bits(),
            t.hue_deg.to_bits(),
            u32::from(t.srgb[0]),
            u32::from(t.srgb[1]),
            t.mean_path_units.to_bits(),
            t.returned_fraction.to_bits(),
        ]
    }

    fn blue_quartz() -> GemMaterial {
        GemMaterial::by_name("Quartz")
            .expect("Quartz resolves")
            .with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb)
    }

    fn table_up_tone(
        planes: &[GpuFacetPlane],
        material: &GemMaterial,
        preset: LightingPreset,
    ) -> FaceUpTone {
        evaluate_gem_optical_metrics_with_tone(
            planes,
            material,
            0.0,
            FRAC_PI_2,
            preset.studio(1.0, 0.85, 0.95),
        )
        .1
    }

    #[test]
    fn tone_pass_leaves_every_metric_bit_identical() {
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let materials = [
            GemMaterial::diamond(),
            GemMaterial::sapphire().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb),
        ];
        for planes in [
            StandardGemCuts::standard_round_brilliant(),
            StandardGemCuts::emerald_cut(),
        ] {
            for material in &materials {
                for (yaw, pitch) in [(0.0, FRAC_PI_2), (0.6, 0.45)] {
                    let plain =
                        evaluate_gem_optical_metrics(&planes, material, yaw, pitch, environment);
                    let (with, _) = evaluate_gem_optical_metrics_with_tone(
                        &planes,
                        material,
                        yaw,
                        pitch,
                        environment,
                    );
                    assert_eq!(bits(plain), bits(with));
                }
            }
        }
    }

    #[test]
    fn a_colourless_stone_is_neutral_under_every_preset() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        for preset in LightingPreset::ALL {
            // UV lamps are out of scope: no ray returns table-up, so the tone is all zeros.
            if matches!(
                preset,
                LightingPreset::UvLamp365 | LightingPreset::UvLamp395
            ) {
                continue;
            }
            let environment = preset.studio(1.0, 0.85, 0.95);
            let (metrics, tone) = evaluate_gem_optical_metrics_with_tone(
                &planes,
                &material,
                0.0,
                FRAC_PI_2,
                environment,
            );
            assert!(tone.l_star > 99.5, "{preset:?}: {tone:?}");
            assert!(tone.chroma < 0.5, "{preset:?}: {tone:?}");
            assert!(tone.srgb.iter().all(|&c| c >= 253), "{preset:?}: {tone:?}");
            assert!(
                (tone.returned_fraction - metrics.brilliance_pct / 100.0).abs() < 1e-4,
                "{preset:?}"
            );
            assert!(tone.mean_path_units > 0.0, "{preset:?}");
        }
    }

    #[test]
    fn the_preset_light_changes_a_coloured_stones_tone() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = blue_quartz();
        let day = table_up_tone(&planes, &material, LightingPreset::Daylight);
        let lamp = table_up_tone(&planes, &material, LightingPreset::Incandescent);
        assert!(
            day.l_star.to_bits() != lamp.l_star.to_bits()
                || day.chroma.to_bits() != lamp.chroma.to_bits()
        );
        assert!(
            lamp.chroma < day.chroma,
            "chroma: Incandescent {} vs Daylight {}",
            lamp.chroma,
            day.chroma
        );
    }

    #[test]
    fn the_same_preset_gives_the_same_bits_and_the_tent_uses_its_planckian_light() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = blue_quartz();
        let tent = table_up_tone(&planes, &material, LightingPreset::LightTent);
        let tent_again = table_up_tone(&planes, &material, LightingPreset::LightTent);
        let day = table_up_tone(&planes, &material, LightingPreset::Daylight);
        assert_eq!(tone_bits(tent), tone_bits(tent_again));
        assert_ne!(tone_bits(tent), tone_bits(day));
    }

    #[test]
    fn a_coloured_stone_is_darker_and_more_saturated_than_colourless() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let tone = table_up_tone(&planes, &blue_quartz(), LightingPreset::Daylight);
        assert!(tone.l_star < 95.0, "{tone:?}");
        assert!(tone.chroma > 5.0, "{tone:?}");
        assert!(tone.srgb[2] > tone.srgb[0], "{tone:?}");
    }

    #[test]
    fn a_larger_stone_is_darker() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let small = table_up_tone(&planes, &blue_quartz(), LightingPreset::Daylight);
        let big = table_up_tone(
            &planes,
            &blue_quartz().with_absorption_path_scale(2.0),
            LightingPreset::Daylight,
        );
        assert!(big.l_star < small.l_star, "{small:?} vs {big:?}");
        assert_eq!(
            big.mean_path_units.to_bits(),
            small.mean_path_units.to_bits()
        );
    }

    #[test]
    fn a_pale_colour_gains_chroma_with_size_then_loses_it() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let [r, g, b] = BODY_COLOR_PRESETS[1].absorption_rgb;
        let pale = GemMaterial::by_name("Quartz")
            .expect("Quartz resolves")
            .with_body_color([r * 0.1, g * 0.1, b * 0.1]);
        let tones: Vec<FaceUpTone> = [1.0f32, 4.0, 16.0, 64.0]
            .iter()
            .map(|&s| {
                table_up_tone(
                    &planes,
                    &pale.clone().with_absorption_path_scale(s),
                    LightingPreset::Daylight,
                )
            })
            .collect();
        assert!(tones[1].chroma > tones[0].chroma, "{tones:?}");
        assert!(tones[3].chroma < tones[2].chroma, "{tones:?}");
        for pair in tones.windows(2) {
            assert!(pair[1].l_star < pair[0].l_star, "{tones:?}");
        }
    }

    #[test]
    fn no_returned_ray_is_black() {
        let (_, tone) = evaluate_gem_optical_metrics_with_tone(
            &[],
            &blue_quartz(),
            0.0,
            FRAC_PI_2,
            LightingPreset::Daylight.studio(1.0, 0.85, 0.95),
        );
        assert_eq!(tone, FaceUpTone::NONE);
    }

    #[test]
    fn the_tone_is_deterministic() {
        let planes = StandardGemCuts::emerald_cut();
        let material = blue_quartz();
        let a = table_up_tone(&planes, &material, LightingPreset::RingLights);
        let b = table_up_tone(&planes, &material, LightingPreset::RingLights);
        assert_eq!(tone_bits(a), tone_bits(b));
        assert_eq!(a.srgb, b.srgb);
    }

    #[test]
    fn metrics_on_a_planar_design_are_unchanged_by_the_geometry_entry_point() {
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let material = GemMaterial::diamond();
        for planes in [
            StandardGemCuts::standard_round_brilliant(),
            StandardGemCuts::emerald_cut(),
        ] {
            let old = evaluate_gem_optical_metrics(&planes, &material, 0.6, 0.45, environment);
            let new = evaluate_gem_optical_metrics_geom(
                StoneGeometry::planes_only(&planes),
                &material,
                0.6,
                0.45,
                environment,
            );
            assert_eq!(bits(old), bits(new));
        }
    }

    #[test]
    fn metrics_of_a_grooved_stone_are_finite_and_differ_from_the_planar_stone() {
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let material = GemMaterial::diamond();
        let planes = StandardGemCuts::standard_round_brilliant();
        let tools = [ToolPrimitive::cylinder(
            Vec3::new(0.0, 0.44, 0.0),
            Vec3::X,
            0.3,
            2.0,
        )];
        let planar = evaluate_gem_optical_metrics(&planes, &material, 0.6, 1.2, environment);
        let grooved = evaluate_gem_optical_metrics_geom(
            StoneGeometry {
                planes: &planes,
                tools: &tools,
            },
            &material,
            0.6,
            1.2,
            environment,
        );
        for v in bits(grooved) {
            assert!(f32::from_bits(v).is_finite());
        }
        assert_ne!(bits(planar), bits(grooved));
    }

    /// The Fire-less pass is the full pass minus two derived metrics: the three counters it
    /// still reports, and the face-up tone, are bit-identical; Fire and Scintillation carry
    /// the "not computed" placeholders. Planar and grooved stones, two poses each.
    #[test]
    fn the_core_path_matches_the_full_path_on_every_consumed_output() {
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let material = GemMaterial::diamond();
        let planes = StandardGemCuts::standard_round_brilliant();
        let tools = [ToolPrimitive::cylinder(
            Vec3::new(0.0, 0.44, 0.0),
            Vec3::X,
            0.3,
            2.0,
        )];
        for geom in [
            StoneGeometry::planes_only(&planes),
            StoneGeometry {
                planes: &planes,
                tools: &tools,
            },
        ] {
            for (yaw, pitch) in [(0.0, FRAC_PI_2), (0.6, 0.45)] {
                let full =
                    evaluate_gem_optical_metrics_geom(geom, &material, yaw, pitch, environment);
                let core = evaluate_gem_optical_metrics_geom_core(
                    geom,
                    &material,
                    yaw,
                    pitch,
                    environment,
                );
                assert_eq!(full.brilliance_pct.to_bits(), core.brilliance_pct.to_bits());
                assert_eq!(full.extinction_pct.to_bits(), core.extinction_pct.to_bits());
                assert_eq!(full.windowing_pct.to_bits(), core.windowing_pct.to_bits());
                let placeholder = placeholder_metrics();
                assert_eq!(core.fire_index.to_bits(), placeholder.fire_index.to_bits());
                assert_eq!(
                    core.scintillation_pct.to_bits(),
                    placeholder.scintillation_pct.to_bits()
                );
                let (_, full_tone) = evaluate_gem_optical_metrics_with_tone_geom(
                    geom,
                    &material,
                    yaw,
                    pitch,
                    environment,
                );
                let (_, core_tone) = evaluate_gem_optical_metrics_with_tone_geom_core(
                    geom,
                    &material,
                    yaw,
                    pitch,
                    environment,
                );
                assert_eq!(tone_bits(full_tone), tone_bits(core_tone));
            }
        }
    }

    fn aset_bits(a: super::super::aset::AsetAreaShares) -> [u32; 6] {
        [
            a.red_pct.to_bits(),
            a.green_pct.to_bits(),
            a.blue_pct.to_bits(),
            a.leak_pct.to_bits(),
            a.lost_pct.to_bits(),
            a.contrast.to_bits(),
        ]
    }

    /// Every lighting the zone shares are tested under, as `(preset, head-shadow degrees)`.
    const ASET_LIGHTINGS: [(LightingPreset, f32); 6] = [
        (LightingPreset::RingLights, 16.0),
        (LightingPreset::IsoHemisphere, 16.0),
        (LightingPreset::LightTent, 16.0),
        (LightingPreset::Aset, 16.0),
        (LightingPreset::RingLights, 0.0),
        (LightingPreset::RingLights, 30.0),
    ];

    /// The zone shares read only the exit directions, so no lighting and no head-shadow size
    /// moves their bits, while Brilliance does move.
    #[test]
    fn the_zone_shares_do_not_depend_on_the_lighting() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        for (yaw, pitch) in [(0.0, FRAC_PI_2), (0.6, 0.45)] {
            let mut reference: Option<[u32; 6]> = None;
            let mut brilliances = Vec::new();
            for (preset, head_shadow) in ASET_LIGHTINGS {
                let environment = preset.studio(1.0, 0.85, 0.95).with_head_shadow(head_shadow);
                let m = evaluate_gem_optical_metrics(&planes, &material, yaw, pitch, environment);
                let bits = aset_bits(m.aset.expect("a stone with planes has zone shares"));
                assert_eq!(*reference.get_or_insert(bits), bits, "{preset:?}");
                brilliances.push(m.brilliance_pct.to_bits());
            }
            brilliances.dedup();
            assert!(brilliances.len() > 1, "brilliance never moved");
        }
    }

    /// Leak is exactly the windowing rays: the same bits, isotropic stone.
    #[test]
    fn leak_has_the_bits_of_windowing_for_an_isotropic_stone() {
        let material = GemMaterial::diamond();
        for planes in [
            StandardGemCuts::standard_round_brilliant(),
            StandardGemCuts::emerald_cut(),
        ] {
            for (yaw, pitch) in [(0.0, FRAC_PI_2), (0.6, 0.45)] {
                let m = evaluate_gem_optical_metrics(
                    &planes,
                    &material,
                    yaw,
                    pitch,
                    LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
                );
                let a = m.aset.expect("zone shares");
                assert_eq!(a.leak_pct.to_bits(), m.windowing_pct.to_bits());
            }
        }
    }

    /// Red + green + blue + leak + lost is the whole (less the rays blocked at entry), the
    /// extinction identity holds under every lighting, and the upward light bounds Brilliance.
    #[test]
    fn the_zone_identities_hold_under_every_lighting() {
        let material = GemMaterial::diamond();
        for planes in [
            StandardGemCuts::standard_round_brilliant(),
            StandardGemCuts::emerald_cut(),
        ] {
            for (yaw, pitch) in [(0.0, FRAC_PI_2), (0.6, 0.45)] {
                for (preset, head_shadow) in ASET_LIGHTINGS {
                    let environment = preset.studio(1.0, 0.85, 0.95).with_head_shadow(head_shadow);
                    let m =
                        evaluate_gem_optical_metrics(&planes, &material, yaw, pitch, environment);
                    let a = m.aset.expect("zone shares");
                    let up = a.red_pct + a.green_pct + a.blue_pct;
                    let sum = up + a.leak_pct + a.lost_pct;
                    assert!(sum <= 100.0 + 1e-3 && sum > 99.0, "{preset:?}: {sum}");
                    assert!(
                        (m.extinction_pct - (a.lost_pct + up - m.brilliance_pct)).abs() < 1e-3,
                        "{preset:?}: {m:?}"
                    );
                    assert!(up >= m.brilliance_pct - 1e-3, "{preset:?}: {m:?}");
                    assert!((0.0..=100.0).contains(&a.contrast), "{preset:?}");
                }
            }
        }
    }

    /// The Fire-less pass gives the full pass's zone bits, and the spot grid of the CLI print
    /// reproduces the Contrast figure bit for bit.
    #[test]
    fn the_fire_less_pass_and_the_spot_grid_agree_with_the_full_pass() {
        let material = GemMaterial::diamond();
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        for planes in [
            StandardGemCuts::standard_round_brilliant(),
            StandardGemCuts::emerald_cut(),
        ] {
            let geom = StoneGeometry::planes_only(&planes);
            let full =
                evaluate_gem_optical_metrics_geom(geom, &material, 0.0, FRAC_PI_2, environment);
            let core = evaluate_gem_optical_metrics_geom_core(
                geom,
                &material,
                0.0,
                FRAC_PI_2,
                environment,
            );
            let full_aset = full.aset.expect("zone shares");
            assert_eq!(
                aset_bits(full_aset),
                aset_bits(core.aset.expect("zone shares"))
            );
            let grid = evaluate_aset_spot_grid_finished(
                FinishedStone::polished(geom),
                &material,
                0.0,
                FRAC_PI_2,
                environment,
            )
            .expect("a stone with planes has a grid");
            assert_eq!(
                super::super::aset::pattern_contrast(&grid.blue).to_bits(),
                full_aset.contrast.to_bits()
            );
        }
    }

    /// No geometry gives the placeholders, which carry no zone shares, and no spot grid.
    #[test]
    fn no_geometry_has_no_zone_shares() {
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let material = GemMaterial::diamond();
        let m = evaluate_gem_optical_metrics(&[], &material, 0.0, FRAC_PI_2, environment);
        assert!(m.aset.is_none());
        assert!(placeholder_metrics().aset.is_none());
        assert!(
            evaluate_aset_spot_grid_finished(
                FinishedStone::polished(StoneGeometry::planes_only(&[])),
                &material,
                0.0,
                FRAC_PI_2,
                environment,
            )
            .is_none()
        );
    }

    /// An empty plane set is not measured by any entry point; a real stone is, and only the
    /// full pass computes Fire and Scintillation.
    #[test]
    fn only_a_traced_stone_is_measured() {
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let material = GemMaterial::diamond();
        let empty = StoneGeometry::planes_only(&[]);
        for m in [
            evaluate_gem_optical_metrics(&[], &material, 0.0, FRAC_PI_2, environment),
            evaluate_gem_optical_metrics_geom_core(empty, &material, 0.0, FRAC_PI_2, environment),
            evaluate_gem_optical_metrics_with_tone_geom(
                empty,
                &material,
                0.0,
                FRAC_PI_2,
                environment,
            )
            .0,
        ] {
            assert!(!m.measured);
            assert!(!m.fire_and_scintillation_measured);
        }
        let planes = StandardGemCuts::standard_round_brilliant();
        let geom = StoneGeometry::planes_only(&planes);
        let full = evaluate_gem_optical_metrics_geom(geom, &material, 0.0, FRAC_PI_2, environment);
        assert!(full.measured && full.fire_and_scintillation_measured);
        let core =
            evaluate_gem_optical_metrics_geom_core(geom, &material, 0.0, FRAC_PI_2, environment);
        assert!(core.measured && !core.fire_and_scintillation_measured);
    }
}
