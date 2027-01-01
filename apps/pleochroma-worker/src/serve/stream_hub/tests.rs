//! The hub's credits, round-robin fairness and routing, driven with a fake stream.

use super::{
    BatchSetup, FALLBACK_RING, HubPlan, MIN_CREDITS, credits_default, credits_per_connection,
    credits_total,
    mux::{Delivery, HubCore, Next, RoundRobin, pump},
    plan_hub, session_credits,
};
use std::{
    sync::{Arc, atomic::AtomicBool},
    thread,
    time::Duration,
};

/// What the hub does as the own lane changes, every case without an adapter.
#[test]
fn the_hub_follows_the_lane_open_keep_reopen_close() {
    use crate::cli::ComputeMode::{Hybrid, OnlyCpu, OnlyGpu};
    // The first switch-on in a GPU mode opens it.
    assert_eq!(plan_hub(None, true, Hybrid, Some(1)), HubPlan::Open);
    assert_eq!(plan_hub(None, true, OnlyGpu, Some(1)), HubPlan::Open);
    // The same backend keeps it, also after a change that leaves the engines as they were.
    assert_eq!(plan_hub(Some(1), true, Hybrid, Some(1)), HubPlan::Keep);
    assert_eq!(plan_hub(Some(1), true, OnlyGpu, Some(1)), HubPlan::Keep);
    // A different backend (the GPU was acquired again) replaces it.
    assert_eq!(plan_hub(Some(1), true, Hybrid, Some(2)), HubPlan::Reopen);
    // CPU only, a lane that is off, or a backend without an adapter close it.
    assert_eq!(plan_hub(Some(1), true, OnlyCpu, Some(1)), HubPlan::Close);
    assert_eq!(plan_hub(Some(1), false, Hybrid, Some(1)), HubPlan::Close);
    assert_eq!(plan_hub(Some(1), true, Hybrid, None), HubPlan::Close);
    // Nothing to close, and nothing to open for a lane that needs none.
    assert_eq!(plan_hub(None, false, Hybrid, Some(1)), HubPlan::Close);
    assert_eq!(plan_hub(None, true, OnlyCpu, Some(1)), HubPlan::Close);
    assert_eq!(plan_hub(None, true, Hybrid, None), HubPlan::Close);
}

/// Refreshing with a backend without an adapter leaves no hub and the default credits.
#[test]
fn a_backend_without_an_adapter_leaves_no_hub() {
    use pleochroma::renderer::gpu_backend::GpuBackend;
    let gpu = Arc::new(GpuBackend::disabled());
    let setup = BatchSetup::default();
    setup.refresh(&gpu, crate::cli::ComputeMode::Hybrid, true);
    assert_eq!(
        setup.credits_for_new_connection(),
        u16::try_from(credits_default(FALLBACK_RING)).unwrap()
    );
}

/// The production linger is 10 s and the setup carries the setting that sessions read.
/// Fails if the default changes, or `with_linger` / `linger` stop round-tripping.
#[test]
fn the_batch_setup_carries_the_linger_setting() {
    assert_eq!(BatchSetup::default().linger(), Duration::from_secs(10));
    let short = BatchSetup::default().with_linger(Duration::from_millis(5));
    assert_eq!(short.linger(), Duration::from_millis(5));
}

/// `(connection index, item number)`: the tag of a test item.
type Tag = (usize, u32);

type Core = HubCore<Tag, u32, u32>;

/// A tiny deterministic generator, so the "random" item counts are the same on every run.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % bound
    }
}

fn never() -> bool {
    false
}

#[test]
fn credits_default_to_twice_the_ring_plus_four_and_share_the_total() {
    assert_eq!(credits_default(3), 10);
    assert_eq!(credits_default(2), 8);
    assert_eq!(credits_total(3), 40);
    // One to four connections each get the default (the total divides to at least it).
    for active in 1..=4 {
        assert_eq!(
            credits_per_connection(3, active),
            10,
            "{active} connections"
        );
    }
    // Beyond that the total is shared.
    assert_eq!(credits_per_connection(3, 5), 8);
    assert_eq!(credits_per_connection(3, 8), 5);
    assert_eq!(credits_per_connection(3, 10), 4);
}

