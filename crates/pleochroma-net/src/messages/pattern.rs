//! `-> PATTERN_SCORE`: [`PatternScoreRequest`] and its single reply [`PatternScoreResponse`].
//!
//! The final scoring of a Design Paths candidate: the pattern figures of both
//! grids, the tilt profile entries of the run's rating range and the table-up metrics, computed
//! once on a worker from the solved planes and returned whole. The candidate is already solved
//! when it is scored, so the worker needs no design solver.
//!
//! Only compiled under this crate's `render` feature, like [`super::tilt`]: the request embeds
//! [`crate::scene::SceneState`], and the figures and conversions name `pleochroma` types.
//!
//! It follows [`super::tilt`] and [`super::ri_range`]: its own small request/response family
//! rather than a [`super::stream::StreamEvent`] stream, one reply at the end, and an `Error` case
//! that reuses the stream's [`ErrorMsg`] and error codes.
//!
//! # What the request carries
//!
//! `scene.planes`, `scene.tools`, `scene.frosted_planes` (with `scene.girdle_frosted`) and
//! `scene.material` are the stone. Every other field of `scene` is IGNORED and still validated
//! (`validate_scene` stays the one validation path): the scoring runs under the grading tray, not
//! under the scene's lighting. The request names the pattern model it was built for
//! ([`PatternScoreRequest::model_version`]); a worker whose
//! [`pleochroma::color::metrics::PATTERN_MODEL_VERSION`] differs refuses with
//! `UNSUPPORTED_REQUEST`, because figures of another model must never be mixed into one run.
//! The request also names the figure model of the other figures
//! ([`PatternScoreRequest::figure_model_version`]), refused the same way. The two numbers are
//! separate and are never compared with each other.
//!
//! # What the reply carries
//!
//! A [`PatternScoreResult`]: the figures of both grids, the dark-pocket share, the table-up
//! metrics and a [`TiltWindowEntries`], the profile entries of the rated range only. A
//! `pleochroma::color::metrics::TiltWindow` holds four full 181-point profiles of which only the
//! entries inside the range are measured, so the wire struct carries just those entries and
//! converts from and to a `TiltWindow`.

use crate::{
    messages::{
        ErrorMsg,
        tilt::{TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS, figure_model_mismatch},
    },
    scene::SceneState,
};
use pleochroma::{
    color::metrics::{
        ActiveEnergy, AsetAreaShares, AxisProfile, FIGURE_MODEL_VERSION, FaceAppearance,
        GemOpticalMetrics, HeadLadder, LightBudget, PATTERN_MODEL_VERSION, PatternFigures,
        PatternRequest, RegionFigures, TiltWindow,
    },
    observation::{ObservationStatus, ObservationValue},
};
use serde::{Deserialize, Serialize};

/// The widest tilt range, in degrees from table-up, a [`TiltWindowEntries`] may carry.
pub const MAX_WINDOW_TILT_DEG: u16 = 90;

/// The index of the table-up entry in a 181-point profile.
const TABLE_UP_INDEX: usize = TILT_CURVE_POINTS_PER_AXIS / 2;

/// The fewest cells across the face a request may ask for.
pub const MIN_PATTERN_GRID: u16 = 8;

/// The most cells across the face a request may ask for.
pub const MAX_PATTERN_GRID: u16 = 128;

/// The largest rock angle, in degrees, a request may ask for.
pub const MAX_PATTERN_ROCK_DEG: f32 = 89.0;

/// The largest stone azimuth, in degrees and in either sign, a rock axis may name.
pub const MAX_PATTERN_AXIS_DEG: f32 = 360.0;

/// Rounding slack, in L* units, a reply's region lightness may lie outside 0 to 100.
const LIGHTNESS_SLACK: f32 = 0.5;

/// The most poses the dark-pocket rule may require.
pub const MAX_DARK_POCKET_MIN_POSES: u8 = 64;

