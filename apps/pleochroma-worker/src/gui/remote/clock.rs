//! The clock check of a remote coordinator: the status carries the coordinator's own clock
//! (`now`), and a clock more than five minutes away from this computer's puts a warning into the
//! status, because every age the pages show is measured against the coordinator's clock.

use pleochroma_net::admin::status::CoordinatorStatus;

/// How far the two clocks may differ before the status warns, in seconds.
pub(super) const CLOCK_SKEW_LIMIT_SECS: u64 = 300;

/// `status` with a warning added when its clock differs from `local_now` (this computer's Unix
/// seconds) by more than [`CLOCK_SKEW_LIMIT_SECS`]. A status without a time (0) is left alone.
pub(super) fn with_clock_warning(
    mut status: CoordinatorStatus,
    local_now: u64,
) -> CoordinatorStatus {
    if status.now == 0 {
        return status;
    }
    let skew = status.now.abs_diff(local_now);
    if skew > CLOCK_SKEW_LIMIT_SECS {
        status.warnings.push(format!(
            "The clock of {} differs from this computer's by about {} minutes, so the times shown may be off.",
            status.name,
            skew / 60
        ));
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        control::{
            backend::{CoordinatorBackend, CoordinatorState},
            status::unix_now,
        },
        gui::{
            remote::{Link, RemoteBackend},
            util::lock,
        },
        settings::remotes::RemoteId,
    };

    fn status_with_now(now: u64) -> CoordinatorStatus {
        let mut status = CoordinatorStatus::minimal("Studio", "0", 1, CoordinatorState::Running);
        status.now = now;
        status
    }

    #[test]
    fn a_clock_more_than_five_minutes_away_warns_and_one_inside_does_not() {
        let local = 1_000_000;
        let behind = with_clock_warning(status_with_now(local - 400), local);
        assert_eq!(behind.warnings.len(), 1, "{:?}", behind.warnings);
        assert!(behind.warnings[0].contains("Studio"));
        assert!(behind.warnings[0].contains("6 minutes"));
        let ahead = with_clock_warning(status_with_now(local + 400), local);
        assert_eq!(ahead.warnings.len(), 1);
        let near = with_clock_warning(status_with_now(local - 100), local);
        assert_eq!(near.warnings, [] as [String; 0]);
        let edge = with_clock_warning(status_with_now(local - CLOCK_SKEW_LIMIT_SECS), local);
        assert_eq!(edge.warnings, [] as [String; 0]);
        let unknown = with_clock_warning(status_with_now(0), local);
        assert_eq!(unknown.warnings, [] as [String; 0]);
    }

    /// The warning reaches the status the window reads from a connected remote backend.
    #[test]
    fn the_remote_backend_status_carries_the_clock_warning() {
        let backend = RemoteBackend::unavailable(&RemoteId("skewed".to_owned()));
        backend.shared.set_link(Link::Connected);
        let set = |now: u64| *lock(&backend.shared.status) = Some(status_with_now(now));
        set(unix_now().saturating_sub(400));
        assert_eq!(backend.status().warnings.len(), 1);
        set(unix_now().saturating_sub(100));
        assert_eq!(backend.status().warnings, [] as [String; 0]);
    }
}
