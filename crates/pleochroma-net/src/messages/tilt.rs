//! `-> TILT_CURVES`: [`TiltCurvesRequest`] and its single reply [`TiltCurvesResponse`].
//!
//! A design's full tilt-performance sweep returns brilliance, extinction and windowing
//! for four axes with 181 points each. The worker computes each axis in turn on one thread.
//!
//! Only compiled under this crate's `render` feature -- [`TiltCurvesRequest`] embeds
//! [`crate::scene::SceneState`], gated the same way `RenderRequest` is.
//!
//! A `TiltCurvesRequest` produces one reply at the end, with 8,688 bytes of curve samples
//! on success. [`TiltCurvesResponse`] mirrors
//! [`crate::library::LibraryResponse`]'s plain-enum shape instead, and its `Error` case
//! reuses the stream's [`ErrorMsg`] and error codes rather than a second failure vocabulary.
//!
//! # What the three curves are
//!
//! They are the standard curves of the figure model the request names
//! ([`TiltCurvesRequest::model_version`]), under the grading standard, with the stone rocked in
//! front of a light and a head that stay with the viewer. Brilliance is energy: the light the
//! eye gets back through the stone, in percent of white. Windowing and Extinction are areas:
//! the share of the face that reads as see-through and as dark. The middle sample of every axis
//! is the table-up pose, the same value on all four axes.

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
/// Only these fields feed the per-axis profile evaluation: `scene.planes`, `scene.tools` (a
/// concave stone), `scene.material`, and the finishes
/// (`girdle_frosted` and `frosted_planes`: frosted facets scatter light, so they change the
/// curves; a scene that frosts nothing sweeps as polished, bit for bit).
/// Every other field (`width`/`height`/`yaw`/`pitch`/`distance`/`exposure`/`max_bounces`/
/// `lighting_preset`/`light_yaw`/`light_pitch`, and the pose, shadow and reflection of the
/// stone) is IGNORED -- a tilt sweep has no single camera frame (the evaluator derives its own
/// 181 camera poses per axis) and every curve is scored under the one grading standard,
/// `pleochroma::color::metrics::canonical_environment()`, so curves of different clients
/// compare. Ignored fields are still validated unconditionally, to avoid a second validation
/// path to keep in sync with `RenderRequest`'s. The worker tests
/// `a_frosted_scene_gets_different_curves_than_the_polished_one` and
/// `the_curves_are_scored_under_the_grading_standard_whatever_the_scenes_lighting` pin the
/// finishes and the grading standard; `rejects_an_invalid_scene_with_the_shared_validation_failed_code`
/// pins the validation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TiltCurvesRequest {
    /// Client-chosen identifier echoed in the reply.
    pub request_id: u32,
    /// Scene to evaluate.
    pub scene: SceneState,
    /// The figure model the sender stores and shows the curves as
    /// (`pleochroma::color::metrics::FIGURE_MODEL_VERSION`). A build of another model refuses
    /// the request.
    pub model_version: u32,
}

impl TiltCurvesRequest {
    /// Checks that the request is for `figure_model`, the figure model this build runs
    /// (`pleochroma::color::metrics::FIGURE_MODEL_VERSION`). The scene is not looked at.
    ///
    /// # Errors
    ///
    /// A sentence naming both model numbers.
    pub fn validate(&self, figure_model: u32) -> Result<(), String> {
        figure_model_mismatch(self.model_version, figure_model).map_or(Ok(()), Err)
    }
}