/// `-> PATTERN_SCORE`: a request to score one solved candidate.
///
/// See the module doc comment for which fields of `scene` count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternScoreRequest {
    /// Client-chosen identifier echoed in the reply.
    pub request_id: u32,
    /// The candidate's stone and material (see the module doc comment).
    pub scene: SceneState,
    /// `PATTERN_MODEL_VERSION` of the sender. The worker answers `UNSUPPORTED_REQUEST` when its
    /// own differs.
    pub model_version: u32,
    /// The sender's figure model (`pleochroma::color::metrics::FIGURE_MODEL_VERSION`), the
    /// model of the table-up metrics and the tilt window it expects. The worker answers
    /// `UNSUPPORTED_REQUEST` when it runs another.
    pub figure_model_version: u32,
    /// The run's tilt rating range in degrees from table-up, at most [`MAX_WINDOW_TILT_DEG`].
    /// The reply carries the profile entries of this range.
    pub tilt_rating_range_deg: u16,
    /// The pattern request of the first grid (the reported stack).
    pub rock: PatternRequest,
    /// The pattern request of the second grid (the reported stack on the shifted grid).
    pub second: PatternRequest,
    /// How many poses of the first grid a cell must be dark in for the dark-pocket figure.
    pub dark_pocket_min_poses: u8,
}

impl PatternScoreRequest {
    /// Checks the two model numbers against this build: the pattern model and `figure_model`,
    /// the figure model this build runs.
    ///
    /// # Errors
    ///
    /// A sentence naming the first number that differs, the pattern model first.
    pub fn validate_versions(&self, figure_model: u32) -> Result<(), String> {
        if self.model_version != PATTERN_MODEL_VERSION {
            return Err(format!(
                "the request is for pattern model {}, this build runs model {PATTERN_MODEL_VERSION}",
                self.model_version
            ));
        }
        figure_model_mismatch(self.figure_model_version, figure_model).map_or(Ok(()), Err)
    }

    /// Checks what a peer chose, apart from the scene: both model numbers, the range, both
    /// pattern requests and the dark-pocket rule.
    ///
    /// What the wire accepts of a [`PatternRequest`]: `grid` from [`MIN_PATTERN_GRID`] to
    /// [`MAX_PATTERN_GRID`]; every `rock_deg` from 0 to [`MAX_PATTERN_ROCK_DEG`] (89), so a
    /// negative angle is refused, though the core type reads one as an unused slot; every
    /// `rock_axes_deg` within +/-[`MAX_PATTERN_AXIS_DEG`] (360); all of them finite.
    ///
    /// # Errors
    ///
    /// A sentence naming the first rule the request breaks.
    pub fn validate_fields(&self) -> Result<(), String> {
        self.validate_versions(FIGURE_MODEL_VERSION)?;
        if self.tilt_rating_range_deg > MAX_WINDOW_TILT_DEG {
            return Err(format!(
                "the tilt rating range {} is above {MAX_WINDOW_TILT_DEG} degrees",
                self.tilt_rating_range_deg
            ));
        }
        validate_pattern_request("rock", &self.rock)?;
        validate_pattern_request("second", &self.second)?;
        if self.dark_pocket_min_poses > MAX_DARK_POCKET_MIN_POSES {
            return Err(format!(
                "dark_pocket_min_poses {} is above {MAX_DARK_POCKET_MIN_POSES}",
                self.dark_pocket_min_poses
            ));
        }
        Ok(())
    }
}

/// Checks one [`PatternRequest`] of a peer: a grid within its limits, rock angles in
/// `0..=MAX_PATTERN_ROCK_DEG` (a negative angle is refused) and rock axes within
/// +/-`MAX_PATTERN_AXIS_DEG`.
fn validate_pattern_request(name: &str, request: &PatternRequest) -> Result<(), String> {
    if !(MIN_PATTERN_GRID..=MAX_PATTERN_GRID).contains(&request.grid) {
        return Err(format!(
            "the {name} grid {} is outside {MIN_PATTERN_GRID} to {MAX_PATTERN_GRID} cells",
            request.grid
        ));
    }
    // A slot of zero is unused and the stack counts only angles above zero, so a negative angle
    // is not a request any sender makes; it is refused instead of silently dropping a slot.
    if request
        .rock_deg
        .iter()
        .any(|angle| !(0.0..=MAX_PATTERN_ROCK_DEG).contains(angle))
    {
        return Err(format!(
            "the {name} rock angles must be between 0 and {MAX_PATTERN_ROCK_DEG} degrees"
        ));
    }
    if request
        .rock_axes_deg
        .iter()
        .any(|axis| !(-MAX_PATTERN_AXIS_DEG..=MAX_PATTERN_AXIS_DEG).contains(axis))
    {
        return Err(format!(
            "the {name} rock axes must be between -{MAX_PATTERN_AXIS_DEG} and \
             {MAX_PATTERN_AXIS_DEG} degrees"
        ));
    }
    Ok(())
}

