//! Scintillation: the spatial (per-pose grid contrast) and temporal (per-cell, across-pose
//! flicker) terms, combined into `scintillation_pct`.
//!
//! The temporal term is the rock: the view turned by a few degrees about the camera's right
//! axis and about its up axis. The older yaw term (the view turned about the vertical axis)
//! stays beside it for the calibration sessions only; no app can switch to it.

use super::{
    birefringent::{Line, MODE_WEIGHT, Mode, trace_mode},
    camera::camera_view_basis,
    classify::{ApertureSampleContext, classify_aperture_sample},
    evaluate::evaluate_gem_optical_metrics_finished,
    fan::{FanGeometry, GRID_DISC_RADIUS_SQ},
    finished::FinishedStone,
    lighting::ExitLighting,
    prepared::PreparedEval,
    ray_trace::{EntryRay, RayFate, StoneArena, trace_entry},
    visibility::ray_is_visibly_returned,
};
use crate::optics::{
    materials::GemMaterial,
    raytracer::{EnvironmentSource, Ray},
};
use glam::{Quat, Vec3};

/// The axis a rock sample turns the view about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RockAxis {
    /// The camera's right axis (a nod).
    Right,
    /// The camera's up axis (a shake).
    Up,
}

/// How far the view is turned for one rock sample, in degrees.
///
/// Only the amplitude may be changed by the calibration sessions; the sample count, the
/// variance and the weights stay.
pub(super) const SCINT_ROCK_DEG: f32 = 3.0;

/// The five view samples of the temporal term: the pose itself (index 2) and the view turned by
/// plus and minus [`SCINT_ROCK_DEG`] about the camera's right axis and about its up axis.
///
/// At table-up both axes lie in the girdle plane, so this is a rock in two directions; at any
/// other pose it is a small change of the view in two directions. The count stays odd (see
/// `cell_returned_at_pose`).
pub(super) const SCINT_ROCK_SAMPLES: [(RockAxis, f32); 5] = [
    (RockAxis::Right, -SCINT_ROCK_DEG),
    (RockAxis::Up, -SCINT_ROCK_DEG),
    (RockAxis::Right, 0.0),
    (RockAxis::Up, SCINT_ROCK_DEG),
    (RockAxis::Right, SCINT_ROCK_DEG),
];

/// Small camera-yaw offsets (degrees) around the viewing azimuth: the OLD temporal term.
///
/// Five poses (odd count), spanning +/-3 deg. Kept for the calibration sessions only (see
/// [`scintillation_yaw_term_for_calibration`]); the figure itself uses [`SCINT_ROCK_SAMPLES`].
const SCINT_TEMPORAL_YAW_OFFSETS_DEG: [f32; 5] = [-3.0, -1.5, 0.0, 1.5, 3.0];

/// Weight of the spatial (per-pose, per-grid-cell contrast) term in the combined
/// `scintillation_pct`. See `combine_scintillation_pct` for the full weighting rationale.
const SCINT_SPATIAL_WEIGHT: f32 = 0.6;
/// Weight of the temporal (per-cell, across-pose flicker) term in the combined
/// `scintillation_pct`. See `combine_scintillation_pct` for the full weighting rationale.
const SCINT_TEMPORAL_WEIGHT: f32 = 0.4;

/// The grid side of the main pass (the side of `evaluate`'s grid), for the calibration pass.
const CALIBRATION_GRID_SIZE: i32 = 18;

/// The sub-aperture jitters of the main pass, for the calibration pass's visited-cell test.
const CALIBRATION_APERTURE_SAMPLES: [(f32, f32); 5] = [
    (0.0, 0.0),
    (0.08, 0.0),
    (-0.08, 0.0),
    (0.0, 0.08),
    (0.0, -0.08),
];

/// `v` turned by `angle` radians about `axis` (a zero axis leaves `v` as it is).
#[must_use]
pub(super) fn rotated_about(v: Vec3, axis: Vec3, angle: f32) -> Vec3 {
    axis.try_normalize()
        .map_or(v, |unit| Quat::from_axis_angle(unit, angle) * v)
}

/// The view frame `(forward, right, up)` of `base` turned for one rock `sample`.
///
/// The whole frame turns rigidly about the chosen axis of `base`, so the axis itself stays and
/// the other two follow. A zero turn returns `base` bit for bit.
#[must_use]
fn rock_basis(base: (Vec3, Vec3, Vec3), sample: (RockAxis, f32)) -> (Vec3, Vec3, Vec3) {
    let (forward, right, up) = base;
    let (axis, deg) = sample;
    if deg == 0.0 {
        return base;
    }
    let angle = deg.to_radians();
    match axis {
        RockAxis::Right => (
            rotated_about(forward, right, angle),
            right,
            rotated_about(up, right, angle),
        ),
        RockAxis::Up => (
            rotated_about(forward, up, angle),
            rotated_about(right, up, angle),
            up,
        ),
    }
}