#[test]
fn credits_never_fall_below_the_floor_and_zero_connections_count_as_one() {
    assert_eq!(credits_per_connection(3, 1000), MIN_CREDITS);
    assert_eq!(credits_per_connection(2, 64), MIN_CREDITS);
    assert_eq!(credits_per_connection(3, 0), credits_default(3));
}

#[test]
fn a_setup_without_a_hub_grants_the_default_credits() {
    let setup = BatchSetup::default();
    let default = u16::try_from(credits_default(FALLBACK_RING)).expect("the default is small");
    assert!(default > 0, "every connection is granted credits");
    assert_eq!(setup.credits_for_new_connection(), default);
    // The handshake granted nothing: the default applies.
    assert_eq!(session_credits(&setup, 0), default);
}

#[test]
fn granted_credits_win_over_the_default() {
    let setup = BatchSetup::default();
    assert_eq!(session_credits(&setup, 6), 6);
}

#[test]
fn lanes_are_served_in_turn_and_an_empty_lane_is_skipped() {
    let mut mux = RoundRobin::new();
    for conn in 0..3 {
        mux.add_lane(conn, 8);
    }
    for item in 0..3_u32 {
        for conn in 0..2_u64 {
            assert!(mux.push(conn, item).is_ok());
        }
    }
    // Lane 2 stays empty: the other two alternate.
    let served: Vec<u64> = std::iter::from_fn(|| mux.pop().map(|(conn, _)| conn)).collect();
    assert_eq!(served, vec![0, 1, 0, 1, 0, 1]);
    assert_eq!(mux.pop().map(|(conn, _)| conn), None);
}

#[test]
fn a_full_lane_refuses_and_an_unknown_lane_refuses_with_the_item_back() {
    let mut mux = RoundRobin::new();
    mux.add_lane(7, 2);
    assert!(mux.push(7, 1).is_ok());
    assert!(mux.push(7, 2).is_ok());
    assert!(!mux.has_room(7));
    assert!(matches!(
        mux.push(7, 3),
        Err(super::mux::PushError::Full(3))
    ));
    assert!(matches!(
        mux.push(9, 4),
        Err(super::mux::PushError::Unknown(4))
    ));
}

#[test]
fn removing_a_lane_returns_its_items_and_keeps_the_turn_order() {
    let mut mux = RoundRobin::new();
    for conn in 0..3 {
        mux.add_lane(conn, 8);
        assert!(mux.push(conn, conn * 10).is_ok());
        assert!(mux.push(conn, conn * 10 + 1).is_ok());
    }
    assert_eq!(mux.pop().map(|(conn, _)| conn), Some(0));
    // The cursor sits on lane 1; removing lane 0 (behind it) must not skip lane 1.
    assert_eq!(mux.remove_lane(0), vec![1]);
    assert_eq!(mux.pop().map(|(conn, _)| conn), Some(1));
    assert_eq!(mux.pop().map(|(conn, _)| conn), Some(2));
    assert_eq!(mux.remove_lane(9), [] as [u64; 0]);
    assert_eq!(mux.lane_count(), 2);
}

#[test]
fn three_connections_with_random_counts_are_each_served_within_one_turn() {
    const CONNECTIONS: usize = 3;
    let mut random = Lcg(0x5EED);
    let core = Core::new();
    let mut remaining = [0_usize; CONNECTIONS];
    let mut conn_ids = Vec::new();
    let mut receivers = Vec::new();
    for _ in 0..CONNECTIONS {
        let (conn, rx) = core.register(64);
        conn_ids.push(conn);
        receivers.push(rx);
    }
    for (index, &conn) in conn_ids.iter().enumerate() {
        let count = 5 + usize::try_from(random.below(40)).expect("a small count");
        remaining[index] = count;
        for item in 0..count {
            let number = u32::try_from(item).expect("a small count");
            core.submit(conn, (index, number), number, &never)
                .expect("the lane has room");
        }
    }
    let mut since = [0_usize; CONNECTIONS];
    let mut served_total = 0;
    while let Next::Item(id, _) = core.next(Some(Duration::ZERO)) {
        // Which connection owns `id` is known from the delivery tag below; here track by
        // deliver-and-receive so the routing is exercised too.
        core.deliver(id, 0);
        let (served, _) = receivers
            .iter()
            .enumerate()
            .find_map(|(index, rx)| rx.try_recv().ok().map(|delivery| (index, delivery)))
            .expect("one delivery arrives per item");
        remaining[served] -= 1;
        since[served] = 0;
        for other in 0..CONNECTIONS {
            if other != served && remaining[other] > 0 {
                since[other] += 1;
                assert!(
                    since[other] < CONNECTIONS,
                    "connection {other} waited behind {} items",
                    since[other]
                );
            }
        }
        served_total += 1;
    }
    assert_eq!(remaining, [0; CONNECTIONS]);
    assert!(served_total >= 15);
}