/// Whether every value is finite.
fn all_finite(values: &[f32]) -> bool {
    values.iter().copied().all(f32::is_finite)
}

/// Whether every figure of one region is finite.
fn region_is_finite(region: &RegionFigures) -> bool {
    all_finite(&[
        region.lit_pct,
        region.observer_pct,
        region.dark_pct,
        region.zone_evenness,
        region.static_pct,
        region.flip_pct,
        region.grain_pct,
        region.edge_pct,
        region.direction_spread_deg,
        region.overhead_contrast,
    ]) && all_finite(&region.zone_pct)
}

/// Whether every figure of a [`PatternFigures`] is finite.
fn figures_are_finite(figures: &PatternFigures) -> bool {
    [&figures.center, &figures.mid, &figures.rim, &figures.face]
        .into_iter()
        .all(region_is_finite)
}

/// The ASET zone shares of the table-up pose, as the wire carries them.
///
/// Mirrors `pleochroma::color::metrics::AsetAreaShares`, which has no codec of its own.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TableUpAset {
    /// Red zone share, percent.
    pub red_pct: f32,
    /// Green zone share, percent.
    pub green_pct: f32,
    /// Blue zone share, percent.
    pub blue_pct: f32,
    /// Light that left through the pavilion, percent.
    pub leak_pct: f32,
    /// Light with no exit within the bounce budget, or that left sideways, percent.
    pub lost_pct: f32,
    /// The pattern Contrast, 0 to 100.
    pub contrast: f32,
}

impl From<AsetAreaShares> for TableUpAset {
    fn from(shares: AsetAreaShares) -> Self {
        Self {
            red_pct: shares.red_pct,
            green_pct: shares.green_pct,
            blue_pct: shares.blue_pct,
            leak_pct: shares.leak_pct,
            lost_pct: shares.lost_pct,
            contrast: shares.contrast,
        }
    }
}

impl From<TableUpAset> for AsetAreaShares {
    fn from(shares: TableUpAset) -> Self {
        Self {
            red_pct: shares.red_pct,
            green_pct: shares.green_pct,
            blue_pct: shares.blue_pct,
            leak_pct: shares.leak_pct,
            lost_pct: shares.lost_pct,
            contrast: shares.contrast,
        }
    }
}

/// The table-up metrics of the candidate, as the wire carries them.
///
/// Mirrors `pleochroma::color::metrics::GemOpticalMetrics`, which has no codec of its own. A
/// figure group that was not measured is absent, never zero. Of `status` only `measured`
/// travels: a measured result reads back as measured, any other one without a status.
/// `fire_measured`
/// does not travel either: Fire reads as measured only where Fire and Scintillation both are.
/// `fire_unpaired_pct`, `fire_spread_deg` and `rock_difference` are not sent, and a result
/// read from the wire has none.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TableUpMetrics {
    /// Brilliance, percent.
    pub brilliance_pct: f32,
    /// Fire index.
    pub fire_index: f32,
    /// Scintillation, 0 to 100.
    pub scintillation_pct: f32,
    /// Windowing, percent.
    pub windowing_pct: f32,
    /// Extinction, percent.
    pub extinction_pct: f32,
    /// Doubling of an anisotropic stone, in arc-minutes.
    pub doubling_arcmin: f32,
    /// The ASET zone shares, when the pass traced them.
    pub aset: Option<TableUpAset>,
    /// `true` when the figures come from a trace of the stone.
    pub measured: bool,
    /// `true` when `fire_index` and `scintillation_pct` were computed.
    pub fire_and_scintillation_measured: bool,
    /// Brilliance, Glare, Brightness and head shadow of the pose.
    pub active_energy: Option<ActiveEnergy>,
    /// Where all the light of the pose goes.
    pub budget: Option<LightBudget>,
    /// The lit, window and extinct shares of the face.
    pub appearance: Option<FaceAppearance>,
    /// Brilliance and Glare at the head angles of the ladder, and the comparison skies.
    pub ladder: Option<HeadLadder>,
}

