//! Optical metrics and tilt curves in the solve Worker.
//!
//! # Same numbers as the desktop
//!
//! - **Current-view metrics** ([`run_metrics_with_map`]) are scored for the pose the viewport
//!   renders: the traced material with its render-time overrides, the camera pose, and the
//!   light. The radiance is the HDR panorama the Worker holds when the request names it
//!   ([`MetricsParams::hdr_id`]), else the lighting preset's rig. A request for a map the
//!   Worker does not hold scores under the preset and says so ([`ScoredUnder`]). The cache
//!   is the shared `MetricsCache`, which keys on the map's contents.
//! - **Tilt curves** ([`run_tilt`]) are the desktop's Tilt Performance sweep: the four
//!   `PROFILE_AZIMUTHS_DEG` axes at 181 points each, under the preset's rig at the current
//!   light. The sweep never uses the HDR map. The material is sized by the stone width and
//!   oriented by the Crystal Axis and Second Axis ([`tilt_material_spec`]). Inclusions and
//!   edge rounding are not applied, so the request's other overrides are dropped.
//!
//! Both apply the facet finishes ([`MetricsParams::finishes`], [`TiltParams::finishes`]): a
//! frosted facet scatters light, so the figures of a frosted stone are a sampled estimate and
//! differ from the polished ones. Ground Fine and Ground Coarse are not finishes and are
//! scored as polished.
//!
//! Neither request carries a design: the caller sends the stone's planes and the settings
//! it renders with (see [`MetricsParams::from_scene`]), and the message's `design_toml` is
//! ignored (send an empty string).
//!
//! # Concave stones
//!
//! Both are scored on the stone with its cutting tools, as on the desktop
//! (`StoneGeometry { planes, tools }`, tools from `Design::tools_for_scoring`). The tools
//! travel with the request ([`SolveRequest::MetricsWithTools`] / `TiltWithTools`, built by
//! [`SolveRequest::metrics`] / [`SolveRequest::tilt`], which keep the planar variants when
//! there are no tools). [`MetricsJob`] / [`TiltJob`] pair the params with the tools for the
//! page's "are these the numbers on screen" comparison.

use std::sync::atomic::Ordering;

use pleochroma::{
    color::metrics::{
        AsetAreaShares, AxisProfile, FinishedStone, GemOpticalMetrics, MetricsCache,
        PROFILE_AZIMUTHS_DEG, SweepProgress, compute_or_reuse_pose_metrics_finished,
        evaluate_all_axes_profiles_stepped_finished_threaded, total_evaluations,
    },
    geometry::{
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::raytracer::{EnvironmentSource, LightingPreset},
    renderer::env_map::{EnvRotation, EnvironmentMap},
};
use pleochroma_cut_core::{
    CANONICAL_LIGHTING_PRESET,
    optimize::{CANONICAL_LIGHT_PITCH, CANONICAL_LIGHT_YAW, canonical_environment},
};
use serde::{Deserialize, Serialize};

use super::{SolveHooks, SolveRequest, SolveResponse};
use crate::scene::{
    FinishSpec, MaterialOverridesSpec, MaterialSpec, PlaneData, SceneSpec, resolve_finishes,
    resolve_scene_material, validate_tools,
};

#[cfg(test)]
mod concave_tests;
#[cfg(test)]
mod hdr_turn_tests;
#[cfg(test)]
mod tests;

/// What a current-view metrics job needs: the stone, the traced material and the pose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricsParams {
    /// The stone's facet planes.
    pub planes: Vec<PlaneData>,
    /// The material, resolved like the render's (overrides included).
    pub material: MaterialSpec,
    /// Camera yaw in radians.
    pub yaw: f32,
    /// Camera pitch in radians.
    pub pitch: f32,
    /// The lighting preset the metrics are scored under (`LightingPreset::index`) when no
    /// map is held for [`Self::hdr_id`].
    pub preset_index: i32,
    /// Light yaw in radians.
    pub light_yaw: f32,
    /// Light pitch in radians.
    pub light_pitch: f32,
    /// The HDR map the metrics are scored under: `Some(id)` means "under the map the
    /// Worker holds with this id" (the viewport is lit by it); `None` means the preset.
    pub hdr_id: Option<u64>,
    /// The facet finishes the pose is scored with. A frosted facet scatters light, so a
    /// frosted stone's figures are not its polished ones.
    pub finishes: FinishSpec,
    /// The HDR map's total yaw in radians at this pose: the map's own turn plus the camera's
    /// yaw when the map follows the camera. `0.0` is the map as loaded; it is ignored when
    /// the metrics are scored under the preset.
    pub hdr_yaw: f32,
}