/// The sentence that refuses a request for figure model `requested` on a build that runs
/// `in_use`; `None` when the two are the same.
pub(super) fn figure_model_mismatch(requested: u32, in_use: u32) -> Option<String> {
    (requested != in_use).then(|| {
        format!("the request is for figure model {requested}, this build runs model {in_use}")
    })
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
    /// pathological (but validation-passing) geometry. The worker names the request in
    /// [`ErrorMsg::request_id`] (`Some(id)`), the same id the request carried
    /// (`the_error_reply_keeps_the_id_of_its_request`).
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
            model_version: 2,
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

    /// a request for another figure model is refused with both numbers. Fails when the
    /// check is missing or reads a constant instead of the model it is given.
    #[test]
    fn a_request_of_another_figure_model_is_refused() {
        let request = TiltCurvesRequest {
            request_id: 7,
            scene: sample_scene(),
            model_version: 1,
        };
        assert_eq!(request.validate(1), Ok(()));
        assert_eq!(
            request.validate(2),
            Err("the request is for figure model 1, this build runs model 2".to_string())
        );
    }

    /// Four axes whose 2,172 samples all differ: sample `i` of curve `c` of axis `a` is
    /// `(3 a + c) * 181 + i`, an integer below 2^24 and so exact in `f32`.
    fn distinct_axes() -> [AxisTiltCurves; TILT_CURVE_AXIS_COUNT] {
        std::array::from_fn(|axis| {
            let curve = |number: usize| {
                let first = (3 * axis + number) * TILT_CURVE_POINTS_PER_AXIS;
                (first..first + TILT_CURVE_POINTS_PER_AXIS)
                    .map(|value| f32::from(u16::try_from(value).unwrap()))
                    .collect()
            };
            AxisTiltCurves {
                brilliance_pct: curve(0),
                extinction_pct: curve(1),
                windowing_pct: curve(2),
            }
        })
    }

    /// The bytes of the axes of [`distinct_axes`] as the reply layout writes them, assembled
    /// here by hand and without `serde`: twelve curves, each the length 181 as a varint
    /// (`B5 01`) and 181 little-endian `f32`; the array of four axes has no prefix.
    fn axes_as_the_layout_writes_them() -> Vec<u8> {
        let mut bytes = Vec::new();
        for curve in 0..12_u16 {
            bytes.extend_from_slice(&[0xB5, 0x01]);
            for sample in 0..181_u16 {
                bytes.extend_from_slice(&f32::from(curve * 181 + sample).to_le_bytes());
            }
        }
        bytes
    }

    /// the curves of a reply are 8,688 bytes of samples and, with their twelve two-byte
    /// lengths, 8,712 bytes of `postcard`. Fails when a curve is added, dropped or given a
    /// prefix.
    #[test]
    fn the_reply_keeps_its_layout() {
        let axes = distinct_axes();
        let samples: usize = axes
            .iter()
            .map(|axis| {
                axis.brilliance_pct.len() + axis.extinction_pct.len() + axis.windowing_pct.len()
            })
            .sum();
        assert_eq!(samples * size_of::<f32>(), 8_688);
        let bytes = postcard::to_allocvec(&axes).unwrap();
        assert_eq!(bytes.len(), 8_712);
        assert_eq!(bytes.len(), 8_688 + 12 * 2);
        // Sample 0 is 0.0 and sample 1 is 1.0; the last one is 2171.0, which is
        // 1.0601806640625 * 2^11, so its bits are 0x4507B000.
        assert_eq!(bytes[..10], [0xB5, 0x01, 0, 0, 0, 0, 0, 0, 0x80, 0x3F]);
        assert_eq!(bytes[bytes.len() - 4..], [0x00, 0xB0, 0x07, 0x45]);
        assert_eq!(bytes, axes_as_the_layout_writes_them());

        let result = TiltCurvesResult {
            request_id: 7,
            axes,
        };
        let back: TiltCurvesResult =
            postcard::from_bytes(&postcard::to_allocvec(&result).unwrap()).unwrap();
        assert_eq!(back, result);
    }

    /// the whole reply frame for two ids on the two sides of a varint boundary: only the
    /// length prefix and the id differ. A frame that misses a curve or ends early does not
    /// decode, and a curve of 180 or 182 points does not pass `validate`.
    #[test]
    fn tilt_wire_preserves_axis_layout() {
        use super::super::{read_single_reply_frame, write_single_reply};
        let axes = axes_as_the_layout_writes_them();
        // Tag, variant, id and 8,712 bytes of axes: 8,715 = 0x220B and 8,716 = 0x220C.
        for (request_id, id, length) in [
            (127_u32, &[0x7F_u8][..], [0x0B, 0x22, 0, 0]),
            (128, &[0x80, 0x01][..], [0x0C, 0x22, 0, 0]),
        ] {
            let response = TiltCurvesResponse::Curves(Box::new(TiltCurvesResult {
                request_id,
                axes: distinct_axes(),
            }));
            let mut frame = Vec::new();
            write_single_reply(&mut frame, &response).unwrap();
            let mut expected = length.to_vec();
            expected.extend_from_slice(&[0xA1, 0x00]);
            expected.extend_from_slice(id);
            expected.extend_from_slice(&axes);
            assert_eq!(frame, expected, "request {request_id}");

            let decoded =
                read_single_reply_frame::<_, TiltCurvesResponse>(&mut expected.as_slice())
                    .unwrap()
                    .into_reply()
                    .unwrap();
            assert_eq!(decoded, response);
        }

        let decodes = |body: &[u8]| {
            postcard::from_bytes::<[AxisTiltCurves; TILT_CURVE_AXIS_COUNT]>(body).is_ok()
        };
        assert!(decodes(&axes));
        // Without the last curve (2 + 724 bytes), and cut inside the last sample.
        assert!(!decodes(&axes[..axes.len() - 726]));
        assert!(!decodes(&axes[..axes.len() - 1]));

        let whole = TiltCurvesResult {
            request_id: 7,
            axes: distinct_axes(),
        };
        assert_eq!(whole.validate(), Ok(()));
        let mut long = whole.clone();
        long.axes[3].windowing_pct.push(0.0);
        assert!(long.validate().unwrap_err().contains("182 points"));
        let mut short = whole;
        short.axes[0].brilliance_pct.pop();
        assert!(short.validate().unwrap_err().contains("180 points"));
    }

    /// a tilt reply with a short or non-finite curve fails `validate()`.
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

    /// variant order is the wire format: `Curves`, `Cancelled`, `Error`.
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

    /// The error reply names the request it answers: the id survives the wire.
    #[test]
    fn the_error_reply_keeps_the_id_of_its_request() {
        let response = TiltCurvesResponse::Error(ErrorMsg {
            code: 2,
            message: "scene.planes must not be empty".to_string(),
            request_id: Some(7),
        });
        let mut buf = Vec::new();
        write_message(&mut buf, &response).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let decoded: TiltCurvesResponse = read_message(&mut cursor).unwrap();
        assert_eq!(decoded, response);
        let TiltCurvesResponse::Error(error) = decoded else {
            panic!("an error reply decodes as an error reply");
        };
        assert_eq!(error.request_id, Some(7));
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