impl From<GemOpticalMetrics> for TableUpMetrics {
    fn from(metrics: GemOpticalMetrics) -> Self {
        Self {
            brilliance_pct: metrics.brilliance_pct,
            fire_index: metrics.fire_index,
            scintillation_pct: metrics.scintillation_pct,
            windowing_pct: metrics.windowing_pct,
            extinction_pct: metrics.extinction_pct,
            doubling_arcmin: metrics.doubling_arcmin,
            aset: metrics.aset.map(TableUpAset::from),
            measured: metrics.measured,
            fire_and_scintillation_measured: metrics.fire_and_scintillation_measured,
            active_energy: metrics.active_energy,
            budget: metrics.budget,
            appearance: metrics.appearance,
            ladder: metrics.ladder,
        }
    }
}

impl From<TableUpMetrics> for GemOpticalMetrics {
    fn from(metrics: TableUpMetrics) -> Self {
        Self {
            brilliance_pct: metrics.brilliance_pct,
            fire_index: metrics.fire_index,
            scintillation_pct: metrics.scintillation_pct,
            windowing_pct: metrics.windowing_pct,
            extinction_pct: metrics.extinction_pct,
            doubling_arcmin: metrics.doubling_arcmin,
            aset: metrics.aset.map(AsetAreaShares::from),
            measured: metrics.measured,
            fire_and_scintillation_measured: metrics.fire_and_scintillation_measured,
            fire_measured: metrics.fire_and_scintillation_measured,
            fire_unpaired_pct: None,
            fire_spread_deg: None,
            rock_difference: None,
            status: metrics.measured.then_some(ObservationStatus::Measured),
            active_energy: metrics.active_energy,
            budget: metrics.budget,
            appearance: metrics.appearance,
            ladder: metrics.ladder,
        }
    }
}

impl TableUpMetrics {
    /// Checks the four figure groups: every value of a group that is there is finite, and a
    /// measured pose has all four.
    fn validate_groups(&self) -> Result<(), String> {
        let groups = [
            ("active energy", self.active_energy.map(|g| g.is_finite())),
            ("light budget", self.budget.map(|g| g.is_finite())),
            ("area classes", self.appearance.map(|g| g.is_finite())),
            ("head ladder", self.ladder.map(|g| g.is_finite())),
        ];
        for (name, finite) in groups {
            match finite {
                Some(false) => return Err(format!("the reply holds a non-finite {name}")),
                None if self.measured => {
                    return Err(format!("the reply holds no {name} for a measured pose"));
                }
                Some(true) | None => {}
            }
        }
        Ok(())
    }

    /// Whether every single figure and zone share is finite; the four groups are checked by
    /// [`PatternScoreResult::validate_for`].
    #[must_use]
    pub fn is_finite(&self) -> bool {
        all_finite(&[
            self.brilliance_pct,
            self.fire_index,
            self.scintillation_pct,
            self.windowing_pct,
            self.extinction_pct,
            self.doubling_arcmin,
        ]) && self.aset.is_none_or(|aset| {
            all_finite(&[
                aset.red_pct,
                aset.green_pct,
                aset.blue_pct,
                aset.leak_pct,
                aset.lost_pct,
                aset.contrast,
            ])
        })
    }
}

/// One axis of a [`TiltWindowEntries`]: the three curves, entries inside the range only.
///
/// Each curve holds `2 * max_tilt_deg + 1` points, the tilts from `-max_tilt_deg` to
/// `+max_tilt_deg` in one-degree steps; the middle point is table-up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxisWindowEntries {
    /// `false` when the stone had no planes and the curves are placeholders.
    pub measured: bool,
    /// Brilliance percentage per tilt sample.
    pub brilliance: Vec<f32>,
    /// Extinction percentage per tilt sample.
    pub extinction: Vec<f32>,
    /// Windowing percentage per tilt sample.
    pub windowing: Vec<f32>,
}

