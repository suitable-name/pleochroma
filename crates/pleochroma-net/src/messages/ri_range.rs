//! `-> RI_RANGE`: [`RiRangeRequest`] and its single reply [`RiRangeResponse`].
//!
//! The refractive-index range a design works in (`pleochroma_editor::ri_range::compute`: about
//! 350 poses of one design in a flat material), computed once on a worker and returned whole.
//! The RI range batch of Pleochroma Cut sends one request per design, beside its local lanes.
//!
//! Only compiled under this crate's `render` feature -- [`RiRangeRequest`] embeds
//! [`crate::scene::SceneState`], gated the same way `RenderRequest` and `TiltCurvesRequest` are.
//!
//! It follows [`super::tilt`]: its own small request/response family rather than a
//! [`super::stream::StreamEvent`] stream, one reply at the end, and an `Error` case that reuses
//! the stream's [`ErrorMsg`] and error codes.
//!
//! # What the request carries
//!
//! The stone as a scene: `scene.planes`, `scene.tools` and `scene.frosted_planes` (with
//! `girdle_frosted`) are the geometry and finishes the range is traced over, and
//! `scene.material`'s refractive index (`dispersion.n_d()`) is the design's own index, the one
//! the bounds are searched from. The material's other properties are not used: every pose is
//! traced in a flat material of the index being probed. Every other field is IGNORED and is
//! still validated, so `validate_scene` stays the one validation path.
//! [`RiRangeRequest::threshold_version`] is the `THRESHOLD_VERSION` the sender will store the
//! range under: a worker whose thresholds differ refuses the request rather than return a range
//! of other limits.

use crate::{messages::ErrorMsg, scene::SceneState};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long a coordinator waits for the reply of a forwarded analysis (`RI_RANGE`,
/// `PATTERN_SCORE`, `TILT_CURVES`), and the base of the viewer's reply deadlines.
///
/// After this it judges the joined worker lost and answers `ALL_WORKERS_LOST`. These requests
/// send nothing until their one reply, so the bound covers the whole computation and the wait
/// for processors before it. It is generous on purpose, for a heavy stone on a server with four
/// cores; a viewer's cancel ends the request at once.
pub const COORDINATOR_TRACE_TIMEOUT: Duration = Duration::from_mins(20);

/// How long a coordinator waits for an idle joined worker to forward an `RI_RANGE` request to,
/// before it answers `NO_RENDER_CAPACITY`.
pub const COORDINATOR_WORKER_WAIT: Duration = Duration::from_secs(5);

/// `-> RI_RANGE`: a request for one design's traced refractive-index range.
///
/// See the module doc comment for which fields of `scene` count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiRangeRequest {
    /// Client-chosen identifier echoed in the reply.
    pub request_id: u32,
    /// The design's stone and material (see the module doc comment).
    pub scene: SceneState,
    /// `pleochroma_editor::ri_range::THRESHOLD_VERSION` of the sender. The worker answers
    /// `UNSUPPORTED_REQUEST` when its own differs.
    pub threshold_version: u32,
}

/// A completed [`RiRangeRequest`]: the bounds of `pleochroma_editor::ri_range::RiRange` the
/// vault stores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiRangeResult {
    /// Client-chosen identifier echoed in the reply.
    pub request_id: u32,
    /// The lowest index that works, rounded up to 0.01; `None` for a stone with no geometry.
    pub n_low: Option<f64>,
    /// The highest index that works, rounded down to 0.01; `None` when none of the grid fails.
    pub n_high: Option<f64>,
    /// The `THRESHOLD_VERSION` the worker traced the range under (equal to the request's).
    pub threshold_version: u32,
}

/// The lowest refractive index a [`RiRangeResult`] bound may have.
const MIN_RI_BOUND: f64 = 1.0;
/// The highest refractive index a [`RiRangeResult`] bound may have.
const MAX_RI_BOUND: f64 = 10.0;

