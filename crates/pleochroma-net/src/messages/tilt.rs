//! `-> TILT_CURVES`: [`TiltCurvesRequest`] and its single reply [`TiltCurvesResponse`].
//!
//! A design's full tilt-performance sweep (brilliance/extinction/windowing across 4
//! axes, 181 points each), computed once and returned whole.
//!
//! Only compiled under this crate's `render` feature -- [`TiltCurvesRequest`] embeds
//! [`crate::scene::SceneState`], gated the same way `RenderRequest` is.
//!
//! Its own small request/response family rather than a [`super::stream::StreamEvent`]
//! stream: a `TiltCurvesRequest` produces exactly one reply, 8,688 bytes, at the end, so
//! there is nothing progressive to stream. [`TiltCurvesResponse`] mirrors
//! [`crate::library::LibraryResponse`]'s plain-enum shape instead, and its `Error` case
//! reuses the stream's [`ErrorMsg`] and error codes rather than a second failure vocabulary.

use crate::{messages::ErrorMsg, scene::SceneState};
use serde::{Deserialize, Serialize};

/// Sample points per axis in a [`TiltCurvesResponse`]'s curves.
///
/// Index `i` holds the value at tilt-away-from-table-up `(i - 90)` degrees: index 90 is
/// table-up (tilt 0), indices 0/180 are the edge-on extremes at tilt -90/+90.
///
/// Pinned independently of `pleochroma`'s and `pleochroma_vault`'s own copies of this
/// constant, keeping wire shapes independent of any one crate's internal representation
/// (`apps/pleochroma-worker` maps between them); a drift shows up as disagreeing
/// constants rather than a silent shared change.
pub const TILT_CURVE_POINTS_PER_AXIS: usize = 181;

/// Axes per [`TiltCurvesResponse`].
///
/// Matches
/// `pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG`'s length (`[0.0, 45.0, 90.0,
/// 135.0]`); see [`TILT_CURVE_POINTS_PER_AXIS`] for why this crate pins its own copy.
pub const TILT_CURVE_AXIS_COUNT: usize = 4;

/// One axis's three tilt sweeps, each already a 0..100-scale percentage.
///
/// Matches `pleochroma::color::metrics::evaluate_full_axis_profile_at_azimuth`'s return
/// convention (`(brilliance_pct, extinction_pct, windowing_pct)`).
///
/// Stored as `Vec<f32>`, not `[f32; TILT_CURVE_POINTS_PER_AXIS]`, since serde's array
/// impls stop at length 32. Logically still exactly [`TILT_CURVE_POINTS_PER_AXIS`]
/// points per curve -- [`Self::from_arrays`] converts from the fixed-size array form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxisTiltCurves {
    /// Brilliance percentage per tilt sample.
    pub brilliance_pct: Vec<f32>,
    /// Extinction percentage per tilt sample.
    pub extinction_pct: Vec<f32>,
    /// Windowing percentage per tilt sample.
    pub windowing_pct: Vec<f32>,
}

impl AxisTiltCurves {
    /// Builds one axis's curves from the fixed-size arrays
    /// `pleochroma::color::metrics::evaluate_full_axis_profile_at_azimuth` returns.
    #[must_use]
    pub fn from_arrays(
        brilliance_pct: [f32; TILT_CURVE_POINTS_PER_AXIS],
        extinction_pct: [f32; TILT_CURVE_POINTS_PER_AXIS],
        windowing_pct: [f32; TILT_CURVE_POINTS_PER_AXIS],
    ) -> Self {
        Self {
            brilliance_pct: brilliance_pct.to_vec(),
            extinction_pct: extinction_pct.to_vec(),
            windowing_pct: windowing_pct.to_vec(),
        }
    }