/// The profile entries of a tilt window, the range and per axis the entries inside it.
///
/// Axis `k` holds the sweep at `PROFILE_AZIMUTHS_DEG[k]`. Converts from and to a
/// `pleochroma::color::metrics::TiltWindow`, whose entries outside the range are `0.0`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TiltWindowEntries {
    /// The range in degrees from table-up, at most [`MAX_WINDOW_TILT_DEG`].
    pub max_tilt_deg: u16,
    /// The four axes, in the order of `PROFILE_AZIMUTHS_DEG`.
    pub axes: Vec<AxisWindowEntries>,
}

/// The indices of a 181-point profile that lie inside a range of `max_tilt_deg`.
fn entry_range(max_tilt_deg: u16) -> std::ops::RangeInclusive<usize> {
    let reach = usize::from(max_tilt_deg);
    (TABLE_UP_INDEX - reach)..=(TABLE_UP_INDEX + reach)
}

impl TiltWindowEntries {
    /// How many points each curve of a window of `max_tilt_deg` holds.
    #[must_use]
    pub fn entries_per_curve(max_tilt_deg: u16) -> usize {
        2 * usize::from(max_tilt_deg) + 1
    }

    /// Checks what a peer chose: the range, four axes, and on each axis three finite curves of
    /// exactly [`Self::entries_per_curve`] points.
    ///
    /// # Errors
    ///
    /// A sentence naming the first axis and curve that break a rule.
    pub fn validate(&self) -> Result<(), String> {
        if self.max_tilt_deg > MAX_WINDOW_TILT_DEG {
            return Err(format!(
                "the window range {} is above {MAX_WINDOW_TILT_DEG} degrees",
                self.max_tilt_deg
            ));
        }
        if self.axes.len() != TILT_CURVE_AXIS_COUNT {
            return Err(format!(
                "the window has {} axes, not {TILT_CURVE_AXIS_COUNT}",
                self.axes.len()
            ));
        }
        let expected = Self::entries_per_curve(self.max_tilt_deg);
        for (index, axis) in self.axes.iter().enumerate() {
            for (name, curve) in [
                ("brilliance", &axis.brilliance),
                ("extinction", &axis.extinction),
                ("windowing", &axis.windowing),
            ] {
                if curve.len() != expected {
                    return Err(format!(
                        "axis {index}: the {name} curve has {} points, not {expected}",
                        curve.len()
                    ));
                }
                if !all_finite(curve) {
                    return Err(format!(
                        "axis {index}: the {name} curve holds a non-finite value"
                    ));
                }
            }
        }
        Ok(())
    }
}

impl From<&TiltWindow> for TiltWindowEntries {
    /// Keeps the entries with `|tilt| <= max_tilt_deg` of every axis and drops the rest, which
    /// are never read.
    fn from(window: &TiltWindow) -> Self {
        let max_tilt_deg = window.max_tilt_deg.min(MAX_WINDOW_TILT_DEG);
        let range = entry_range(max_tilt_deg);
        let axes = window
            .axes
            .iter()
            .map(|axis| AxisWindowEntries {
                measured: axis.measured,
                brilliance: axis.brilliance[range.clone()].to_vec(),
                extinction: axis.extinction[range.clone()].to_vec(),
                windowing: axis.windowing[range.clone()].to_vec(),
            })
            .collect();
        Self { max_tilt_deg, axes }
    }
}

impl TryFrom<&TiltWindowEntries> for TiltWindow {
    type Error = String;

