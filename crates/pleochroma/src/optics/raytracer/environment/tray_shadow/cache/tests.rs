use super::*;
use crate::renderer::gpu_backend::callback_watchdog::{mode, report, supervise};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        atomic::AtomicUsize,
        mpsc::{self, Receiver},
    },
    time::Instant,
};

const DEADLINE: Duration = Duration::from_secs(5);

fn map(key: TrayShadowKey) -> SharedMap {
    Arc::new(TrayShadowMap::from_parts(
        0.0,
        [0.0; 2],
        1.0,
        1,
        vec![1.0; super::super::TRAY_SHADOW_BANDS],
        vec![[1.0; 3]],
        key,
    ))
}

fn receive<T>(receiver: &Receiver<T>) -> T {
    receiver
        .recv_timeout(DEADLINE)
        .expect("cache schedule deadline")
}

fn wait_for_followers(cache: &ShadowCache, key: TrayShadowKey, count: usize) {
    let deadline = Instant::now() + DEADLINE;
    loop {
        {
            let state = cache.state.lock().unwrap();
            let flight = &state
                .active
                .iter()
                .find(|entry| entry.key == key)
                .unwrap()
                .flight;
            let joined = Arc::strong_count(flight);
            drop(state);
            if joined >= 2 + count {
                return;
            }
        }
        assert!(Instant::now() < deadline, "followers never joined");
        thread::yield_now();
    }
}

fn cold_requests_coalesce_and_cancellation_is_local_to_one_waiter() {
    let cache = ShadowCache::new();
    let key = TrayShadowKey(1);
    let cancel = AtomicBool::new(false);
    let cancelled_waiter = AtomicBool::new(false);
    let builds = AtomicUsize::new(0);
    let (entered, observed) = mpsc::channel();
    let (release, blocker) = mpsc::channel();
    let (complete, cancelled) = mpsc::channel();
    thread::scope(|scope| {
        let (shared, leader_cancel, attempts) = (&cache, &cancel, &builds);
        let leader = scope.spawn(move || {
            shared
                .get_or_build(key, leader_cancel, &mut |_| {}, |_| {
                    attempts.fetch_add(1, Ordering::Relaxed);
                    entered.send(()).unwrap();
                    receive(&blocker);
                    Ok(map(key))
                })
                .unwrap()
        });
        receive(&observed);
        let followers: Vec<_> = (0..3)
            .map(|_| {
                scope.spawn(|| {
                    cache
                        .get_or_build(key, &cancel, &mut |_| {}, |_| {
                            panic!("duplicate cold build")
                        })
                        .unwrap()
                })
            })
            .collect();
        scope.spawn(|| {
            complete
                .send(
                    cache.get_or_build(key, &cancelled_waiter, &mut |_| {}, |_| {
                        panic!("cancelled waiter built")
                    }),
                )
                .unwrap();
        });
        wait_for_followers(&cache, key, 4);
        cancelled_waiter.store(true, Ordering::Relaxed);
        assert!(matches!(receive(&cancelled), Err(TrayShadowOff::Cancelled)));
        assert_eq!(builds.load(Ordering::Relaxed), 1);
        release.send(()).unwrap();
        let published = leader.join().unwrap();
        for follower in followers {
            assert!(Arc::ptr_eq(&published, &follower.join().unwrap()));
        }
    });
}

fn failed_leader_wakes_follower(failure: Option<TrayShadowOff>) {
    let cache = ShadowCache::new();
    let key = TrayShadowKey(2);
    let cancel = AtomicBool::new(false);
    let cancelled_leader = AtomicBool::new(false);
    let (entered, observed) = mpsc::channel();
    let (release, blocker) = mpsc::channel();
    thread::scope(|scope| {
        let (shared, leader_cancel) = (&cache, &cancelled_leader);
        let leader = scope.spawn(move || {
            catch_unwind(AssertUnwindSafe(|| {
                shared.get_or_build(
                    key,
                    leader_cancel,
                    &mut |_| assert!(failure.is_some(), "injected callback panic"),
                    |progress| {
                        entered.send(()).unwrap();
                        receive(&blocker);
                        progress(0.5);
                        if failure == Some(TrayShadowOff::Cancelled) {
                            check_cancel(leader_cancel)?;
                        }
                        Err(TrayShadowOff::DegenerateStone)
                    },
                )
            }))
        });
        receive(&observed);
        let follower = scope.spawn(|| {
            cache
                .get_or_build(key, &cancel, &mut |_| {}, |_| Ok(map(key)))
                .unwrap()
        });
        wait_for_followers(&cache, key, 1);
        if failure == Some(TrayShadowOff::Cancelled) {
            cancelled_leader.store(true, Ordering::Relaxed);
        }
        release.send(()).unwrap();
        let leader = leader.join().unwrap();
        if let Some(expected) = failure {
            assert!(matches!(leader.unwrap(), Err(observed) if observed == expected));
        } else {
            assert!(leader.is_err());
        }
        let recovered = follower.join().unwrap();
        let cached = cache
            .get_or_build(key, &cancel, &mut |_| {}, |_| panic!("lost retry"))
            .unwrap();
        assert!(Arc::ptr_eq(&recovered, &cached));
    });
}

