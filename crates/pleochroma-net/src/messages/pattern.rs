//! `-> PATTERN_SCORE`: [`PatternScoreRequest`] and its single reply [`PatternScoreResponse`].
//!
//! The final scoring of a Design Paths candidate (blueprint 7.4): the pattern figures of both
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
        tilt::{TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS},
    },
    scene::SceneState,
};
use pleochroma::color::metrics::{
    AsetAreaShares, AxisProfile, GemOpticalMetrics, PATTERN_MODEL_VERSION, PatternFigures,
    PatternRequest, RegionFigures, TiltWindow,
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
    /// Checks what a peer chose, apart from the scene: the model version, the range, both
    /// pattern requests and the dark-pocket rule.
    ///
    /// # Errors
    ///
    /// A sentence naming the first rule the request breaks.
    pub fn validate_fields(&self) -> Result<(), String> {
        if self.model_version != PATTERN_MODEL_VERSION {
            return Err(format!(
                "the request is for pattern model {}, this build runs model {PATTERN_MODEL_VERSION}",
                self.model_version
            ));
        }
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

/// Checks one [`PatternRequest`] of a peer: a sane grid and finite angles.
fn validate_pattern_request(name: &str, request: &PatternRequest) -> Result<(), String> {
    if !(MIN_PATTERN_GRID..=MAX_PATTERN_GRID).contains(&request.grid) {
        return Err(format!(
            "the {name} grid {} is outside {MIN_PATTERN_GRID} to {MAX_PATTERN_GRID} cells",
            request.grid
        ));
    }
    if request
        .rock_deg
        .iter()
        .any(|angle| !angle.is_finite() || *angle > MAX_PATTERN_ROCK_DEG)
    {
        return Err(format!(
            "the {name} rock angles must be finite and at most {MAX_PATTERN_ROCK_DEG} degrees"
        ));
    }
    if request.rock_axes_deg.iter().any(|axis| !axis.is_finite()) {
        return Err(format!("the {name} rock axes must be finite"));
    }
    Ok(())
}

/// Whether every value is finite.
fn all_finite(values: &[f32]) -> bool {
    values.iter().all(|value| value.is_finite())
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
/// Mirrors `pleochroma::color::metrics::GemOpticalMetrics`, which has no codec of its own; the
/// conversions in both directions keep every field.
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
        }
    }
}

impl TableUpMetrics {
    /// Whether every figure is finite.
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
mod tests {
    use super::{
        super::codec::{read_message, write_message},
        *,
    };

    fn sample_request() -> PatternScoreRequest {
        PatternScoreRequest {
            request_id: 42,
            scene: crate::messages::test_scene::scene(1, 1),
            model_version: PATTERN_MODEL_VERSION,
            tilt_rating_range_deg: 30,
            rock: PatternRequest::rock(),
            second: PatternRequest::second_grid(),
            dark_pocket_min_poses: 10,
        }
    }

    /// A window whose entries inside the range are distinct and whose others are `0.0`.
    fn sample_window(max_tilt_deg: u16) -> TiltWindow {
        let axes = (0..TILT_CURVE_AXIS_COUNT)
            .map(|axis| {
                let mut profile = AxisProfile {
                    brilliance: [0.0; TILT_CURVE_POINTS_PER_AXIS],
                    extinction: [0.0; TILT_CURVE_POINTS_PER_AXIS],
                    windowing: [0.0; TILT_CURVE_POINTS_PER_AXIS],
                    measured: true,
                };
                let base = f32::from(u16::try_from(axis).unwrap()) * 1000.0;
                for index in entry_range(max_tilt_deg) {
                    let step = f32::from(u16::try_from(index).unwrap());
                    profile.brilliance[index] = base + step;
                    profile.extinction[index] = base + step + 0.25;
                    profile.windowing[index] = base + step + 0.5;
                }
                profile
            })
            .collect();
        TiltWindow { max_tilt_deg, axes }
    }

    fn sample_metrics() -> GemOpticalMetrics {
        GemOpticalMetrics {
            brilliance_pct: 88.5,
            fire_index: 12.25,
            scintillation_pct: 40.0,
            windowing_pct: 4.5,
            extinction_pct: 7.0,
            doubling_arcmin: 0.0,
            aset: Some(AsetAreaShares {
                red_pct: 30.0,
                green_pct: 40.0,
                blue_pct: 10.0,
                leak_pct: 4.5,
                lost_pct: 2.5,
                contrast: 55.0,
            }),
            measured: true,
            fire_and_scintillation_measured: true,
        }
    }

