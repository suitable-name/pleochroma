//! The apply step of the remote availability probe.

use super::{ProbeShown, probe_outcome};
use crate::settings::model::RemoteAvailability;

/// The apply step of the probe callback. Results delivered newest first and the older ones
/// after it (opposite outcomes) leave the newest result's availability and reason in the model.
/// Fails if the stamp check is removed from `probe_outcome`.
#[test]
fn reversed_probe_outcomes_keep_the_latest_availability_and_reason() {
    let active = (4, 9);
    let mut shown = ProbeShown {
        availability: RemoteAvailability {
            configured: true,
            reachable_render_capable: true,
        },
        reason: String::new(),
    };
    for (probe, result) in [
        (
            (4, 9),
            Err("The coordinator has no render workers.".to_string()),
        ),
        ((4, 8), Ok(())),
        ((3, 10), Ok(())),
    ] {
        if let Some(outcome) = probe_outcome(probe, active, true, result) {
            shown = outcome;
        }
    }
    assert_eq!(
        shown,
        ProbeShown {
            availability: RemoteAvailability {
                configured: true,
                reachable_render_capable: false,
            },
            reason: "The coordinator has no render workers.".to_string(),
        }
    );
    assert!(probe_outcome((4, 8), active, true, Ok(())).is_none());
}