fn cancelled_or_unwinding_builds_release_the_key_for_a_waiting_retry() {
    failed_leader_wakes_follower(Some(TrayShadowOff::DegenerateStone));
    failed_leader_wakes_follower(Some(TrayShadowOff::Cancelled));
    failed_leader_wakes_follower(None);
}

fn distinct_keys_and_warm_requests_progress_and_callback_cold_requests_decline() {
    let cache = ShadowCache::new();
    let cancel = AtomicBool::new(false);
    let (entered, observed) = mpsc::channel();
    let (warm_done, warm) = mpsc::channel();
    let hot = TrayShadowKey(10);
    let cached = cache
        .get_or_build(hot, &cancel, &mut |_| {}, |_| Ok(map(hot)))
        .unwrap();
    let (releases, blockers): (Vec<_>, Vec<_>) =
        (0..MAX_DISTINCT_BUILDS).map(|_| mpsc::channel()).unzip();
    thread::scope(|scope| {
        for (index, blocker) in blockers.into_iter().enumerate() {
            let key = TrayShadowKey(20 + index as u64);
            let entered = entered.clone();
            let cache = &cache;
            let cancel = &cancel;
            scope.spawn(move || {
                let progress = &mut |_| {
                    let nested =
                        cache.get_or_build(key, cancel, &mut |_| {}, |_| panic!("reentrant build"));
                    assert!(matches!(nested, Err(TrayShadowOff::Cancelled)));
                    let warm = cache
                        .get_or_build(hot, cancel, &mut |_| {}, |_| panic!("reentrant warm miss"));
                    assert!(warm.is_ok());
                };
                cache
                    .get_or_build(key, cancel, progress, |progress| {
                        progress(0.5);
                        entered.send(()).unwrap();
                        receive(&blocker);
                        Ok(map(key))
                    })
                    .unwrap();
            });
        }
        for _ in 0..MAX_DISTINCT_BUILDS {
            receive(&observed);
        }
        scope.spawn(|| {
            let hit = cache
                .get_or_build(hot, &cancel, &mut |_| {}, |_| panic!("warm miss"))
                .unwrap();
            warm_done.send(hit).unwrap();
        });
        assert!(Arc::ptr_eq(&cached, &receive(&warm)));
        let extra_cancel = AtomicBool::new(false);
        let key = TrayShadowKey(50);
        let started = Instant::now();
        thread::scope(|inner| {
            let blocked = inner.spawn(|| {
                let result = cache.get_or_build(key, &extra_cancel, &mut |_| {}, |_| {
                    panic!("build limit exceeded")
                });
                assert!(matches!(result, Err(TrayShadowOff::Cancelled)));
            });
            while cache.slot_waiters.load(Ordering::Relaxed) == 0 {
                assert!(
                    started.elapsed() < DEADLINE,
                    "third key never waited on the bound"
                );
                thread::yield_now();
            }
            assert_eq!(
                cache.state.lock().unwrap().active.len(),
                MAX_DISTINCT_BUILDS
            );
            extra_cancel.store(true, Ordering::Relaxed);
            blocked.join().unwrap();
            assert!(started.elapsed() < DEADLINE);
        });
        for release in releases {
            release.send(()).unwrap();
        }
    });
}

#[test]
#[ignore = "launched by the native callback watchdog"]
fn tray_shadow_cache_child() {
    let Some(mode) = mode() else { return };
    report("ready");
    if mode == "retain-lock" {
        let cache = ShadowCache::new();
        let held = cache.state.lock().unwrap();
        let cancel = AtomicBool::new(false);
        let _ = cache.get_or_build(TrayShadowKey(1), &cancel, &mut |_| {}, |_| {
            panic!("retained lock")
        });
        drop(held);
        panic!("probe bypassed intentionally retained lock");
    }
    assert_eq!(mode, "single-flight");
    cold_requests_coalesce_and_cancellation_is_local_to_one_waiter();
    report("coalesced");
    cancelled_or_unwinding_builds_release_the_key_for_a_waiting_retry();
    report("retry-recovered");
    distinct_keys_and_warm_requests_progress_and_callback_cold_requests_decline();
    report("cold-and-warm-independent");
    super::super::tests_build::a_panicking_photon_reducer_releases_worker_scopes();
    report("reducer-recovered");
}

#[test]
fn tray_shadow_single_flight_and_shutdown_under_deadline() {
    let fixture = concat!(module_path!(), "::tray_shadow_cache_child");
    let positive = supervise(fixture, "single-flight", DEADLINE, DEADLINE);
    assert!(
        positive.status.success() && !positive.timed_out,
        "{positive:?}"
    );
    assert_eq!(
        positive.events,
        [
            "ready",
            "coalesced",
            "retry-recovered",
            "cold-and-warm-independent",
            "reducer-recovered"
        ]
    );
    let negative = supervise(fixture, "retain-lock", DEADLINE, Duration::from_secs(1));
    assert!(
        negative.timed_out && !negative.status.success(),
        "{negative:?}"
    );
    assert_eq!(negative.events, ["ready"]);
}