impl MetricsParams {
    /// The metrics inputs of the frame `spec` renders: its planes, material, camera pose,
    /// lighting preset, light direction, HDR map and facet finishes. Two scenes that differ
    /// only in exposure, size or bounces give equal params, so those changes recompute
    /// nothing; another map (or none), a turn of the map, or a change of the facet finishes
    /// (the frosted-girdle setting, the design's frosted facets), gives different ones, which
    /// is what makes the HUD recompute. The preset and light stay in the params under a map
    /// too: they are what a Worker without that map scores under.
    #[must_use]
    pub fn from_scene(spec: &SceneSpec) -> Self {
        Self {
            planes: spec.planes.clone(),
            material: spec.material.clone(),
            yaw: spec.camera.yaw,
            pitch: spec.camera.pitch,
            preset_index: spec.lighting.preset_index,
            light_yaw: spec.lighting.light_yaw,
            light_pitch: spec.lighting.light_pitch,
            hdr_id: spec.hdr_id,
            finishes: spec.finishes.clone(),
            hdr_yaw: spec.lighting.hdr_yaw_for(spec.camera.yaw),
        }
    }
}

/// What a metrics result was scored under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScoredUnder {
    /// The lighting preset's analytic rig (`LightingPreset::index`), at the job's light
    /// pose.
    Preset(i32),
    /// The HDR map the Worker holds, by the id the page gave it.
    HdrMap(u64),
}

impl ScoredUnder {
    /// The HUD's note on what the numbers were scored under; empty when there is nothing
    /// to add. `asked_map` is whether the request named an HDR map.
    ///
    /// Nothing is said for a request that did not ask for a map: that is the preset the
    /// viewport shows. A request that did and was scored under the map says so; one that
    /// was scored under the preset instead (the Worker holds no such map) says which preset
    /// and that the map is not loaded.
    #[must_use]
    pub fn hud_note(self, asked_map: bool) -> String {
        if !asked_map {
            return String::new();
        }
        match self {
            Self::HdrMap(_) => "Scored under the HDR map".to_string(),
            Self::Preset(index) => format!(
                "Scored under {}, map not loaded",
                LightingPreset::from_index(index).label()
            ),
        }
    }
}

/// What the Tilt dialog says the sweep was scored under: the tilt standard
/// ([`canonical_environment`]), as on the desktop, whatever lighting or HDR map the viewport
/// shows.
#[must_use]
pub const fn tilt_lighting_note() -> &'static str {
    "Scored under the Grading tray with a 16\u{b0} head shadow, as Optimize and the desktop \
     are. Your lighting, light position and HDR map do not change these curves."
}

/// The pose metrics (`GemOpticalMetrics`) as plain data, and what they were scored
/// under.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MetricsResultData {
    /// Percentage of incident rays visibly returned to the observer.
    pub brilliance_pct: f32,
    /// Display-scaled energy-weighted F-line/C-line angular separation.
    pub fire_index: f32,
    /// Combined spatial+temporal light-return contrast, 0-100.
    pub scintillation_pct: f32,
    /// Percentage of incident rays that leaked out through the pavilion.
    pub windowing_pct: f32,
    /// Percentage of incident rays trapped, absorbed, or not visibly returned.
    pub extinction_pct: f32,
    /// The environment these were scored under.
    pub scored_under: ScoredUnder,
    /// The Doubling figure: the mean angular separation, in arc-minutes, between the two
    /// light modes of a birefringent stone (`0` for an isotropic one).
    pub doubling_arcmin: f32,
    /// The Zones (ASET-style) shares and Contrast of the pose; `None` when the pose had no
    /// geometry to trace. Appended last so the older fields keep their wire positions.
    pub aset: Option<AsetSharesData>,
}