#[test]
fn every_outcome_reaches_the_connection_request_and_item_that_asked() {
    let core = Core::new();
    let mut receivers = Vec::new();
    let mut conn_ids = Vec::new();
    for _ in 0..3 {
        let (conn, rx) = core.register(32);
        conn_ids.push(conn);
        receivers.push(rx);
    }
    let mut random = Lcg(42);
    let mut expected: Vec<Vec<Tag>> = vec![Vec::new(); 3];
    for round in 0..30_u32 {
        let index = usize::try_from(random.below(3)).expect("a small index");
        let tag = (index, round);
        core.submit(conn_ids[index], tag, round, &never)
            .expect("room");
        expected[index].push(tag);
    }
    // A fake stream: takes each item and answers it with `body * 10`.
    while let Next::Item(id, body) = core.next(Some(Duration::ZERO)) {
        core.deliver(id, body * 10);
    }
    for (index, rx) in receivers.iter().enumerate() {
        let got: Vec<Delivery<Tag, u32>> = rx.try_iter().collect();
        let tags: Vec<Tag> = got.iter().map(|delivery| delivery.tag).collect();
        assert_eq!(tags, expected[index], "connection {index}");
        for delivery in &got {
            assert_eq!(delivery.outcome, delivery.tag.1 * 10);
        }
    }
    assert_eq!(core.open_routes(), 0);
}

#[test]
fn a_full_lane_blocks_a_submit_until_the_pump_makes_room() {
    let core = Arc::new(Core::new());
    let (conn, _deliveries) = core.register(1);
    core.submit(conn, (0, 0), 0, &never).expect("room");
    let submitter = Arc::clone(&core);
    let blocked = crate::blocks::thread_start::spawn_named("test-hub-submit", move || {
        submitter.submit(conn, (0, 1), 1, &never).is_ok()
    })
    .expect("the submit thread starts");
    // The lane holds one: the second submit can queue only after the first item is taken,
    // however the two threads interleave.
    let Next::Item(_, first) = core.next(None) else {
        panic!("the first item is queued");
    };
    assert_eq!(first, 0);
    assert!(blocked.join().expect("the submitter ends"));
    let Next::Item(_, second) = core.next(None) else {
        panic!("the second item is queued");
    };
    assert_eq!(second, 1);
}

/// A submit that waits for room has no poll interval: it tested its give-up condition
/// once before waiting and does not test it again until something wakes it. A cancel (the flag,
/// then `wake_submitters`) ends the wait and hands the item back.
#[test]
fn a_blocked_submit_wakes_on_cancel_and_not_before() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let core = Arc::new(Core::new());
    let (conn, _deliveries) = core.register(1);
    core.submit(conn, (0, 0), 0, &never).expect("room");
    let cancel = Arc::new(AtomicBool::new(false));
    let looks = Arc::new(AtomicUsize::new(0));
    let submitter = {
        let (core, cancel, looks) = (Arc::clone(&core), Arc::clone(&cancel), Arc::clone(&looks));
        crate::blocks::thread_start::spawn_named("test-hub-submit", move || {
            core.submit(conn, (0, 1), 1, &|| {
                looks.fetch_add(1, Ordering::SeqCst);
                cancel.load(Ordering::SeqCst)
            })
        })
        .expect("the submit thread starts")
    };
    while core.waiting_submits() == 0 {
        thread::yield_now();
    }
    assert_eq!(looks.load(Ordering::SeqCst), 1, "tested once, then waiting");
    assert!(!submitter.is_finished());
    cancel.store(true, Ordering::SeqCst);
    core.wake_submitters();
    assert_eq!(submitter.join().expect("the submitter ends"), Err(1));
    assert_eq!(
        looks.load(Ordering::SeqCst),
        2,
        "tested again only after the wake"
    );
    assert_eq!(core.waiting_submits(), 0);
    assert_eq!(core.open_routes(), 1, "the refused item left no route");
}

