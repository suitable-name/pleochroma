use super::{super::core::LocalShareEnd, share_thread::delivered_rate, *};
use crate::{
    bridge::{
        export_thread::remote::{
            final_picture_refused, record_share_arrival, record_split_rates,
        },
        render_thread::RenderContext,
    },
    gui::background::panic_text,
    harness_support::refuse_next_thread,
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};

mod transfer;

/// The outcome of a request that the coordinator answered with a picture.
fn completed() -> remote::FinalPictureOutcome {
    remote::FinalPictureOutcome::Completed {
        rgba: vec![0; 4],
        reclaimed_samples: 0,
        lost_light: false,
    }
}

/// The stamp of a worker that only this test knows.
fn stamp_of(address: &str) -> FinalPictureStamp {
    remote::stamp_final_picture(&WorkerSettings {
        address: address.to_string(),
        ..WorkerSettings::default()
    })
}

#[test]
fn coordinator_tail_wait_does_not_change_the_recorded_local_rate_or_next_share() {
    use std::sync::atomic::AtomicU64;
    let stamp = stamp_of("final-picture-local-rate-test.invalid:7878");
    let started = Instant::now();
    let mut allocations = Vec::new();
    for coordinator_wait_ms in [0, 8000] {
        let clock = AtomicU64::new(0);
        let done = AtomicU32::new(0);
        let (outcome, failure) = run_contribution(
            &stamp,
            (16, 10, 100),
            &done,
            CancelOnDrop::new(),
            || {
                done.store(10, Ordering::Relaxed);
                clock.fetch_add(250, Ordering::Relaxed);
                LocalShareEnd::Done(vec![glam::Vec3::ONE])
            },
            |rx| {
                let (pixels, elapsed) = rx.recv().unwrap();
                assert_eq!(pixels, [glam::Vec3::ONE]);
                assert_eq!(elapsed, Duration::from_millis(250));
                clock.fetch_add(coordinator_wait_ms, Ordering::Relaxed);
                (completed(), Some(120.0))
            },
            || started + Duration::from_millis(clock.load(Ordering::Relaxed)),
        );
        assert!(matches!(
            outcome,
            remote::FinalPictureOutcome::Completed { .. }
        ));
        assert_eq!(failure, None);
        assert_eq!(clock.load(Ordering::Relaxed), 250 + coordinator_wait_ms);
        assert_eq!(split_rates(&stamp, 16).0, Some(40.0));
        allocations.push(planned_viewer_share(&stamp, 16, 100));
    }
    assert_eq!(allocations, [25, 25]);
}

#[test]
fn the_delivered_rate_tells_nothing_done_from_nothing_known() {
    let quarter = Duration::from_millis(250);
    let half = Duration::from_millis(500);
    for (done, elapsed, finished, rate) in [
        (10, quarter, true, Some(40.0)),
        (10, quarter, false, Some(40.0)),
        (0, half, true, Some(0.0)),
        (0, half, false, None),
        (10, Duration::ZERO, true, None),
    ] {
        assert_eq!(
            delivered_rate(done, elapsed, finished),
            rate,
            "{done} {elapsed:?} {finished}"
        );
    }
}

#[test]
fn the_coordinators_rate_is_known_after_every_finished_picture() {
    let second = Duration::from_secs(1);
    for (measured, known, expected) in [
        (Some(120.0), Some(50.0), Some(120.0)),
        (None, None, Some(90.0)),
        (None, Some(50.0), Some(90.0)),
        (None, Some(200.0), Some(200.0)),
    ] {
        assert_eq!(
            coordinator_rate_after(measured, known, 90, second),
            expected,
            "{measured:?} {known:?}"
        );
    }
    assert!(coordinator_rate_after(None, None, 90, Duration::ZERO).is_some_and(f64::is_finite));
}

/// A finished picture for which the coordinator took back `reclaimed_samples`.
fn completed_reclaiming(reclaimed_samples: u32) -> remote::FinalPictureOutcome {
    remote::FinalPictureOutcome::Completed {
        rgba: vec![0; 4],
        reclaimed_samples,
        lost_light: false,
    }
}