    fn sample_figures(seed: f32) -> PatternFigures {
        let region = |offset: f32| RegionFigures {
            lit_pct: seed + offset,
            observer_pct: 10.0,
            dark_pct: 5.0,
            zone_pct: [30.0, 40.0, 30.0],
            zone_evenness: 0.8,
            static_pct: 12.0,
            flip_pct: 20.0,
            grain_pct: 3.0,
            edge_pct: 25.0,
            direction_spread_deg: 15.0,
            virtual_facets: 9,
            overhead_contrast: 18.0,
        };
        PatternFigures {
            center: region(0.0),
            mid: region(1.0),
            rim: region(2.0),
            face: region(3.0),
        }
    }

    fn sample_result(max_tilt_deg: u16) -> PatternScoreResult {
        PatternScoreResult {
            request_id: 42,
            model_version: PATTERN_MODEL_VERSION,
            figures: sample_figures(50.0),
            second_figures: sample_figures(51.0),
            dark_pocket_pct: 1.5,
            region_lightness: Some([62.0, 48.5, 30.25]),
            table_up: sample_metrics().into(),
            tilt: TiltWindowEntries::from(&sample_window(max_tilt_deg)),
        }
    }

    fn round_trip<T>(value: &T) -> T
    where
        T: Serialize + serde::de::DeserializeOwned,
    {
        let mut buf = Vec::new();
        write_message(&mut buf, value).unwrap();
        read_message(&mut std::io::Cursor::new(buf)).unwrap()
    }

    #[test]
    fn pattern_score_request_round_trips() {
        let request = sample_request();
        assert_eq!(round_trip(&request), request);
        assert_eq!(request.validate_fields(), Ok(()));
    }

    #[test]
    fn pattern_score_response_scored_round_trips() {
        let response = PatternScoreResponse::Scored(Box::new(sample_result(30)));
        assert_eq!(round_trip(&response), response);
    }

    #[test]
    fn region_lightness_round_trips_with_and_without_a_value() {
        let request = sample_request();
        for lightness in [Some([62.0, 48.5, 30.25]), None] {
            let mut result = sample_result(30);
            result.region_lightness = lightness;
            assert_eq!(result.validate_for(&request), Ok(()));
            let response = PatternScoreResponse::Scored(Box::new(result));
            assert_eq!(round_trip(&response), response);
        }
        let mut high = sample_result(30);
        high.region_lightness = Some([50.0, 101.0, 50.0]);
        assert!(high.validate_for(&request).is_err());
        let mut nan = sample_result(30);
        nan.region_lightness = Some([f32::NAN, 50.0, 50.0]);
        assert!(nan.validate_for(&request).is_err());
    }

    #[test]
    fn pattern_score_response_cancelled_and_error_round_trip() {
        let cancelled = PatternScoreResponse::Cancelled { request_id: 7 };
        assert_eq!(round_trip(&cancelled), cancelled);
        let error = PatternScoreResponse::Error(ErrorMsg {
            code: 5,
            message: "pattern model 2 is not run here".to_string(),
            request_id: Some(7),
        });
        assert_eq!(round_trip(&error), error);
    }

    /// Variant order is the wire format: `Scored`, `Cancelled`, `Error`.
    #[test]
    fn the_response_variants_keep_their_indices() {
        let first = |r: &PatternScoreResponse| postcard::to_allocvec(r).unwrap()[0];
        assert_eq!(
            first(&PatternScoreResponse::Scored(Box::new(sample_result(5)))),
            0
        );
        assert_eq!(first(&PatternScoreResponse::Cancelled { request_id: 1 }), 1);
        assert_eq!(
            first(&PatternScoreResponse::Error(ErrorMsg {
                code: 2,
                message: String::new(),
                request_id: None
            })),
            2
        );
    }

    #[test]
    fn a_window_keeps_exactly_the_entries_of_its_range() {
        let window = sample_window(30);
        let entries = TiltWindowEntries::from(&window);
        assert_eq!(entries.max_tilt_deg, 30);
        assert_eq!(entries.axes.len(), TILT_CURVE_AXIS_COUNT);
        for axis in &entries.axes {
            assert_eq!(axis.brilliance.len(), 61);
            assert_eq!(axis.extinction.len(), 61);
            assert_eq!(axis.windowing.len(), 61);
        }
        // The middle entry is table-up, the first is tilt -30.
        assert_eq!(entries.axes[1].brilliance[30], 1000.0 + 90.0);
        assert_eq!(entries.axes[1].brilliance[0], 1000.0 + 60.0);
        assert_eq!(entries.validate(), Ok(()));
    }