/// Per-pose context for the Scintillation temporal sub-poses (`cell_returned_at_pose`): what
/// is needed to fire and classify one ray at a turned view. Bundled to keep that function under
/// clippy's `too_many_arguments` limit.
pub(super) struct TemporalPoseContext<'a> {
    pub(super) stone: StoneArena<'a>,
    pub(super) nd: f32,
    /// The camera frame `(forward, right, up)` of each of the five samples, built once per pose
    /// rather than per cell.
    bases: [(Vec3, Vec3, Vec3); 5],
    /// Where the fan's rays start, scaled to the stone.
    pub(super) fan: FanGeometry,
    /// The illumination an exit direction is judged against, shared by every pose.
    pub(super) lighting: &'a ExitLighting<'a>,
}

impl<'a> TemporalPoseContext<'a> {
    /// The context for the pose `(cam_yaw, cam_pitch)` with the rock samples
    /// ([`SCINT_ROCK_SAMPLES`]), the definition of the figure.
    pub(super) fn new(
        stone: StoneArena<'a>,
        nd: f32,
        cam_yaw: f32,
        cam_pitch: f32,
        fan: FanGeometry,
        lighting: &'a ExitLighting<'a>,
    ) -> Self {
        let base = camera_view_basis(cam_yaw, cam_pitch);
        let bases = SCINT_ROCK_SAMPLES.map(|sample| rock_basis(base, sample));
        Self {
            stone,
            nd,
            bases,
            fan,
            lighting,
        }
    }

    /// The context for the pose with the OLD yaw samples, for the calibration pass only.
    fn new_yaw(
        stone: StoneArena<'a>,
        nd: f32,
        cam_yaw: f32,
        cam_pitch: f32,
        fan: FanGeometry,
        lighting: &'a ExitLighting<'a>,
    ) -> Self {
        let bases = SCINT_TEMPORAL_YAW_OFFSETS_DEG
            .map(|offset_deg| camera_view_basis(cam_yaw + offset_deg.to_radians(), cam_pitch));
        Self {
            stone,
            nd,
            bases,
            fan,
            lighting,
        }
    }
}

/// Fires one non-jittered ray at grid cell `(u, v)` and reports whether it is visibly returned.
///
/// The ray is fired from the pose `bases[offset_index]` (screen space `[-1, 1]`) and refracts
/// at the d-line only (`ray_is_visibly_returned`). Each sample is independent of the main grid
/// loop: the question is whether the same cell's return flips as the view rocks, so no F/C
/// companion trace is needed.
///
/// Odd sample counts (see [`SCINT_ROCK_SAMPLES`]) keep the variance below its continuous
/// maximum 0.25: an even count lets a cell that flips exactly half the time reach 0.25, while 5
/// samples reach at most 0.24 (2 or 3 of 5).
///
/// Returns the returned WEIGHT of the cell's ray: `1.0` or `0.0` for an isotropic stone; an
/// anisotropic one traces both eigenmodes (see [`super::birefringent`]) and returns `0.5` per
/// visibly returned mode, so the cell's flicker is measured on the weights.
#[must_use]
fn cell_returned_at_pose(ctx: &TemporalPoseContext, offset_index: usize, u: f32, v: f32) -> f32 {
    let (forward, right, up) = ctx.bases[offset_index];
    let ray = Ray {
        origin: ctx.fan.origin(forward, right, up, u, v),
        dir: forward,
    };
    let Some(hit_rec) = ctx.stone.intersect(ray) else {
        return 0.0;
    };
    let hit_point = ray.origin + hit_rec.t * ray.dir;
    let n_entry = hit_rec.normal;
    let cos_i = (-ray.dir).dot(n_entry).clamp(0.0, 1.0);

    let entry = EntryRay {
        point: hit_point,
        dir: ray.dir,
        normal: n_entry,
        cos_i,
        facet: hit_rec.facet_idx,
    };
    if ctx.stone.modes.is_some() {
        return Mode::BOTH
            .map(
                |mode| match trace_mode(entry, ctx.stone, Line::D, mode, ctx.nd, None) {
                    RayFate::ExitedUpward(exit)
                        if ray_is_visibly_returned(exit.dir, forward, ctx.lighting) =>
                    {
                        MODE_WEIGHT
                    }
                    _ => 0.0,
                },
            )
            .iter()
            .sum();
    }
    match trace_entry(entry, ctx.stone, ctx.nd, None) {
        RayFate::ExitedUpward(exit) if ray_is_visibly_returned(exit.dir, forward, ctx.lighting) => {
            1.0
        }
        _ => 0.0,
    }
}