/// The Zones (ASET-style) area shares and Contrast of one pose as plain data: the six
/// fields of [`AsetAreaShares`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AsetSharesData {
    /// Red zone, percent of the rays that hit the stone (45 to 75 degrees above the girdle plane).
    pub red_pct: f32,
    /// Green zone, percent (0 to 45 degrees).
    pub green_pct: f32,
    /// Blue zone, percent (75 to 90 degrees).
    pub blue_pct: f32,
    /// Light that left through the pavilion, percent; equals the Windowing figure.
    pub leak_pct: f32,
    /// Light with no exit within the bounce budget, or that left sideways, percent.
    pub lost_pct: f32,
    /// The pattern Contrast, 0 to 100.
    pub contrast: f32,
}

impl AsetSharesData {
    /// `shares` as plain data.
    #[must_use]
    pub const fn from_shares(shares: AsetAreaShares) -> Self {
        Self {
            red_pct: shares.red_pct,
            green_pct: shares.green_pct,
            blue_pct: shares.blue_pct,
            leak_pct: shares.leak_pct,
            lost_pct: shares.lost_pct,
            contrast: shares.contrast,
        }
    }

    /// The shares back as the core's type.
    #[must_use]
    pub const fn to_shares(self) -> AsetAreaShares {
        AsetAreaShares {
            red_pct: self.red_pct,
            green_pct: self.green_pct,
            blue_pct: self.blue_pct,
            leak_pct: self.leak_pct,
            lost_pct: self.lost_pct,
            contrast: self.contrast,
        }
    }
}

impl From<AsetAreaShares> for AsetSharesData {
    fn from(shares: AsetAreaShares) -> Self {
        Self::from_shares(shares)
    }
}

impl From<AsetSharesData> for AsetAreaShares {
    fn from(data: AsetSharesData) -> Self {
        data.to_shares()
    }
}

impl MetricsResultData {
    /// `metrics` as plain data, scored under `scored_under`.
    #[must_use]
    pub const fn new(metrics: GemOpticalMetrics, scored_under: ScoredUnder) -> Self {
        Self {
            brilliance_pct: metrics.brilliance_pct,
            fire_index: metrics.fire_index,
            scintillation_pct: metrics.scintillation_pct,
            windowing_pct: metrics.windowing_pct,
            extinction_pct: metrics.extinction_pct,
            scored_under,
            doubling_arcmin: metrics.doubling_arcmin,
            aset: match metrics.aset {
                Some(shares) => Some(AsetSharesData::from_shares(shares)),
                None => None,
            },
        }
    }
}

/// What a tilt-sweep job needs: the stone, its facet finishes and the material. The light is
/// always the tilt standard ([`canonical_environment`]).
///
/// The camera is not an input (the sweep moves it itself) and the material's render-time
/// overrides are ignored (see the module doc comment), except the stone size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TiltParams {
    /// The stone's facet planes.
    pub planes: Vec<PlaneData>,
    /// The material; only its name, custom list, linked-design part and
    /// `overrides.stone_width_mm` are used.
    pub material: MaterialSpec,
    /// The tilt standard's preset (`LightingPreset::index`): [`TiltParams::from_scene`] always
    /// fills in [`CANONICAL_LIGHTING_PRESET`], and [`run_tilt`] scores under the standard
    /// whatever a request carries. Kept so the request's wire layout stays the same.
    pub preset_index: i32,
    /// The tilt standard's light yaw in radians ([`CANONICAL_LIGHT_YAW`]); see `preset_index`.
    pub light_yaw: f32,
    /// The tilt standard's light pitch in radians ([`CANONICAL_LIGHT_PITCH`]); see
    /// `preset_index`.
    pub light_pitch: f32,
    /// The facet finishes the sweep scores. A frosted facet scatters light, so the curves of
    /// a frosted stone are not its polished ones.
    pub finishes: FinishSpec,
}