#[test]
fn a_late_share_shrinks_the_next_one() {
    use std::sync::atomic::AtomicU64;
    let stamp = stamp_of("late-share-test.invalid:7878");
    let started = Instant::now();
    let clock = AtomicU64::new(0);
    let done = AtomicU32::new(0);
    let (_, failure) = run_contribution(
        &stamp,
        (16, 10, 100),
        &done,
        CancelOnDrop::new(),
        || {
            done.store(2, Ordering::Relaxed);
            clock.fetch_add(500, Ordering::Relaxed);
            LocalShareEnd::Stopped
        },
        |rx| {
            assert!(rx.recv().is_err());
            (completed_reclaiming(10), Some(180.0))
        },
        || started + Duration::from_millis(clock.load(Ordering::Relaxed)),
    );
    assert_eq!(failure, None);
    assert_eq!(split_rates(&stamp, 16), (Some(4.0), Some(180.0)));
    assert_eq!(planned_viewer_share(&stamp, 16, 100), 0);
}

#[test]
fn a_share_without_a_finished_sample_is_not_reserved_again() {
    use std::sync::atomic::AtomicU64;
    let started = Instant::now();
    let failed = || LocalShareEnd::Failed("no".to_owned());
    for (address, outcome, remote_rate, counted, end, local_rate, share) in [
        (
            "nothing-done-stopped-test.invalid:7878",
            completed(),
            Some(180.0),
            0,
            LocalShareEnd::Stopped,
            Some(0.0),
            0,
        ),
        (
            "nothing-done-cancelled-test.invalid:7878",
            remote::FinalPictureOutcome::Cancelled,
            None,
            0,
            LocalShareEnd::Stopped,
            None,
            10,
        ),
        (
            "nothing-done-failed-test.invalid:7878",
            completed(),
            Some(180.0),
            6,
            failed(),
            Some(0.0),
            0,
        ),
    ] {
        let stamp = stamp_of(address);
        let clock = AtomicU64::new(0);
        let done = AtomicU32::new(0);
        let reason = match &end {
            LocalShareEnd::Failed(reason) => Some(reason.clone()),
            _ => None,
        };
        let (_, failure) = run_contribution(
            &stamp,
            (16, 10, 100),
            &done,
            CancelOnDrop::new(),
            || {
                done.store(counted, Ordering::Relaxed);
                clock.fetch_add(500, Ordering::Relaxed);
                end
            },
            |_rx| (outcome, remote_rate),
            || started + Duration::from_millis(clock.load(Ordering::Relaxed)),
        );
        assert_eq!(failure, reason, "{address}");
        assert_eq!(
            split_rates(&stamp, 16),
            (local_rate, remote_rate),
            "{address}"
        );
        assert_eq!(planned_viewer_share(&stamp, 16, 100), share, "{address}");
    }
}

#[test]
fn a_tail_taken_back_limits_the_share_the_rates_ask_for() {
    use std::sync::atomic::AtomicU64;
    let started = Instant::now();
    for (address, reclaimed, stopped, refused, limit, share) in [
        ("tail-in-time-test.invalid:7878", 0, false, false, None, 25),
        (
            "tail-late-test.invalid:7878",
            3,
            false,
            false,
            Some(0.125),
            12,
        ),
        ("tail-stopped-test.invalid:7878", 3, true, false, None, 25),
        (
            "tail-refused-test.invalid:7878",
            3,
            false,
            true,
            Some(0.125),
            10,
        ),
    ] {
        let stamp = stamp_of(address);
        let clock = AtomicU64::new(0);
        let done = AtomicU32::new(0);
        let fault = refused.then(|| refuse_next_thread("final-picture-share"));
        run_contribution(
            &stamp,
            (16, 25, 100),
            &done,
            CancelOnDrop::new(),
            || {
                done.store(25, Ordering::Relaxed);
                clock.fetch_add(250, Ordering::Relaxed);
                if stopped {
                    LocalShareEnd::Stopped
                } else {
                    LocalShareEnd::Done(vec![glam::Vec3::ONE])
                }
            },
            |rx| {
                // Waits for the share's end; there is a sum only of a finished one.
                assert_eq!(rx.recv().is_ok(), !stopped && !refused);
                (completed_reclaiming(reclaimed), Some(300.0))
            },
            || started + Duration::from_millis(clock.load(Ordering::Relaxed)),
        );
        if let Some(fault) = &fault {
            assert!(fault.reached());
        }
        assert_eq!(remote::share_limit(&stamp), limit, "{address}");
        assert_eq!(planned_viewer_share(&stamp, 16, 100), share, "{address}");
    }
}