    #[test]
    fn a_window_survives_the_wire_and_the_conversions() {
        for max_tilt_deg in [0, 5, 30, 90] {
            let window = sample_window(max_tilt_deg);
            let entries = TiltWindowEntries::from(&window);
            let decoded = round_trip(&entries);
            assert_eq!(decoded, entries);
            assert_eq!(TiltWindow::try_from(&decoded), Ok(window));
        }
    }

    #[test]
    fn a_window_with_a_wrong_shape_is_refused() {
        let ok = TiltWindowEntries::from(&sample_window(30));
        assert_eq!(ok.validate(), Ok(()));

        let mut short = ok.clone();
        short.axes[2].extinction.pop();
        assert!(short.validate().unwrap_err().contains("axis 2"));

        let mut nan = ok.clone();
        nan.axes[0].windowing[5] = f32::NAN;
        assert!(nan.validate().unwrap_err().contains("non-finite"));

        let mut three = ok.clone();
        three.axes.pop();
        assert!(three.validate().unwrap_err().contains("axes"));

        let mut wide = ok;
        wide.max_tilt_deg = 91;
        assert!(wide.validate().is_err());
        assert!(TiltWindow::try_from(&wide).is_err());
    }

    #[test]
    fn the_table_up_metrics_convert_both_ways_without_loss() {
        let metrics = sample_metrics();
        let wire = TableUpMetrics::from(metrics);
        assert_eq!(round_trip(&wire), wire);
        let back = GemOpticalMetrics::from(wire);
        assert_eq!(TableUpMetrics::from(back), wire);
        assert_eq!(back.aset.map(|aset| aset.contrast), Some(55.0));

        let bare = GemOpticalMetrics {
            aset: None,
            ..metrics
        };
        assert_eq!(TableUpMetrics::from(bare).aset, None);
    }

    #[test]
    fn a_request_of_another_model_or_with_bad_numbers_is_refused() {
        let mut other_model = sample_request();
        other_model.model_version = PATTERN_MODEL_VERSION + 1;
        assert!(other_model.validate_fields().unwrap_err().contains("model"));

        let mut wide_range = sample_request();
        wide_range.tilt_rating_range_deg = 91;
        assert!(wide_range.validate_fields().is_err());

        let mut tiny_grid = sample_request();
        tiny_grid.rock.grid = 2;
        assert!(tiny_grid.validate_fields().unwrap_err().contains("rock"));

        let mut huge_grid = sample_request();
        huge_grid.second.grid = 5000;
        assert!(huge_grid.validate_fields().unwrap_err().contains("second"));

        let mut flat_rock = sample_request();
        flat_rock.rock.rock_deg[1] = f32::NAN;
        assert!(flat_rock.validate_fields().is_err());
        flat_rock.rock.rock_deg[1] = 90.0;
        assert!(flat_rock.validate_fields().is_err());

        let mut poses = sample_request();
        poses.dark_pocket_min_poses = 200;
        assert!(poses.validate_fields().is_err());
    }

    #[test]
    fn a_reply_is_checked_against_its_request() {
        let request = sample_request();
        assert_eq!(sample_result(30).validate_for(&request), Ok(()));

        let mut other_id = sample_result(30);
        other_id.request_id = 43;
        assert!(other_id.validate_for(&request).unwrap_err().contains("43"));

        let mut other_model = sample_result(30);
        other_model.model_version += 1;
        assert!(other_model.validate_for(&request).is_err());

        assert!(
            sample_result(20)
                .validate_for(&request)
                .unwrap_err()
                .contains("range")
        );

        let mut bad_figure = sample_result(30);
        bad_figure.second_figures.rim.edge_pct = f32::INFINITY;
        assert!(bad_figure.validate_for(&request).is_err());

        let mut bad_pocket = sample_result(30);
        bad_pocket.dark_pocket_pct = f32::NAN;
        assert!(bad_pocket.validate_for(&request).is_err());

        let mut bad_table_up = sample_result(30);
        bad_table_up.table_up.brilliance_pct = f32::NAN;
        assert!(bad_table_up.validate_for(&request).is_err());
    }
}