impl TiltParams {
    /// The sweep inputs of the frame `spec` renders. The material's render-time overrides are
    /// left at their defaults, since the sweep ignores them, except the stone size and the
    /// crystal orientation ([`tilt_material_spec`]): two scenes that differ only in the
    /// inclusions or edge rounding give equal params, so changing those does not stale the
    /// curves, while a new stone width (which changes the absorption the sweep scores) does, and
    /// so does a new Crystal Axis or Second Axis, and a change of the facet finishes (the
    /// frosted-girdle setting, the design's frosted facets). The scene's lighting is not an
    /// input: the curves are scored under the tilt standard, so a new preset, light position or
    /// HDR map does not stale them.
    #[must_use]
    pub fn from_scene(spec: &SceneSpec) -> Self {
        Self {
            planes: spec.planes.clone(),
            material: tilt_material_spec(&spec.material),
            preset_index: CANONICAL_LIGHTING_PRESET.index(),
            light_yaw: CANONICAL_LIGHT_YAW,
            light_pitch: CANONICAL_LIGHT_PITCH,
            finishes: spec.finishes.clone(),
        }
    }
}

/// A current-view metrics job for a stone with its concave tools.
///
/// It is the wire [`MetricsParams`] plus the tools. The page keys "are these the numbers on
/// screen" on the whole job, so a concave edit that changes only the tools recomputes the HUD.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricsJob {
    /// The stone's planes, material, pose and HDR map.
    pub params: MetricsParams,
    /// The stone's resolved cutting tools in cutting order (empty for a flat stone).
    pub tools: Vec<ToolPrimitive>,
}

impl MetricsJob {
    /// The job of the frame `spec` renders, cut by `tools`.
    #[must_use]
    pub fn from_scene(spec: &SceneSpec, tools: &[ToolPrimitive]) -> Self {
        Self {
            params: MetricsParams::from_scene(spec),
            tools: tools.to_vec(),
        }
    }

    /// The request that carries this job ([`SolveRequest::metrics`]).
    #[must_use]
    pub fn request(&self) -> SolveRequest {
        SolveRequest::metrics(self.params.clone(), &self.tools)
    }
}

/// A tilt-sweep job for a stone with its concave tools: the wire [`TiltParams`] plus the
/// tools. The Tilt dialog marks its curves stale when either changes.
#[derive(Debug, Clone, PartialEq)]
pub struct TiltJob {
    /// The stone's planes, material and light.
    pub params: TiltParams,
    /// The stone's resolved cutting tools in cutting order (empty for a flat stone).
    pub tools: Vec<ToolPrimitive>,
}

impl TiltJob {
    /// The job of the frame `spec` renders, cut by `tools`.
    #[must_use]
    pub fn from_scene(spec: &SceneSpec, tools: &[ToolPrimitive]) -> Self {
        Self {
            params: TiltParams::from_scene(spec),
            tools: tools.to_vec(),
        }
    }

    /// The request that carries this job ([`SolveRequest::tilt`]).
    #[must_use]
    pub fn request(&self) -> SolveRequest {
        SolveRequest::tilt(self.params.clone(), &self.tools)
    }
}

/// The analytic rig a metrics or tilt job is scored under: the preset at the job's light
/// pose. An out-of-range preset index falls back to the default preset, like every other
/// consumer of the index.
const fn job_environment(
    preset_index: i32,
    light_yaw: f32,
    light_pitch: f32,
) -> EnvironmentSource<'static> {
    LightingPreset::from_index(preset_index).studio(1.0, light_yaw, light_pitch)
}

/// One axis of a finished sweep: three curves of 181 points each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TiltAxisData {
    /// The axis' azimuth in degrees (`PROFILE_AZIMUTHS_DEG`).
    pub azimuth_deg: f32,
    /// Brilliance %, 181 points.
    pub brilliance: Vec<f32>,
    /// Extinction %, 181 points.
    pub extinction: Vec<f32>,
    /// Windowing %, 181 points.
    pub windowing: Vec<f32>,
}

