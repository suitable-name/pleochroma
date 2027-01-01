//! Tests of the boundary softness bound on a received zoning payload.

use super::*;
use pleochroma::optics::zoning::{MAX_SOFTNESS_MM, MIN_SOFTNESS_MM, ZoningError};

/// A payload whose zones carry `softness`, attached to a scene built from the same zones (so the
/// base zone matches the material); the result and the scene after the attempt.
fn attach_with(softness: f32) -> (Result<(), ZoningPayloadError>, SceneState) {
    let mut zones = zoned();
    zones.boundary_softness_mm = softness;
    let mut target = scene(Some(zones.clone()));
    target.material.zoning = None;
    let payload = ZoningPayload {
        request_id: 1,
        materials: vec![ZonedMaterialEntry {
            item_id: None,
            zoning: zones,
        }],
    };
    let result = payload.attach_to_scene(&mut target);
    (result, target)
}

/// A softness outside `0` or `MIN_SOFTNESS_MM..=MAX_SOFTNESS_MM` (negative,
/// too small, too large, NaN, infinite) is refused on the wire with the zone validation's
/// `BadSoftness` and leaves the scene without zones; `0` and both bounds attach.
#[test]
fn a_softness_out_of_bounds_is_refused_and_the_bounds_attach() {
    for softness in [
        -1.0,
        MIN_SOFTNESS_MM / 2.0,
        MAX_SOFTNESS_MM * 2.0,
        f32::NAN,
        f32::INFINITY,
    ] {
        let (result, target) = attach_with(softness);
        assert_eq!(
            result,
            Err(ZoningPayloadError::Invalid {
                item_id: None,
                error: ZoningError::BadSoftness
            }),
            "{softness}"
        );
        assert!(target.material.zoning.is_none(), "{softness}");
    }
    for softness in [0.0, MIN_SOFTNESS_MM, MAX_SOFTNESS_MM] {
        let (result, target) = attach_with(softness);
        assert_eq!(result, Ok(()), "{softness}");
        assert!(target.material.zoning.is_some(), "{softness}");
    }
}