    /// Checks what a peer chose: every curve has exactly [`TILT_CURVE_POINTS_PER_AXIS`] points
    /// and every point is finite.
    ///
    /// # Errors
    ///
    /// A sentence naming the first curve that breaks a rule.
    pub fn validate(&self) -> Result<(), String> {
        for (name, curve) in [
            ("brilliance", &self.brilliance_pct),
            ("extinction", &self.extinction_pct),
            ("windowing", &self.windowing_pct),
        ] {
            if curve.len() != TILT_CURVE_POINTS_PER_AXIS {
                return Err(format!(
                    "the {name} curve has {} points, not {TILT_CURVE_POINTS_PER_AXIS}",
                    curve.len()
                ));
            }
            if curve.iter().any(|value| !value.is_finite()) {
                return Err(format!("the {name} curve holds a non-finite value"));
            }
        }
        Ok(())
    }
}

/// `-> TILT_CURVES`: a request for one design's full tilt-performance sweep.
///
/// Reuses [`SceneState`] as its geometry payload so `validate_scene` stays the one
/// shared validation path for both `RENDER` and `TILT_CURVES`.
///
/// Only these fields feed the per-axis profile evaluation: `scene.planes`,
/// `scene.material`, `scene.light_yaw`, `scene.light_pitch`, and the finishes
/// (`girdle_frosted` and `frosted_planes`: frosted facets scatter light, so they change the
/// curves; a scene that frosts nothing sweeps as polished, bit for bit).
/// Every other field (`width`/`height`/`yaw`/`pitch`/`distance`/`exposure`/`max_bounces`/
/// `lighting_preset`) is IGNORED -- a tilt sweep has no single camera frame; the evaluator
/// derives its own 181 camera poses per axis. Ignored fields are still validated
/// unconditionally, to avoid a second validation path to keep in sync with
/// `RenderRequest`'s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TiltCurvesRequest {
    /// Client-chosen identifier echoed in the reply.
    pub request_id: u32,
    /// Scene to evaluate.
    pub scene: SceneState,
}

/// A completed [`TiltCurvesRequest`]'s full sweep: [`TILT_CURVE_AXIS_COUNT`] axes, axis
/// `k` holding the sweep at `pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG[k]`.
///
/// Same canonical shape `pleochroma_vault` stores per design (4 axes x 3 metrics x 181
/// points, 8,688 bytes total).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TiltCurvesResult {
    /// Client-chosen identifier echoed in the reply.
    pub request_id: u32,
    /// Tilt curves for each tilt axis.
    pub axes: [AxisTiltCurves; TILT_CURVE_AXIS_COUNT],
}

impl TiltCurvesResult {
    /// Checks every axis ([`AxisTiltCurves::validate`]). A reader of a reply calls it before it
    /// stores or shows a curve.
    ///
    /// # Errors
    ///
    /// A sentence naming the axis and the first rule it breaks.
    pub fn validate(&self) -> Result<(), String> {
        for (index, axis) in self.axes.iter().enumerate() {
            axis.validate()
                .map_err(|reason| format!("axis {index}: {reason}"))?;
        }
        Ok(())
    }
}

/// `<- TILT_CURVES`'s single reply -- see the module doc comment for why this is its
/// own small request/response family, never a [`super::stream::StreamEvent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TiltCurvesResponse {
    /// The full sweep finished normally. Boxed like `ClientMessage::RenderRequest`:
    /// 8,688 bytes of curve data, far larger than this enum's other variants.
    Curves(Box<TiltCurvesResult>),
    /// A `CANCEL` for this `request_id` was honored before every axis finished --
    /// checkpointed once per axis boundary, bounding cancellation latency to roughly
    /// one axis's own duration.
    Cancelled { request_id: u32 },
    /// The request failed `validate_scene`, or the worker's computation panicked on
    /// pathological (but validation-passing) geometry. No `request_id` of its own: the
    /// peer only ever has one `TILT_CURVES` request outstanding at a time.
    Error(ErrorMsg),
}

#[cfg(test)]
mod tests {
    use super::{
        super::codec::{read_message, write_message},
        *,
    };