/// Scintillation TEMPORAL contribution of one grid cell `(u, v)`: how much its returned weight
/// changes as the view rocks through [`SCINT_ROCK_SAMPLES`].
///
/// Computed via independent single-ray samples (see `cell_returned_at_pose`), reduced to the
/// variance of the returned weights over the samples, `mean(w^2) - mean(w)^2`: 0 when the cell
/// never changes (bright, dark, or one eigenmode steadily returned), up to 0.24 when it flips
/// between all and nothing close to half the time. For an isotropic stone every weight is 0 or
/// 1, so `w^2 = w` and this is the Bernoulli variance `p * (1 - p)` of the returned fraction
/// `p`, bit for bit.
#[must_use]
pub(super) fn cell_temporal_variance(ctx: &TemporalPoseContext, u: f32, v: f32) -> f32 {
    let mut returned = 0.0f32;
    let mut returned_sq = 0.0f32;
    for offset_index in 0..ctx.bases.len() {
        let weight = cell_returned_at_pose(ctx, offset_index, u, v);
        returned += weight;
        returned_sq += weight * weight;
    }
    let mean = returned / ctx.bases.len() as f32;
    let mean_sq = returned_sq / ctx.bases.len() as f32;
    // A steady fractional weight can round a hair below zero.
    (mean_sq - mean * mean).max(0.0)
}

/// Scintillation SPATIAL term: the contrast of the per-cell light-return fraction, as a 0-100
/// percentage.
///
/// The contrast is the coefficient of variation (std-dev / mean) across the 18x18 grid. CV = 0
/// means no contrast, no sparkle. CV often exceeds 1.0 for sparse bright cells, so it is
/// squashed rather than clamped: a linear `cv * 100` clamp saturates at 100 for most stones (19 of
/// 26 material/cut combinations measured).
///
/// The squash `cv / (1 + cv)` is a monotone map from [0, inf) onto [0, 1). A stone with no
/// visited cells reports 0.
#[must_use]
pub(super) fn spatial_scintillation_pct(
    cell_fraction_sum: f32,
    cell_fraction_sum_sq: f32,
    cell_count: u32,
) -> f32 {
    if cell_count == 0 {
        return 0.0;
    }
    let mean_frac = cell_fraction_sum / cell_count as f32;
    if mean_frac <= 1e-4 {
        return 0.0;
    }
    let variance = (cell_fraction_sum_sq / cell_count as f32 - mean_frac * mean_frac).max(0.0);
    let std_dev = variance.sqrt();
    let coefficient_of_variation = std_dev / mean_frac;
    (coefficient_of_variation / (1.0 + coefficient_of_variation) * 100.0).clamp(0.0, 100.0)
}

/// Scintillation TEMPORAL term: the mean per-cell variance of the returned weights
/// ([`cell_temporal_variance`]) across the same visited-cell set as the spatial term.
///
/// It is normalized by its own achievable maximum (0.24, not the continuous 0.25 -- see
/// `cell_returned_at_pose`) into a 0-100 percentage. Needs no separate saturating squash: it is
/// bounded by construction, and averaging many cells makes the whole grid landing on that
/// per-cell ceiling simultaneously vanishingly unlikely in practice.
#[must_use]
pub(super) fn temporal_scintillation_pct(temporal_variance_sum: f32, cell_count: u32) -> f32 {
    if cell_count == 0 {
        return 0.0;
    }
    ((temporal_variance_sum / cell_count as f32) / 0.24 * 100.0).clamp(0.0, 100.0)
}

/// Combines the Scintillation spatial and temporal terms (both already 0-100 percentages)
/// into the final displayed `scintillation_pct`.
///
/// Scintillation needs both: a static bright/dark pattern is not sparkle, and uniform flicker
/// has nothing to flicker between. The 60/40 weights favour the spatial term, which has the
/// larger sample (5 sub-aperture rays x 18x18 grid); the temporal term takes 5 single-ray
/// samples per cell to keep the cost down.
#[must_use]
pub(super) fn combine_scintillation_pct(spatial_pct: f32, temporal_pct: f32) -> f32 {
    (SCINT_TEMPORAL_WEIGHT * temporal_pct + SCINT_SPATIAL_WEIGHT * spatial_pct).clamp(0.0, 100.0)
}

