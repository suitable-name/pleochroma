//! The hub's credits, round-robin fairness and routing, driven with a fake stream.

use super::{
    BatchSetup, FALLBACK_RING, MIN_CREDITS, credits_default, credits_per_connection, credits_total,
    mux::{Delivery, HubCore, Next, PUMP_WAIT, RoundRobin, pump},
    session_credits,
};
use std::{
    sync::{Arc, atomic::AtomicBool},
    thread,
    time::Duration,
};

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
    while let Next::Item(id, _) = core.next(Duration::ZERO) {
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
    while let Next::Item(id, body) = core.next(Duration::ZERO) {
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
    let blocked = thread::spawn(move || submitter.submit(conn, (0, 1), 1, &never).is_ok());
    // The lane holds one: the second submit waits until the first item is taken.
    thread::sleep(Duration::from_millis(60));
    let Next::Item(_, first) = core.next(PUMP_WAIT) else {
        panic!("the first item is queued");
    };
    assert_eq!(first, 0);
    assert!(blocked.join().expect("the submitter ends"));
    let Next::Item(_, second) = core.next(PUMP_WAIT) else {
        panic!("the second item is queued");
    };
    assert_eq!(second, 1);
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
    let Next::Item(at_stream, _) = core.next(Duration::ZERO) else {
        panic!("an item is queued");
    };
    core.unregister(gone);
    assert_eq!(core.active(), 1);
    // Its queued item and route are gone; the one at the stream still has a route.
    assert_eq!(core.open_routes(), 2);
    core.deliver(at_stream, 99);
    assert!(gone_rx.try_recv().is_err());
    let Next::Item(id, body) = core.next(Duration::ZERO) else {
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
    let pump_thread = thread::spawn(move || {
        // The fake stream refuses the odd items; the pump answers those with 1000 + body.
        pump(pumping.as_ref(), |id, body| {
            if body % 2 == 1 {
                return Err(1000 + body);
            }
            pumping.deliver(id, body);
            Ok(())
        });
    });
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