#[test]
fn a_computer_that_was_busy_gets_its_share_back() {
    use std::sync::atomic::AtomicU64;
    let stamp = stamp_of("busy-computer-test.invalid:7878");
    record_split_rates(&stamp, 16, Some(1.0), Some(300.0));
    assert_eq!(planned_viewer_share(&stamp, 16, 100), 0);
    let started = Instant::now();
    let clock = AtomicU64::new(0);
    let now = || started + Duration::from_millis(clock.load(Ordering::Relaxed));

    let done = AtomicU32::new(0);
    let (_, failure) = run_contribution(
        &stamp,
        (16, 0, 100),
        &done,
        CancelOnDrop::new(),
        || {
            done.store(8, Ordering::Relaxed);
            clock.fetch_add(80, Ordering::Relaxed);
            LocalShareEnd::Done(vec![glam::Vec3::ONE])
        },
        |rx| {
            assert!(rx.recv().is_ok());
            (completed(), Some(300.0))
        },
        now,
    );
    assert_eq!(failure, None);
    assert_eq!(split_rates(&stamp, 16).0, Some(100.0));
    assert_eq!(remote::share_limit(&stamp), None);
    assert_eq!(planned_viewer_share(&stamp, 16, 100), 25);

    let stop = CancelOnDrop::new();
    let flag = stop.shared();
    let done = AtomicU32::new(0);
    run_contribution(
        &stamp,
        (16, 0, 100),
        &done,
        stop,
        || {
            // The bound turns a flag that is never raised into a failure, not a hang.
            for _ in 0..20_000_000_u32 {
                if flag.load(Ordering::Relaxed) {
                    break;
                }
                thread::yield_now();
            }
            assert!(flag.load(Ordering::Relaxed));
            done.store(2, Ordering::Relaxed);
            clock.fetch_add(2_000, Ordering::Relaxed);
            LocalShareEnd::Stopped
        },
        |_rx| (completed(), Some(300.0)),
        now,
    );
    assert_eq!(split_rates(&stamp, 16).0, Some(1.0));
    assert_eq!(planned_viewer_share(&stamp, 16, 100), 0);
}

/// Fails when a limit under the smallest share is never raised again: nothing is reserved then,
/// so only a measurement can give the share back.
#[test]
fn a_measurement_in_time_raises_the_limit_of_a_late_share() {
    use std::sync::atomic::AtomicU64;
    let stamp = stamp_of("limited-computer-test.invalid:7878");
    record_split_rates(&stamp, 16, Some(100.0), Some(300.0));
    record_share_arrival(&stamp, 4, 64, true);
    assert_eq!(planned_viewer_share(&stamp, 16, 64), 0);
    let started = Instant::now();
    let clock = AtomicU64::new(0);
    let measure = |finished: bool| {
        let done = AtomicU32::new(0);
        run_contribution(
            &stamp,
            (16, 0, 64),
            &done,
            CancelOnDrop::new(),
            || {
                done.store(8, Ordering::Relaxed);
                clock.fetch_add(80, Ordering::Relaxed);
                if finished {
                    LocalShareEnd::Done(vec![glam::Vec3::ONE])
                } else {
                    LocalShareEnd::Stopped
                }
            },
            |rx| {
                assert_eq!(rx.recv().is_ok(), finished);
                (completed(), Some(300.0))
            },
            || started + Duration::from_millis(clock.load(Ordering::Relaxed)),
        );
        remote::share_limit(&stamp)
    };
    assert_eq!(measure(false), Some(0.03125));
    assert_eq!(measure(true), Some(0.0625));
    assert_eq!(planned_viewer_share(&stamp, 16, 64), 4);
}

