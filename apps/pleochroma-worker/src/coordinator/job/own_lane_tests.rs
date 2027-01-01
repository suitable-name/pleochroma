//! The coordinator's own lane switched while it runs: the next job sees the switch, a
//! job that holds its lanes keeps them, and the job knobs change in one locked step.

use super::*;
use pleochroma_dispatch::{CancelToken, SampleRange};
use pleochroma_net::messages::{RequestIntent, TransferMode};

fn coordinator_with_own(threads: usize) -> Coordinator {
    let own = OwnLaneSetup {
        gpu: Arc::new(GpuBackend::disabled()),
        threads,
        compute_mode: ComputeMode::OnlyCpu,
    };
    Coordinator::new(None, Some(own), 0, 1 << 30)
}

/// Switches the own lane to `enabled` with `threads`, keeping the engines.
fn switch(coordinator: &Coordinator, enabled: bool, threads: usize) {
    coordinator.own_slot().update(|now| {
        (
            enabled,
            OwnLaneSetup {
                threads,
                ..now.setup.clone()
            },
        )
    });
}

fn live_ask() -> Ask {
    Ask {
        intent: RequestIntent::Interactive,
        transfer_mode: TransferMode::LiveProgressive,
        pixels: 160 * 160,
        samples: 64,
        hdr: false,
    }
}

/// Switched off while a job runs: the lane the job holds keeps working, and the next job takes
/// its lanes without the own lane.
#[test]
fn a_job_keeps_the_own_lane_it_holds_and_the_next_job_has_none() {
    let coordinator = coordinator_with_own(2);
    let (key, held) = acquire::own_lane(&coordinator, RequestIntent::Batch)
        .expect("the own lane is on, so a job gets it");
    assert_eq!(key, LaneKey::Own);

    switch(&coordinator, false, 2);

    assert!(
        acquire::own_lane(&coordinator, RequestIntent::Batch).is_none(),
        "the next job takes its lanes after the switch: no own lane"
    );
    assert_eq!(
        held.name(),
        "coordinator's own lane",
        "the running job still holds its own lane"
    );
    // And the job finishes on it: a chunk asked of the held lane after the switch is traced.
    let chunk = held.render_chunk(
        &crate::test_support::tiny_scene(),
        SampleRange::new(0, 2).expect("two samples are a range"),
        &CancelToken::new(),
    );
    assert_eq!(
        (chunk.done, chunk.error),
        (2, None),
        "the chunk is complete"
    );
}

/// Switched off while idle: the next request is planned without the own lane, and a
/// coordinator with no other lane refuses it; switched on again, the lane is back as it was.
#[test]
fn a_switched_off_own_lane_is_not_planned_and_comes_back_as_it_was() {
    let coordinator = coordinator_with_own(4);
    assert!(matches!(
        plan::plan(&coordinator, live_ask()),
        Ok(Route::Direct)
    ));

    switch(&coordinator, false, 4);
    assert!(
        plan::plan(&coordinator, live_ask()).is_err(),
        "no own lane and no joined worker: nothing can render"
    );

    switch(&coordinator, true, 4);
    let own = coordinator.own().expect("the lane is back");
    assert_eq!((own.threads, own.compute_mode), (4, ComputeMode::OnlyCpu));
    assert!(matches!(
        plan::plan(&coordinator, live_ask()),
        Ok(Route::Direct)
    ));
}

/// A thread count change is seen by the next trace: the lane a job makes after the change has
/// the new count, the one made before keeps its own.
#[test]
fn a_thread_count_change_is_seen_by_the_next_lane() {
    let coordinator = coordinator_with_own(2);
    let before = acquire::own_lane_of(
        &coordinator.own().expect("the lane is on"),
        RequestIntent::Batch,
    );
    assert_eq!(before.threads(), 2);

    switch(&coordinator, true, 6);

    let after = acquire::own_lane_of(
        &coordinator.own().expect("the lane is on"),
        RequestIntent::Batch,
    );
    assert_eq!(after.threads(), 6, "the next trace uses the new count");
    assert_eq!(before.threads(), 2, "a lane already made is not changed");
}

/// The job knobs are changed in one step under their lock, so two patches at
/// once cannot lose each other's fields.
#[test]
fn the_job_knobs_change_in_one_locked_step_and_keep_each_others_fields() {
    let coordinator = Coordinator::new(None, None, 0, 1 << 30);
    let changed = coordinator.update_job_config(|config| {
        assert!(
            coordinator.config.try_lock().is_err(),
            "the knobs are locked while an edit runs"
        );
        config.jobs_per_viewer = 7;
    });
    assert!(changed);
    let changed = coordinator.update_job_config(|config| config.whole_image_secs = 3.0);
    assert!(changed);
    let config = coordinator.job_config();
    assert_eq!(config.jobs_per_viewer, 7, "the first edit survives");
    assert!((config.whole_image_secs - 3.0).abs() < f64::EPSILON);
    assert!(
        !coordinator.update_job_config(|config| config.jobs_per_viewer = 7),
        "an edit that changes nothing reports no change"
    );
}
