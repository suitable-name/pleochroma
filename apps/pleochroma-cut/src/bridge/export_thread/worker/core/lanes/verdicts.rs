//! What the ordinary render decides about its remote lane, and the sentences that go with it.

use crate::bridge::export_thread::params::ComputeTarget;

/// Why a render cannot go on: Remote Only, samples left, and no lane that takes them.
pub(super) fn lane_missing(
    compute_target: ComputeTarget,
    rate: Option<f64>,
    samples_left: u32,
) -> Option<&'static str> {
    (matches!(compute_target, ComputeTarget::RemoteOnly) && rate.is_none() && samples_left > 0)
        .then_some("Remote Only: the coordinator has no free lane for the remaining samples.")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only Remote Only with samples left and no rate ends a render for want of a lane.
    #[test]
    fn only_remote_only_ends_without_a_lane() {
        assert_eq!(
            lane_missing(ComputeTarget::RemoteOnly, None, 5),
            Some("Remote Only: the coordinator has no free lane for the remaining samples.")
        );
        assert_eq!(lane_missing(ComputeTarget::RemoteOnly, None, 0), None);
        assert_eq!(lane_missing(ComputeTarget::RemoteOnly, Some(10.0), 5), None);
        assert_eq!(lane_missing(ComputeTarget::Both, None, 5), None);
        assert_eq!(lane_missing(ComputeTarget::LocalOnly, None, 5), None);
    }
}