impl TiltAxisData {
    fn new(azimuth_deg: f32, profile: &AxisProfile) -> Self {
        Self {
            azimuth_deg,
            brilliance: profile.brilliance.to_vec(),
            extinction: profile.extinction.to_vec(),
            windowing: profile.windowing.to_vec(),
        }
    }

    /// The curves as fixed-size arrays; `None` unless each has exactly 181 points.
    #[must_use]
    pub fn to_profile(&self) -> Option<AxisProfile> {
        Some(AxisProfile {
            brilliance: self.brilliance.as_slice().try_into().ok()?,
            extinction: self.extinction.as_slice().try_into().ok()?,
            windowing: self.windowing.as_slice().try_into().ok()?,
            measured: true,
        })
    }
}

/// A finished tilt sweep: one entry per `PROFILE_AZIMUTHS_DEG` axis, in that order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TiltResultData {
    /// The four axes.
    pub axes: Vec<TiltAxisData>,
}

const fn failed(message: String) -> SolveResponse {
    SolveResponse::AnalysisFailed {
        message,
        missing_anchor: false,
    }
}

/// The planes as the tracer's type, or why there is no stone.
fn stone_planes(data: &[PlaneData]) -> Result<Vec<GpuFacetPlane>, String> {
    if data.is_empty() {
        return Err("the design has no facet planes to measure".to_string());
    }
    Ok(data.iter().copied().map(GpuFacetPlane::from).collect())
}

/// Computes the current-view metrics under the preset's rig, holding no HDR map -- see
/// [`run_metrics_with_map`].
#[must_use]
pub fn run_metrics(cache: &mut Option<MetricsCache>, params: &MetricsParams) -> SolveResponse {
    run_metrics_with_map(cache, params, None)
}

/// Computes the current-view metrics -- see the module doc comment. `cache` is the
/// Worker's `MetricsCache`; a pose it already holds is answered without evaluating.
///
/// `held` is the Worker's decoded HDR map and its id. The metrics are scored under it when
/// `params.hdr_id` names that id; otherwise (no map requested, none held, or another one)
/// under the preset's rig, and the result says which.
#[must_use]
pub fn run_metrics_with_map(
    cache: &mut Option<MetricsCache>,
    params: &MetricsParams,
    held: Option<(u64, &EnvironmentMap)>,
) -> SolveResponse {
    run_metrics_with_geometry(cache, params, held, &[])
}

/// The metrics of the stone with its concave `tools` (the desktop's `display_geometry`
/// stone).
///
/// With no tools this is [`run_metrics_with_map`]. A tool list that does not validate (see
/// `validate_tools`) is an [`SolveResponse::AnalysisFailed`], never a flat answer.
#[must_use]
pub fn run_metrics_with_geometry(
    cache: &mut Option<MetricsCache>,
    params: &MetricsParams,
    held: Option<(u64, &EnvironmentMap)>,
    tools: &[ToolPrimitive],
) -> SolveResponse {
    if let Err(message) = validate_tools(tools) {
        return failed(message);
    }
    let planes = match stone_planes(&params.planes) {
        Ok(planes) => planes,
        Err(message) => return failed(message),
    };
    let material = match resolve_scene_material(&params.material, &planes) {
        Ok(material) => material,
        Err(error) => return failed(error.to_string()),
    };
    // The finishes the render of this stone uses (empty for an all-polished one, which is the
    // plain pose metrics bit for bit); a list longer than the planes is a failed request.
    let finishes = match resolve_finishes(&params.finishes, &planes) {
        Ok(finishes) => finishes,
        Err(error) => return failed(error.to_string()),
    };
    let (environment, scored_under) = match (params.hdr_id, held) {
        (Some(wanted), Some((id, map))) if wanted == id => (
            EnvironmentSource::hdr(map).with_hdr_rotation(EnvRotation::from_yaw(params.hdr_yaw)),
            ScoredUnder::HdrMap(id),
        ),
        _ => (
            job_environment(params.preset_index, params.light_yaw, params.light_pitch),
            ScoredUnder::Preset(params.preset_index),
        ),
    };
    let metrics = compute_or_reuse_pose_metrics_finished(
        cache,
        FinishedStone::new(
            StoneGeometry {
                planes: &planes,
                tools,
            },
            &finishes,
        ),
        &material,
        params.yaw,
        params.pitch,
        environment,
    );
    SolveResponse::Metrics(MetricsResultData::new(metrics, scored_under))
}