/// The OLD (yaw) and the NEW (rock) temporal percentages of one pose, over the visited cells
/// of the main grid pass.
///
/// A cell is visited when one of the five sub-aperture rays of the main pass hits the stone,
/// and the cells are summed in the main pass's order, so the rock value equals the temporal
/// term inside `GemOpticalMetrics::scintillation_pct` bit for bit. Returns `(yaw_pct,
/// rock_pct)`; both 0 when no cell is visited.
#[must_use]
fn temporal_pcts_yaw_and_rock(
    prepared: &PreparedEval<'_>,
    cam_yaw: f32,
    cam_pitch: f32,
) -> (f32, f32) {
    let (cam_forward, cam_right, cam_up) = camera_view_basis(cam_yaw, cam_pitch);
    let visit = ApertureSampleContext {
        stone: prepared.stone(),
        nd: prepared.nd,
        n_f: prepared.n_f,
        n_c: prepared.n_c,
        cam_forward,
        cam_right,
        cam_up,
        fan: prepared.fan,
        lighting: &prepared.lighting,
        want_fire: false,
    };
    let rock = TemporalPoseContext::new(
        prepared.stone(),
        prepared.nd,
        cam_yaw,
        cam_pitch,
        prepared.fan,
        &prepared.lighting,
    );
    let yaw = TemporalPoseContext::new_yaw(
        prepared.stone(),
        prepared.nd,
        cam_yaw,
        cam_pitch,
        prepared.fan,
        &prepared.lighting,
    );
    let (mut yaw_sum, mut rock_sum, mut cells) = (0.0f32, 0.0f32, 0u32);
    for ix in 0..CALIBRATION_GRID_SIZE {
        for iz in 0..CALIBRATION_GRID_SIZE {
            let u = ((ix as f32 + 0.5) / (CALIBRATION_GRID_SIZE as f32)) * 2.0 - 1.0;
            let v = ((iz as f32 + 0.5) / (CALIBRATION_GRID_SIZE as f32)) * 2.0 - 1.0;
            if v * v + u * u > GRID_DISC_RADIUS_SQ {
                continue;
            }
            let visited = CALIBRATION_APERTURE_SAMPLES
                .iter()
                .any(|&(dx, dz)| classify_aperture_sample(&visit, u, v, dx, dz).is_some());
            if visited {
                yaw_sum += cell_temporal_variance(&yaw, u, v);
                rock_sum += cell_temporal_variance(&rock, u, v);
                cells += 1;
            }
        }
    }
    (
        temporal_scintillation_pct(yaw_sum, cells),
        temporal_scintillation_pct(rock_sum, cells),
    )
}

/// The Scintillation figure with the OLD yaw temporal term, for the calibration sessions only.
///
/// Takes the inputs of `evaluate_gem_optical_metrics_finished` and returns what its
/// `scintillation_pct` would be if the temporal term still turned the view about the vertical
/// axis (offsets of +/-1.5 and +/-3 degrees): the spatial term and the weights are the same.
/// For a stone without planes it returns the placeholder the plain entry reports. The
/// calibration lane removes this function with the yaw term; no app calls it.
#[doc(hidden)]
#[must_use]
pub fn scintillation_yaw_term_for_calibration(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> f32 {
    let rock =
        evaluate_gem_optical_metrics_finished(stone, material, cam_yaw, cam_pitch, environment);
    if !rock.fire_and_scintillation_measured {
        return rock.scintillation_pct;
    }
    let Some(prepared) =
        PreparedEval::new_finished(stone.geom, stone.finishes, material, environment)
    else {
        return rock.scintillation_pct;
    };
    let (yaw_pct, rock_pct) = temporal_pcts_yaw_and_rock(&prepared, cam_yaw, cam_pitch);
    SCINT_TEMPORAL_WEIGHT
        .mul_add(yaw_pct - rock_pct, rock.scintillation_pct)
        .clamp(0.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
        optics::raytracer::LightingPreset,
    };

    /// The calibration pass takes the yaw-minus-rock difference on the assumption that its rock
    /// value is the temporal term of the main pass, bit for bit.
    #[test]
    fn the_calibration_rock_value_is_the_main_passes_temporal_term() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let prepared =
            PreparedEval::new(StoneGeometry::planes_only(&planes), &material, environment)
                .expect("a stone with planes prepares");
        for (yaw, pitch) in [(0.0, std::f32::consts::FRAC_PI_2), (0.6, 0.45)] {
            let (_, rock_pct) = temporal_pcts_yaw_and_rock(&prepared, yaw, pitch);
            let main_pct = super::super::evaluate::main_pass_temporal_pct(&prepared, yaw, pitch);
            assert_eq!(
                rock_pct.to_bits(),
                main_pct.to_bits(),
                "pose ({yaw}, {pitch})"
            );
        }
    }
}