    /// Puts the entries back at their tilts; the entries outside the range are `0.0`, as the
    /// window functions of `pleochroma` expect. Checks the entries first.
    fn try_from(entries: &TiltWindowEntries) -> Result<Self, Self::Error> {
        entries.validate()?;
        let range = entry_range(entries.max_tilt_deg);
        let axes = entries
            .axes
            .iter()
            .map(|axis| {
                let mut profile = AxisProfile {
                    brilliance: [0.0; TILT_CURVE_POINTS_PER_AXIS],
                    extinction: [0.0; TILT_CURVE_POINTS_PER_AXIS],
                    windowing: [0.0; TILT_CURVE_POINTS_PER_AXIS],
                    measured: axis.measured,
                    // A tilt window has no extras.
                    extras: None,
                };
                profile.brilliance[range.clone()].copy_from_slice(&axis.brilliance);
                profile.extinction[range.clone()].copy_from_slice(&axis.extinction);
                profile.windowing[range.clone()].copy_from_slice(&axis.windowing);
                profile
            })
            .collect();
        Ok(Self {
            max_tilt_deg: entries.max_tilt_deg,
            axes,
        })
    }
}

/// A completed [`PatternScoreRequest`]: everything the final score of one candidate reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternScoreResult {
    /// Client-chosen identifier echoed in the reply.
    pub request_id: u32,
    /// The `PATTERN_MODEL_VERSION` the worker scored under (equal to the request's).
    pub model_version: u32,
    /// The figures of the first grid.
    pub figures: PatternFigures,
    /// The figures of the second grid.
    pub second_figures: PatternFigures,
    /// The dark-pocket share of the face on the first grid, percent
    /// (`pleochroma::color::metrics::dark_pocket_pct` with the request's pose count).
    pub dark_pocket_pct: f32,
    /// CIELAB lightness L* (0 to 100) of the center, mid and rim regions, which detector S12
    /// reads; `None` for a material that does not absorb.
    pub region_lightness: Option<[f32; 3]>,
    /// The table-up metrics.
    pub table_up: TableUpMetrics,
    /// The profile entries of the request's tilt rating range.
    pub tilt: TiltWindowEntries,
}

impl PatternScoreResult {
    /// Checks a reply against the request it answers: the same id, the same model version, the
    /// same range, finite figures and a well-formed window.
    ///
    /// A reader of a reply calls it before it stores or uses a figure.
    ///
    /// # Errors
    ///
    /// A sentence naming the first rule the reply breaks.
    pub fn validate_for(&self, request: &PatternScoreRequest) -> Result<(), String> {
        if self.request_id != request.request_id {
            return Err(format!(
                "the reply is for request {}, not {}",
                self.request_id, request.request_id
            ));
        }
        if self.model_version != request.model_version {
            return Err(format!(
                "the reply was scored under pattern model {}, not {}",
                self.model_version, request.model_version
            ));
        }
        if self.tilt.max_tilt_deg != request.tilt_rating_range_deg {
            return Err(format!(
                "the reply holds a range of {} degrees, not {}",
                self.tilt.max_tilt_deg, request.tilt_rating_range_deg
            ));
        }
        if !figures_are_finite(&self.figures) || !figures_are_finite(&self.second_figures) {
            return Err("the reply holds a non-finite pattern figure".to_string());
        }
        if let Some(lightness) = self.region_lightness
            && lightness.iter().any(|value| {
                !value.is_finite() || !(-LIGHTNESS_SLACK..=100.0 + LIGHTNESS_SLACK).contains(value)
            })
        {
            return Err("the reply holds a region lightness outside 0 to 100".to_string());
        }
        if !self.dark_pocket_pct.is_finite() || !self.table_up.is_finite() {
            return Err("the reply holds a non-finite metric".to_string());
        }
        self.table_up.validate_groups()?;
        self.tilt.validate()
    }
}

/// `<- PATTERN_SCORE`'s single reply -- see the module doc comment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PatternScoreResponse {
    /// The scoring finished normally. Boxed: the window entries make it far larger than this
    /// enum's other variants.
    Scored(Box<PatternScoreResult>),
    /// A `CANCEL` for this `request_id` was honored before the scoring finished; nothing was
    /// computed. The worker checks for it between stacks.
    Cancelled { request_id: u32 },
    /// The request failed `validate_scene` or [`PatternScoreRequest::validate_fields`], named
    /// another pattern model (`UNSUPPORTED_REQUEST`), or the computation panicked on
    /// pathological (but validation-passing) geometry.
    Error(ErrorMsg),
}

#[cfg(test)]
pub(crate) mod tests;