/// The material the tilt sweep traces.
///
/// It is the scene's material without its render-time overrides
/// (inclusions, edge rounding), except the stone size (`overrides.stone_width_mm`) and the
/// crystal orientation (the Crystal Axis and the Second Axis). Those two set the colors and
/// the doubling the sweep scores.
#[must_use]
pub fn tilt_material_spec(material: &MaterialSpec) -> MaterialSpec {
    MaterialSpec {
        overrides: MaterialOverridesSpec {
            stone_width_mm: material.overrides.stone_width_mm,
            c_axis_override: material.overrides.c_axis_override,
            c_axis_second: material.overrides.c_axis_second,
            ..MaterialOverridesSpec::default()
        },
        ..material.clone()
    }
}

/// Runs the four-axis tilt sweep -- see the module doc comment.
///
/// `hooks.on_sweep` is called before every evaluation, and a set `hooks.cancel` (checked
/// right after) ends the sweep with [`SolveResponse::Cancelled`].
#[must_use]
pub fn run_tilt(params: &TiltParams, hooks: &SolveHooks<'_>) -> SolveResponse {
    run_tilt_with_geometry(params, hooks, &[], None)
}

/// Geometry-aware tilt with an explicit worker cap for externally governed jobs.
#[must_use]
pub fn run_tilt_with_geometry(
    params: &TiltParams,
    hooks: &SolveHooks<'_>,
    tools: &[ToolPrimitive],
    threads: Option<usize>,
) -> SolveResponse {
    if let Err(message) = validate_tools(tools) {
        return failed(message);
    }
    let planes = match stone_planes(&params.planes) {
        Ok(planes) => planes,
        Err(message) => return failed(message),
    };
    let bare = tilt_material_spec(&params.material);
    let material = match resolve_scene_material(&bare, &planes) {
        Ok(material) => material,
        Err(error) => return failed(error.to_string()),
    };
    // The finishes the render of this stone uses (empty for an all-polished one, which is the
    // plain sweep bit for bit); a list longer than the planes is a failed request.
    let finishes = match resolve_finishes(&params.finishes, &planes) {
        Ok(finishes) => finishes,
        Err(error) => return failed(error.to_string()),
    };
    let swept = evaluate_all_axes_profiles_stepped_finished_threaded(
        FinishedStone::new(
            StoneGeometry {
                planes: &planes,
                tools,
            },
            &finishes,
        ),
        &material,
        // Every tilt curve is scored under the tilt standard, whatever the request carries.
        canonical_environment(),
        threads,
        &mut |progress| {
            (hooks.on_sweep)(progress);
            !hooks.cancel.load(Ordering::Relaxed)
        },
    );
    swept.map_or(SolveResponse::Cancelled, |axes| {
        SolveResponse::TiltCurves(TiltResultData {
            axes: PROFILE_AZIMUTHS_DEG
                .iter()
                .zip(&axes)
                .map(|(&azimuth, profile)| TiltAxisData::new(azimuth, profile))
                .collect(),
        })
    })
}

/// The stage line of a running sweep: `Tilt sweep: axis 2 of 4 (45°) -- 300 of 724 points`.
#[must_use]
pub fn sweep_status(progress: SweepProgress) -> String {
    let azimuth = PROFILE_AZIMUTHS_DEG
        .get(progress.axis)
        .copied()
        .unwrap_or_default();
    format!(
        "Tilt sweep: axis {} of {} ({azimuth:.0}\u{b0}) \u{2014} {} of {} points",
        progress.axis + 1,
        PROFILE_AZIMUTHS_DEG.len(),
        progress.done,
        progress.total
    )
}

/// The completion fraction of a running sweep.
#[must_use]
pub fn sweep_fraction(progress: SweepProgress) -> f32 {
    (progress.done as f32 / total_evaluations().max(1) as f32).clamp(0.0, 1.0)
}