#[test]
fn a_computer_without_a_share_is_measured_at_growing_intervals() {
    let mut without = 0;
    assert!(!measure_now(false, true, &mut without));
    assert!(!measure_now(true, false, &mut without));
    assert_eq!(without, 0);
    let measured: Vec<u32> = (1..=16)
        .filter(|_| measure_now(true, true, &mut without))
        .collect();
    assert_eq!(measured, [1, 2, 4, 8, 16]);
    without = u32::MAX;
    assert!(!measure_now(true, true, &mut without));
    assert_eq!(without, u32::MAX);
}

#[test]
fn a_nonsense_count_from_the_coordinator_neither_overflows_nor_sets_a_rate() {
    let mut messages = Vec::new();
    for (remote_done, local_done) in [(u32::MAX, 5), (90, 5), (98, 5), (0, 0)] {
        report_combined_progress(
            &mut |message| messages.push(message),
            remote_done,
            local_done,
            100,
            None,
        );
    }
    let ticks: Vec<(u32, u32)> = messages
        .into_iter()
        .map(|message| {
            let ExportProgress::Tracing(tick) = message else {
                panic!("not a tracing tick");
            };
            (tick.samples_done, tick.fraction.to_bits())
        })
        .collect();
    assert_eq!(
        ticks,
        [
            (100, 1.0_f32.to_bits()),
            (95, 0.95_f32.to_bits()),
            (100, 1.0_f32.to_bits()),
            (0, 0.0_f32.to_bits()),
        ]
    );

    let half_a_second = Duration::from_millis(500);
    for (count, rate) in [
        (89, None),
        (90, Some(180.0)),
        (100, Some(180.0)),
        (101, None),
        (u32::MAX, None),
    ] {
        assert_eq!(
            coordinator_rate(count, 90, 100, half_a_second),
            rate,
            "{count}"
        );
    }
    assert!(coordinator_rate(90, 90, 100, Duration::ZERO).is_some_and(f64::is_finite));
}

#[test]
fn a_panic_on_the_request_side_stops_the_local_share() {
    let stamp = stamp_of("panicking-request-test.invalid:7878");
    let stop = CancelOnDrop::new();
    let flag = stop.shared();
    let seen = AtomicBool::new(false);
    let (begun_tx, begun_rx) = mpsc::channel();
    let result = catch_unwind(AssertUnwindSafe(|| {
        run_contribution(
            &stamp,
            (16, 10, 100),
            &AtomicU32::new(0),
            stop,
            || {
                begun_tx.send(()).unwrap();
                // The bound turns a flag that is never raised into a failure, not a hang.
                for _ in 0..20_000_000_u32 {
                    if flag.load(Ordering::Relaxed) {
                        seen.store(true, Ordering::Relaxed);
                        break;
                    }
                    thread::yield_now();
                }
                LocalShareEnd::Stopped
            },
            |_rx| {
                begun_rx.recv().unwrap();
                panic!("the request died")
            },
            Instant::now,
        )
    }));
    let Err(payload) = result else {
        panic!("the panic of the request goes on");
    };
    assert_eq!(panic_text(&*payload), "the request died");
    assert!(seen.load(Ordering::Relaxed));
}

#[test]
fn a_refused_local_share_leaves_the_request_alone() {
    let stamp = stamp_of("refused-final-picture-share-test.invalid:7878");
    let stop = CancelOnDrop::new();
    let flag = stop.shared();
    let traced = AtomicBool::new(false);
    let fault = refuse_next_thread("final-picture-share");
    let (outcome, failure) = run_contribution(
        &stamp,
        (16, 10, 100),
        &AtomicU32::new(0),
        stop,
        || {
            traced.store(true, Ordering::Relaxed);
            LocalShareEnd::Stopped
        },
        |rx| {
            assert_eq!(rx.recv(), Err(mpsc::RecvError));
            (completed(), None)
        },
        Instant::now,
    );
    assert!(fault.reached());
    assert!(!traced.load(Ordering::Relaxed));
    assert_eq!(outcome, completed());
    assert!(failure.is_some_and(|reason| reason.starts_with(
        "The local lanes did not start: the worker thread could not be created ("
    )));
    assert_eq!(split_rates(&stamp, 16).0, None);
    assert!(flag.load(Ordering::Relaxed));
}

