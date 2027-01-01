//! How many lanes a tilt batch runs and how many threads each local sweep may use.
//!
//! The lanes follow the work, and the threads follow the lanes that run: a batch of one design
//! does not start every lane and 32 remote dispatchers, and its sweep is not held to a share
//! of the cores.

use crate::gui::batch::batch_queue::{LanePlan, Pool, inner_threads_for, lane_totals};

/// The lanes of one tilt batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LaneSizing {
    /// Local lanes (`0` when the plan runs none).
    pub(super) local_lanes: u32,
    /// Remote dispatchers (`0` when the plan runs none).
    pub(super) remote_lanes: u32,
    /// Threads one design's local sweep may use.
    pub(super) inner_threads: usize,
}

/// Sizes a batch of `design_total` designs: each pool is capped by its setting and by the work,
/// and the cores are shared among the local lanes that actually run.
pub(super) fn lane_sizing(
    plan: LanePlan,
    design_total: usize,
    local_cap: usize,
    remote_cap: usize,
    cores: usize,
) -> LaneSizing {
    let (local_lanes, remote_lanes) = lane_totals(
        plan,
        Pool {
            cap: local_cap,
            work: design_total,
        },
        Pool {
            cap: remote_cap,
            work: design_total,
        },
    );
    LaneSizing {
        local_lanes,
        remote_lanes,
        inner_threads: inner_threads_for(cores, local_lanes as usize),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::LiveComputeTarget;

    /// One design starts one local lane and one remote dispatcher
    /// (not the whole pools), the lone local sweep gets every core, and a large batch still runs
    /// the full pools with the cores shared out.
    #[test]
    fn the_lane_pools_follow_the_work_and_the_threads_follow_the_lanes() {
        let both = LanePlan::for_target(LiveComputeTarget::Both, true)
            .expect("the plan has a side");
        let one = lane_sizing(both, 1, 15, 32, 16);
        assert_eq!(
            one,
            LaneSizing {
                local_lanes: 1,
                remote_lanes: 1,
                inner_threads: 16
            }
        );
        let many = lane_sizing(both, 500, 15, 32, 16);
        assert_eq!(
            many,
            LaneSizing {
                local_lanes: 15,
                remote_lanes: 32,
                inner_threads: 1
            }
        );
        let local_only = lane_sizing(
            LanePlan::for_target(LiveComputeTarget::LocalOnly, false).expect("the plan has a side"),
            3,
            15,
            32,
            16,
        );
        assert_eq!(local_only.local_lanes, 3);
        assert_eq!(
            local_only.remote_lanes, 0,
            "no remote lane for a local plan"
        );
        assert_eq!(local_only.inner_threads, 5);
        let remote_only = lane_sizing(
            LanePlan::for_target(LiveComputeTarget::RemoteOnly, true).expect("the plan has a side"),
            3,
            15,
            32,
            16,
        );
        assert_eq!((remote_only.local_lanes, remote_only.remote_lanes), (0, 3));
    }
}