/// A pump with nothing queued blocks on the condition (no timed polling) and is woken
/// by the item itself; the item arrives through that wake-up, never through a poll.
#[test]
fn an_idle_pump_waits_for_the_item_without_a_timeout() {
    let core = Arc::new(Core::new());
    let (conn, _deliveries) = core.register(2);
    let (ready, started) = std::sync::mpsc::channel();
    let waiting = Arc::clone(&core);
    let pump_side = crate::blocks::thread_start::spawn_named("test-hub-pump", move || {
        ready.send(()).expect("the test listens");
        match waiting.next(None) {
            Next::Item(_, body) => Some(body),
            Next::Idle | Next::Closed => None,
        }
    })
    .expect("the pump thread starts");
    started.recv().expect("the pump thread started");
    core.submit(conn, (0, 0), 41, &never).expect("room");
    assert_eq!(pump_side.join().expect("the pump side ends"), Some(41));
}

/// Neither the pump nor the router polls: the pump asks for the next item with no limit and
/// the hub never sleeps a step. Fails when `pump` waits with a timeout or a sleep returns.
#[test]
fn the_pump_asks_for_the_next_item_without_a_limit_and_the_hub_never_sleeps() {
    let source = include_str!("mux.rs").replace('\r', "");
    let pump = source.split("pub fn pump<").nth(1).expect("the pump");
    assert!(pump.contains("match core.next(None) {"), "{pump}");
    assert_eq!(pump.matches("core.next(").count(), 1);
    assert!(!source.contains("thread::sleep"), "the hub sleeps a step");
}

/// The router's wait while no stream is open ends at the close, not after its limit,
/// and an open hub reports `false` once the limit has passed. A submit's wake-up (`work`) is
/// not taken by it: the pump still receives the item.
#[test]
fn the_routers_wait_ends_at_the_close_and_leaves_the_pumps_wakeup_alone() {
    let core = Arc::new(Core::new());
    assert!(
        !core.wait_closed(Duration::ZERO),
        "an open hub, limit passed"
    );
    let (conn, _deliveries) = core.register(2);
    let waiting = Arc::clone(&core);
    let router = crate::blocks::thread_start::spawn_named("test-hub-router", move || {
        waiting.wait_closed(Duration::from_secs(3600))
    })
    .expect("the router thread starts");
    core.submit(conn, (0, 0), 5, &never).expect("room");
    assert!(matches!(core.next(None), Next::Item(_, 5)));
    core.close();
    assert!(
        router.join().expect("the router ends"),
        "closed ends the wait"
    );
}

/// With a stream open the router has ONE wait, the hub's inbox, with no timeout. The
/// close ends it: the event is queued by `close`, so the wait ends whether the router was
/// already blocked or comes later (the order of the channel decides, no clock). Fails when
/// `close` stops posting into the inbox.
#[test]
fn closing_the_hub_ends_the_routers_wait_for_an_open_stream() {
    use super::mux::{RouterEvent, wait_event};
    let core = Arc::new(Core::new());
    let inbox = core.take_router_inbox().expect("the inbox is there once");
    assert!(
        core.take_router_inbox().is_none(),
        "only the router takes it"
    );
    let router = crate::blocks::thread_start::spawn_named("test-hub-router-inbox", move || {
        wait_event(&inbox)
    })
    .expect("the router thread starts");
    core.close();
    assert_eq!(router.join().expect("the router ends"), RouterEvent::Closed);
}

/// An outcome posted by the stream ends the router's wait too, and the order of the
/// inbox is kept: an outcome posted before the close is seen before it, the stream's end
/// after. Fails when outcomes and the close travel on different waits.
#[test]
fn an_outcome_from_the_stream_ends_the_routers_wait_and_keeps_its_order_with_the_close() {
    use super::mux::{RouterEvent, wait_event};
    let core = Core::new();
    let inbox = core.take_router_inbox().expect("the inbox");
    let stream_side = core.events();
    stream_side
        .send(RouterEvent::Outcome(7))
        .expect("the router listens");
    assert_eq!(wait_event(&inbox), RouterEvent::Outcome(7));

    stream_side
        .send(RouterEvent::Outcome(8))
        .expect("the router listens");
    core.close();
    stream_side
        .send(RouterEvent::StreamEnded(0))
        .expect("the router listens");
    assert_eq!(wait_event(&inbox), RouterEvent::Outcome(8));
    assert_eq!(wait_event(&inbox), RouterEvent::Closed);
    assert_eq!(wait_event(&inbox), RouterEvent::StreamEnded(0));
}