/// Only a finished sum reaches the request, and the reason of a failed share comes back.
#[test]
fn the_fork_hands_out_the_reason_of_a_failed_share() {
    use std::sync::atomic::AtomicU64;

    for (name, end, expected) in [
        (
            "done",
            LocalShareEnd::Done(vec![glam::Vec3::ONE]),
            None::<String>,
        ),
        ("stopped", LocalShareEnd::Stopped, None),
        (
            "failed",
            LocalShareEnd::Failed("no".to_owned()),
            Some("no".to_owned()),
        ),
    ] {
        let stamp = stamp_of(&format!("final-picture-share-{name}-test.invalid:7878"));
        let clock = AtomicU64::new(0);
        let done = AtomicU32::new(0);
        let started = Instant::now();
        let mut got = None;
        let (_, failure) = run_contribution(
            &stamp,
            (16, 10, 100),
            &done,
            CancelOnDrop::new(),
            || {
                done.store(10, Ordering::Relaxed);
                clock.fetch_add(250, Ordering::Relaxed);
                end
            },
            |rx| {
                got = Some(rx.recv());
                (completed(), Some(120.0))
            },
            || started + Duration::from_millis(clock.load(Ordering::Relaxed)),
        );
        assert_eq!(failure, expected, "{name}");
        if name == "done" {
            assert_eq!(
                got,
                Some(Ok((vec![glam::Vec3::ONE], Duration::from_millis(250))))
            );
            assert_eq!(split_rates(&stamp, 16), (Some(40.0), Some(120.0)));
        } else {
            assert_eq!(got, Some(Err(mpsc::RecvError)), "{name}");
        }
    }
}

#[test]
fn a_reused_sweep_keeps_its_stamp_until_the_worker_identity_changes() {
    let old = WorkerSettings {
        address: "final-picture-sweep-test.invalid:7878".into(),
        cert_dir: "old-certs".into(),
        ..WorkerSettings::default()
    };
    let next = WorkerSettings {
        cert_dir: "new-certs".into(),
        ..old.clone()
    };
    let mut carry = AccumulationCarry::default();
    carry.bind_final_picture_worker(Some(&old));
    carry.final_picture_transfer = FinalPictureTransferMemory::Declined;

    remote::forget_final_picture_refusals(Some(&old), Some(&next));
    carry.bind_final_picture_worker(Some(&old));
    assert!(carry.final_picture_transfer.declined());
    let stale_stamp = carry.final_picture_worker.as_ref().unwrap();
    remember_final_picture_refused(stale_stamp);
    assert!(!final_picture_refused(&remote::stamp_final_picture(&old)));

    carry.bind_final_picture_worker(Some(&next));
    assert!(!carry.final_picture_transfer.declined());
    assert!(carry.final_picture_worker.as_ref().unwrap().matches(&next));
}

fn scene() -> SceneSnapshot {
    SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves")
}

#[test]
fn only_local_plus_remote_with_the_switch_on_renders_a_share() {
    for (target, switch, share) in [
        (ComputeTarget::Both, true, true),
        (ComputeTarget::Both, false, false),
        (ComputeTarget::RemoteOnly, true, false),
        (ComputeTarget::RemoteOnly, false, false),
        (ComputeTarget::LocalOnly, true, false),
        (ComputeTarget::LocalOnly, false, false),
    ] {
        assert_eq!(
            contribution_allowed(target, switch),
            share,
            "{target:?} {switch}"
        );
    }
}

/// The request and the local lanes trace with one estimator: a local lane without an explicit
/// one takes the process default.
#[test]
fn the_request_and_the_local_share_use_the_same_estimator() {
    let state = remote::scene_state_from_snapshot(&scene(), 8, 6, 0.3, 0.2);
    assert_eq!(
        state.estimator,
        pleochroma::optics::raytracer::default_estimator()
    );
}