impl RiRangeResult {
    /// Checks what a peer chose: both bounds finite and between 1 and 10, and `n_low` not
    /// above `n_high`. A reader of a reply calls it before it stores the range.
    ///
    /// # Errors
    ///
    /// A sentence naming the first rule the result breaks.
    pub fn validate(&self) -> Result<(), String> {
        for (name, bound) in [("n_low", self.n_low), ("n_high", self.n_high)] {
            if let Some(value) = bound
                && !(MIN_RI_BOUND..=MAX_RI_BOUND).contains(&value)
            {
                return Err(format!(
                    "{name} must be a finite index from {MIN_RI_BOUND} to {MAX_RI_BOUND} (got {value})"
                ));
            }
        }
        if let (Some(low), Some(high)) = (self.n_low, self.n_high)
            && low > high
        {
            return Err(format!("n_low {low} is above n_high {high}"));
        }
        Ok(())
    }
}

/// `<- RI_RANGE`'s single reply -- see the module doc comment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RiRangeResponse {
    /// The trace finished normally.
    Range(RiRangeResult),
    /// A `CANCEL` for this `request_id` was honored before the trace finished; nothing was
    /// computed. The worker checks for it between poses.
    Cancelled { request_id: u32 },
    /// The request failed `validate_scene`, named other thresholds, or the computation
    /// panicked on pathological (but validation-passing) geometry.
    Error(ErrorMsg),
}

#[cfg(test)]
mod tests {
    use super::{
        super::codec::{read_message, write_message},
        *,
    };

    fn sample_scene() -> SceneState {
        SceneState {
            yaw: 0.0,
            pitch: 0.0,
            distance: 1.0,
            frosted_planes: vec![0, 3],
            ..crate::messages::test_scene::scene(1, 1)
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
    fn ri_range_request_round_trips() {
        let request = RiRangeRequest {
            request_id: 42,
            scene: sample_scene(),
            threshold_version: 1,
        };
        assert_eq!(round_trip(&request), request);
    }

    #[test]
    fn ri_range_response_range_round_trips_with_and_without_bounds() {
        for (n_low, n_high) in [(Some(1.63), Some(2.31)), (Some(1.63), None), (None, None)] {
            let response = RiRangeResponse::Range(RiRangeResult {
                request_id: 7,
                n_low,
                n_high,
                threshold_version: 1,
            });
            assert_eq!(round_trip(&response), response);
        }
    }

    /// the reply type has a validator for NaN, infinity and `n_low > n_high`.
    #[test]
    fn a_result_with_a_non_finite_or_inverted_bound_is_refused() {
        let result = |n_low, n_high| RiRangeResult {
            request_id: 1,
            n_low,
            n_high,
            threshold_version: 1,
        };
        assert_eq!(result(Some(1.63), Some(2.31)).validate(), Ok(()));
        assert_eq!(result(None, None).validate(), Ok(()));
        assert!(result(Some(f64::NAN), None).validate().is_err());
        assert!(result(None, Some(f64::INFINITY)).validate().is_err());
        assert!(result(Some(2.5), Some(1.7)).validate().is_err());
        assert!(result(Some(0.2), None).validate().is_err());
    }

    /// variant order is the wire format: `Range`, `Cancelled`, `Error`.
    #[test]
    fn the_response_variants_keep_their_indices() {
        let first = |r: &RiRangeResponse| postcard::to_allocvec(r).unwrap()[0];
        assert_eq!(
            first(&RiRangeResponse::Range(RiRangeResult {
                request_id: 1,
                n_low: None,
                n_high: None,
                threshold_version: 1
            })),
            0
        );
        assert_eq!(first(&RiRangeResponse::Cancelled { request_id: 1 }), 1);
        assert_eq!(
            first(&RiRangeResponse::Error(ErrorMsg {
                code: 2,
                message: String::new(),
                request_id: None
            })),
            2
        );
    }

    #[test]
    fn ri_range_response_cancelled_round_trips() {
        let response = RiRangeResponse::Cancelled { request_id: 7 };
        assert_eq!(round_trip(&response), response);
    }

    #[test]
    fn ri_range_response_error_round_trips() {
        let response = RiRangeResponse::Error(ErrorMsg {
            code: 2,
            message: "scene.planes must not be empty".to_string(),
            request_id: Some(7),
        });
        assert_eq!(round_trip(&response), response);
    }
}