/// Closing the hub ends an unlimited wait of the pump at once, and an empty `Some`
/// wait still reports [`Next::Idle`].
#[test]
fn closing_the_hub_ends_an_unlimited_wait_and_a_limited_wait_reports_idle() {
    let core = Arc::new(Core::new());
    assert!(matches!(core.next(Some(Duration::ZERO)), Next::Idle));
    let waiting = Arc::clone(&core);
    let pump_side = crate::blocks::thread_start::spawn_named("test-hub-pump", move || {
        matches!(waiting.next(None), Next::Closed)
    })
    .expect("the pump thread starts");
    core.close();
    assert!(pump_side.join().expect("the pump side ends"));
}

#[test]
fn a_submit_gives_up_on_a_full_lane_and_hands_the_item_back() {
    let core = Core::new();
    let (conn, _deliveries) = core.register(1);
    core.submit(conn, (0, 0), 7, &never).expect("room");
    let cancel = AtomicBool::new(true);
    let give_up = || cancel.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(core.submit(conn, (0, 1), 8, &give_up), Err(8));
    // The refused item left no route behind.
    assert_eq!(core.open_routes(), 1);
}

#[test]
fn unregistering_drops_queued_items_and_late_outcomes_are_ignored() {
    let core = Core::new();
    let (gone, gone_rx) = core.register(4);
    let (kept, kept_rx) = core.register(4);
    core.submit(gone, (0, 0), 0, &never).expect("room");
    core.submit(gone, (0, 1), 1, &never).expect("room");
    core.submit(kept, (1, 0), 2, &never).expect("room");
    // One of the gone connection's items is already at the stream.
    let Next::Item(at_stream, _) = core.next(Some(Duration::ZERO)) else {
        panic!("an item is queued");
    };
    core.unregister(gone);
    assert_eq!(core.active(), 1);
    // Its queued item and route are gone; the one at the stream still has a route.
    assert_eq!(core.open_routes(), 2);
    core.deliver(at_stream, 99);
    assert!(gone_rx.try_recv().is_err());
    let Next::Item(id, body) = core.next(Some(Duration::ZERO)) else {
        panic!("the kept connection's item is queued");
    };
    assert_eq!(body, 2);
    core.deliver(id, 5);
    assert_eq!(kept_rx.try_recv().map(|delivery| delivery.outcome), Ok(5));
    assert_eq!(core.open_routes(), 0);
}

#[test]
fn the_pump_answers_an_item_the_stream_refuses_and_stops_when_the_hub_closes() {
    let core = Arc::new(Core::new());
    let (conn, deliveries) = core.register(8);
    for number in 0..4_u32 {
        core.submit(conn, (0, number), number, &never)
            .expect("room");
    }
    let pumping = Arc::clone(&core);
    let pump_thread = crate::blocks::thread_start::spawn_named("test-hub-pump", move || {
        // The fake stream refuses the odd items; the pump answers those with 1000 + body.
        pump(pumping.as_ref(), |id, body| {
            if body % 2 == 1 {
                return Err(1000 + body);
            }
            pumping.deliver(id, body);
            Ok(())
        });
    })
    .expect("the pump thread starts");
    let mut outcomes = Vec::new();
    for _ in 0..4 {
        let delivery = deliveries
            .recv_timeout(Duration::from_secs(5))
            .expect("every item is answered");
        outcomes.push((delivery.tag.1, delivery.outcome));
    }
    core.close();
    pump_thread.join().expect("the pump returns once closed");
    assert!(core.is_closed());
    assert_eq!(outcomes, vec![(0, 0), (1, 1001), (2, 2), (3, 1003)]);
    // A closed hub takes nothing more.
    assert_eq!(core.submit(conn, (0, 9), 9, &never), Err(9));
}
