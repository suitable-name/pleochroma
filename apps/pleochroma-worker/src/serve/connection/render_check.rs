//! The one check that decides whether a render request is refused before it is traced.
//!
//! [`serve_one_render`](super::requests) answers the refusal it returns, and
//! [`prepare_hdr`](super::hdr_prepare) asks the same question BEFORE it fetches an HDR map, so a
//! request that is refused anyway never costs an asset transfer.

use crate::validate;
use pleochroma_net::{
    SceneState,
    messages::{StreamConfig, error_codes},
};

/// A refusal: the `ERROR` code and message the request earns.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refusal {
    pub(super) code: u32,
    pub(super) message: String,
}

/// Why `scene` with this sample range and stream configuration is refused, or `None` when it
/// may be traced. `stream` is clamped in place (`cadence_ms`), as the request that is served
/// needs it.
///
/// A ray-engine scene that fails is `UNSUPPORTED_REQUEST` (the engine is not served here), any
/// other `VALIDATION_FAILED`.
pub(super) fn render_refusal(
    scene: &SceneState,
    first_sample: u32,
    samples: u32,
    stream: &mut StreamConfig,
) -> Option<Refusal> {
    let message = validate::validate_request(scene, first_sample, samples)
        .and_then(|()| validate::validate_stream_config(stream, scene))
        .err()?;
    Some(Refusal {
        code: if scene.engine.is_ray() {
            error_codes::UNSUPPORTED_REQUEST
        } else {
            super::requests::VALIDATION_FAILED_CODE
        },
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serve::tests::fixtures::{final_only, tiny_scene};
    use pleochroma_net::messages::PreviewConfig;

    /// A well-formed request has no refusal, and its cadence is clamped to the floor in place.
    /// Fails if the clamp is not in the shared check (the served request would keep 0).
    #[test]
    fn a_well_formed_request_is_not_refused_and_its_cadence_is_clamped() {
        let mut stream = final_only(0);
        assert_eq!(render_refusal(&tiny_scene(), 0, 1, &mut stream), None);
        assert_eq!(stream.cadence_ms, crate::stream_emit::MIN_CADENCE_FLOOR_MS);
    }

    /// A bad sample range and a bad stream configuration are both refused as
    /// `VALIDATION_FAILED` for a non-ray scene. Fails if either half of the check is dropped.
    #[test]
    fn a_bad_sample_range_and_a_bad_stream_are_each_refused() {
        let refused = render_refusal(&tiny_scene(), 0, 0, &mut final_only(0)).unwrap();
        assert_eq!(refused.code, error_codes::VALIDATION_FAILED);
        let mut oversized = final_only(0);
        oversized.preview = Some(PreviewConfig {
            width: u32::MAX,
            height: u32::MAX,
        });
        let refused = render_refusal(&tiny_scene(), 0, 1, &mut oversized).unwrap();
        assert_eq!(refused.code, error_codes::VALIDATION_FAILED);
        assert_ne!(refused.message, "");
    }
}