    fn sample_axis(base: f32) -> AxisTiltCurves {
        AxisTiltCurves {
            brilliance_pct: vec![base; TILT_CURVE_POINTS_PER_AXIS],
            extinction_pct: vec![base + 1.0; TILT_CURVE_POINTS_PER_AXIS],
            windowing_pct: vec![base + 2.0; TILT_CURVE_POINTS_PER_AXIS],
        }
    }

    fn sample_scene() -> SceneState {
        crate::messages::test_scene::scene(4, 4)
    }

    #[test]
    fn tilt_curves_request_round_trips() {
        let request = TiltCurvesRequest {
            request_id: 42,
            scene: sample_scene(),
        };
        let mut buf = Vec::new();
        write_message(&mut buf, &request).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let decoded: TiltCurvesRequest = read_message(&mut cursor).unwrap();
        assert_eq!(decoded, request);
    }

    #[test]
    fn tilt_curves_response_curves_round_trips() {
        let response = TiltCurvesResponse::Curves(Box::new(TiltCurvesResult {
            request_id: 7,
            axes: [
                sample_axis(0.0),
                sample_axis(10.0),
                sample_axis(20.0),
                sample_axis(30.0),
            ],
        }));
        let mut buf = Vec::new();
        write_message(&mut buf, &response).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let decoded: TiltCurvesResponse = read_message(&mut cursor).unwrap();
        assert_eq!(decoded, response);
    }

    #[test]
    fn a_reply_with_a_short_or_non_finite_curve_is_refused() {
        let ok = TiltCurvesResult {
            request_id: 7,
            axes: [
                sample_axis(0.0),
                sample_axis(10.0),
                sample_axis(20.0),
                sample_axis(30.0),
            ],
        };
        assert_eq!(ok.validate(), Ok(()));

        let mut short = ok.clone();
        short.axes[2].extinction_pct.pop();
        assert!(short.validate().unwrap_err().contains("axis 2"));

        let mut nan = ok.clone();
        nan.axes[0].windowing_pct[5] = f32::NAN;
        assert!(nan.validate().unwrap_err().contains("non-finite"));

        let mut infinite = ok;
        infinite.axes[3].brilliance_pct[0] = f32::INFINITY;
        assert!(infinite.validate().is_err());
    }

    /// Variant order is the wire format: `Curves`, `Cancelled`, `Error`.
    #[test]
    fn the_response_variants_keep_their_indices() {
        let first = |r: &TiltCurvesResponse| postcard::to_allocvec(r).unwrap()[0];
        assert_eq!(
            first(&TiltCurvesResponse::Curves(Box::new(TiltCurvesResult {
                request_id: 1,
                axes: [
                    sample_axis(0.0),
                    sample_axis(0.0),
                    sample_axis(0.0),
                    sample_axis(0.0)
                ],
            }))),
            0
        );
        assert_eq!(first(&TiltCurvesResponse::Cancelled { request_id: 1 }), 1);
        assert_eq!(
            first(&TiltCurvesResponse::Error(ErrorMsg {
                code: 2,
                message: String::new(),
                request_id: None
            })),
            2
        );
    }

    #[test]
    fn tilt_curves_response_cancelled_round_trips() {
        let response = TiltCurvesResponse::Cancelled { request_id: 7 };
        let mut buf = Vec::new();
        write_message(&mut buf, &response).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let decoded: TiltCurvesResponse = read_message(&mut cursor).unwrap();
        assert_eq!(decoded, response);
    }

    #[test]
    fn tilt_curves_response_error_round_trips() {
        let response = TiltCurvesResponse::Error(ErrorMsg {
            code: 2,
            message: "scene.planes must not be empty".to_string(),
            request_id: None,
        });
        let mut buf = Vec::new();
        write_message(&mut buf, &response).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let decoded: TiltCurvesResponse = read_message(&mut cursor).unwrap();
        assert_eq!(decoded, response);
    }
}
