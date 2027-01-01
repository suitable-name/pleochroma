//! What a job records about the lanes it ran and the refusals it writes: the rate and load
//! books of workers that left, the status route built from the lanes that ran,
//! the lanes recorded when the pool starts them, the rate an unmeasured
//! lane is counted at, the memory refusal text, the merge failure status
//! and the request id on the errors `stream_request` writes.

use super::{
    LaneKey, LoadBook, RateBook, StreamOutcome, WorkerIdentity, error_codes, late, over_budget,
    over_budget_for_lane, producer, report, served, stamped,
    tests::{FAKE_MAX_PIXELS, coordinator_over, gpu, label_key},
};
use crate::coordinator::{LivenessConfig, Registry, WorkerInfo};
use pleochroma_dispatch::SampleRange;
use pleochroma_net::messages::{ErrorMsg, PayloadEncoding, RenderCapability, StreamEvent};
use std::{
    collections::BTreeSet,
    net::{TcpListener, TcpStream},
    sync::Arc,
};

fn samples(first: u32, count: u32) -> SampleRange {
    SampleRange::new(first, count).expect("a valid test range")
}

/// The sentences about the lane charge agree with the code. A lane is charged
/// four frames (a joined lane's accumulator, total, decoder scratch and the payload in
/// flight; the own lane holds three), and the module doc's "about 3.7 GiB" for a
/// maximum-size 8K job on one lane is what `job_estimate_bytes` says.
#[test]
fn the_documented_lane_charge_and_8k_figure_are_what_the_code_charges() {
    use super::limits::{FRAME_BUFFERS_PER_LANE, job_estimate_bytes};
    assert_eq!(FRAME_BUFFERS_PER_LANE, 4);
    let gib = job_estimate_bytes(7680, 4320, 1, 0) as f64 / (1024.0 * 1024.0 * 1024.0);
    assert!((3.6..3.8).contains(&gib), "{gib} GiB");
}

/// When a worker without a certificate label leaves, the rate book drops its
/// per-registration key and the load book its idle machine; a labelled worker's rate (the
/// identity that survives a reconnect) stays, and nothing goes while the worker is
/// registered. The old books never dropped a key, so a coordinator without labels and with
/// flapping workers grew both for the life of the process.
#[test]
fn the_books_drop_the_keys_of_workers_that_left() {
    let registry = Registry::new(LivenessConfig::default());
    let coordinator = coordinator_over(Some(&registry), false, 0);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let _far = listener.accept().unwrap().0;
    let id = registry.allocate_id();
    registry.insert(
        WorkerInfo {
            worker_id: id,
            capability: RenderCapability {
                backend: gpu(),
                max_pixels: FAKE_MAX_PIXELS,
                min_cadence_ms: 100,
                hdr: false,
            },
            peer: None,
            label: None,
            fingerprint: None,
            payload_encoding: PayloadEncoding::Raw,
            source_differs: false,
            batch_credits: 0,
        },
        Box::new(near),
        None,
    );
    let key = LaneKey::Worker(WorkerIdentity::Id(id));
    {
        let mut rates = crate::blocks::lock::lock(coordinator.rates());
        rates.set(key.clone(), 100, 5.0);
        rates.set(label_key("a6000"), 100, 7.0);
    }
    drop(LoadBook::book(coordinator.load(), key.clone(), 10.0, false));
    assert_eq!(
        coordinator.load().machines(),
        1,
        "an idle machine stays booked"
    );
    assert_eq!(
        coordinator.forget_departed_workers(),
        0,
        "it is still registered"
    );
    registry.remove(id, "the worker left");
    assert_eq!(
        coordinator.forget_departed_workers(),
        2,
        "its rate and its machine"
    );
    let rates = crate::blocks::lock::lock(coordinator.rates());
    assert_eq!(rates.get(&key, 100), None);
    assert!(
        rates.get(&label_key("a6000"), 100).is_some(),
        "a label survives"
    );
    drop(rates);
    assert_eq!(coordinator.load().machines(), 0);
}

/// The status route is built from the lanes that ran. One computer with four
/// `--slots` connections is one render computer (the old text counted connections, busy
/// and ineligible ones included); a whole-image picture placed on the own lane is this
/// computer, not "1 render computer".
#[test]
fn the_status_route_names_the_computers_that_ran_not_the_connections() {
    let own = LaneKey::Own;
    let a6000 = label_key("a6000");
    let a100 = label_key("a100");
    let route = |lanes: &[LaneKey]| served::route_of(lanes).text;
    assert_eq!(
        route(&[a6000.clone(), a6000.clone(), a6000.clone(), a6000.clone()]),
        "1 render computer"
    );
    assert_eq!(
        route(&[a6000.clone(), a100, a6000.clone()]),
        "2 render computers"
    );
    assert_eq!(route(std::slice::from_ref(&own)), "This computer");
    assert_eq!(
        route(&[own, a6000.clone(), a6000]),
        "This computer + 1 render computer"
    );
}

/// The four connections of one `--slots 4` computer whose certificate carries no label are one
/// computer: every connection has its own registry id, but the lane key is the certificate's
/// fingerprint (a TLS handshake always has one), so the route text says "1 render computer".
#[test]
fn four_connections_of_one_unlabeled_computer_are_one_render_computer() {
    let info = |worker_id: u32, fingerprint: u8| WorkerInfo {
        worker_id,
        capability: RenderCapability {
            backend: gpu(),
            max_pixels: FAKE_MAX_PIXELS,
            min_cadence_ms: 100,
            hdr: false,
        },
        peer: None,
        label: None,
        fingerprint: Some([fingerprint; 32]),
        payload_encoding: PayloadEncoding::Raw,
        source_differs: false,
        batch_credits: 0,
    };
    let route = |lanes: &[LaneKey]| served::route_of(lanes).text;
    let one_machine: Vec<LaneKey> = (1..=4)
        .map(|id| LaneKey::for_worker(&info(id, 9)))
        .collect();
    assert_eq!(route(&one_machine), "1 render computer");
    let two_machines = [
        LaneKey::for_worker(&info(5, 9)),
        LaneKey::for_worker(&info(6, 9)),
        LaneKey::for_worker(&info(7, 4)),
    ];
    assert_eq!(route(&two_machines), "2 render computers");
}

/// A job that waits for a joined computer and has no own lane does not say "This
/// computer" before its first lane starts: it says what it waits for, and its route kind
/// is not this computer's (so the own lane is not shown busy for it). A job with an own
/// lane, and a direct render, are this computer.
#[test]
fn a_job_waiting_for_a_joined_computer_does_not_say_this_computer() {
    use super::{
        JobConfig,
        plan::{JobPlan, Route, WorkerPick},
        planned_route,
    };
    use crate::control::renders::{THIS_COMPUTER, WAITING_FOR_COMPUTER};
    use pleochroma_net::admin::status::RouteKind;
    let plan = |own| {
        Route::Job(JobPlan {
            own,
            workers: WorkerPick::All,
            fifo: true,
            whole_image: false,
            pool: JobConfig::default().batch,
        })
    };
    let waiting = planned_route(&plan(false));
    assert_eq!(waiting.text, WAITING_FOR_COMPUTER);
    assert_eq!(waiting.text, "Waiting for a render computer");
    assert_eq!(waiting.kind, RouteKind::RenderComputers);
    assert!(!waiting.kind.uses_this_computer());
    for route in [plan(true), Route::Direct] {
        let planned = planned_route(&route);
        assert_eq!(planned.text, THIS_COMPUTER);
        assert_eq!(planned.kind, RouteKind::ThisComputer);
    }
}

/// A record made to report sets the render's route as each lane is
/// added, from a thread other than the one that serves the render.
#[test]
fn a_lane_that_starts_updates_the_renders_route_text() {
    use crate::control::renders::{ActiveRenderStart, RenderBook, RenderRoute, begin};
    use pleochroma_net::admin::status::RenderKind;
    let device = "t-job-route".to_string();
    let book = RenderBook::new(crate::serve::warmup::Tracker::new());
    let _bound = book.bind_thread();
    let guard = begin(ActiveRenderStart {
        device: device.clone(),
        fingerprint: "ab".repeat(32),
        kind: RenderKind::Live,
        engine: String::new(),
        width: 4,
        height: 4,
        target: Some(4),
        route: RenderRoute::new(false, 0),
    });
    let run = Arc::new(served::LanesRun::reporting(
        crate::control::renders::route_sink(),
    ));
    let route_now = || {
        book.snapshot()
            .into_iter()
            .find(|render| render.device == device)
            .map(|render| render.route)
    };
    std::thread::scope(|scope| {
        scope.spawn(|| run.add(label_key("a6000")));
    });
    assert_eq!(route_now().as_deref(), Some("1 render computer"));
    std::thread::scope(|scope| {
        scope.spawn(|| run.add(label_key("a100")));
    });
    assert_eq!(route_now().as_deref(), Some("2 render computers"));
    // A further connection of a computer that already runs adds no computer.
    std::thread::scope(|scope| {
        scope.spawn(|| run.add(label_key("a6000")));
    });
    assert_eq!(
        route_now().as_deref(),
        Some("2 render computers"),
        "computers are counted, not connections"
    );
    drop(guard);
}

/// A lane is recorded as having run when the pool starts it, not when it was
/// checked out: a lane that was registered and then dropped or refused never shows in the
/// request's log line; no other event records anything.
#[test]
fn a_lane_is_recorded_when_the_pool_starts_it() {
    use pleochroma_dispatch::PoolEvent;
    let table = late::LaneTable::default();
    let run = served::LanesRun::default();
    table.register(0, LaneKey::Own);
    table.register(1, label_key("a6000"));
    for event in [
        PoolEvent::LaneRemoved {
            lane: 1,
            chunks: 0,
            samples: 0,
        },
        PoolEvent::LaneFinished {
            lane: 1,
            chunks: 0,
            samples: 0,
        },
    ] {
        producer::note_started(&event, &table, &run);
    }
    producer::note_started(&PoolEvent::LaneStarted { lane: 0 }, &table, &run);
    producer::note_started(&PoolEvent::LaneStarted { lane: 9 }, &table, &run);
    assert_eq!(run.text(), "own", "only the started, registered lane ran");
    assert_eq!(run.count(), 1);
}

/// A lane with no stored rate is counted at the mean of the job's lanes that have
/// one, for this image's size, and at a neutral figure when none has: no constant such as
/// the old 10 samples/s (which swamped two lanes at 0.5/s and meant nothing at thousands)
/// enters a share.
#[test]
fn an_unmeasured_lane_is_counted_at_the_mean_of_the_jobs_calibrated_lanes() {
    let (a, b, c) = (label_key("a6000"), label_key("a100"), label_key("cpu-box"));
    let mut book = RateBook::default();
    book.set(a.clone(), 100, 40.0);
    book.set(b.clone(), 100, 80.0);
    let mean = producer::unmeasured_rate(&book, [&a, &b, &c], 100);
    assert!((mean - 60.0).abs() < 1e-9, "{mean}");
    let larger = producer::unmeasured_rate(&book, [&a, &b, &c], 400);
    assert!(
        larger > 0.0 && larger < mean,
        "a bigger image is slower: {larger}"
    );
    let none = producer::unmeasured_rate(&RateBook::default(), [&c], 100);
    assert!((none - producer::NEUTRAL_RATE).abs() < f64::EPSILON);
    let mut seeded = BTreeSet::new();
    let lane = producer::lane_rate(&book, &c, (100, mean), &mut seeded);
    assert!(!lane.is_calibrated(), "its own first chunk calibrates it");
    assert!((lane.rate() - 60.0).abs() < 1e-9, "{}", lane.rate());
    // A worker the book knows starts from its own stored rate, not the mean.
    let stored = producer::lane_rate(&book, &a, (100, mean), &mut seeded);
    assert!((stored.rate() - 40.0).abs() < 1e-9, "{}", stored.rate());
}

/// A job that already holds its base reservation and finds no room for a lane is
/// told what is missing ("N MiB more"), not its whole estimate against a figure that
/// includes its own hold; a job refused at the start is still told what it needs in all.
#[test]
fn the_lane_refusal_asks_for_the_missing_part_not_the_jobs_own_hold() {
    const MIB: u64 = 1024 * 1024;
    let coordinator = super::Coordinator::new(None, None, 0, 100 * MIB);
    let _held = coordinator
        .budget()
        .try_reserve(60 * MIB)
        .expect("the job's base reservation fits");
    let lane = over_budget_for_lane(&coordinator, 41 * MIB);
    assert_eq!(lane.code, error_codes::CONNECTION_LIMIT_REACHED);
    assert!(
        lane.message
            .contains("needs 41 MiB more of in-flight buffers"),
        "{lane:?}"
    );
    assert!(
        lane.message.contains("60 of 100 MiB are already in use"),
        "{lane:?}"
    );
    let whole = over_budget(&coordinator, 150 * MIB);
    assert!(
        whole.message.contains("needs 150 MiB of in-flight buffers"),
        "{whole:?}"
    );
    assert!(!whole.message.contains("more"), "{whole:?}");
}

/// A merger the pool refuses ends the run as a merge failure, which the viewer
/// hears as the internal error, not as lost lanes ("every render lane
/// failed"), which would blame the workers for a bug of the coordinator's.
#[test]
fn a_merger_mismatch_is_a_merge_failure_not_lost_lanes() {
    let mismatch = pleochroma_dispatch::MergerMismatch {
        expected_pixels: 4,
        expected_range: samples(0, 4),
        merger_pixels: 1,
        merger_range: samples(0, 4),
        merger_samples: 0,
    };
    let status = producer::status_of(Err(pleochroma_dispatch::RunRefused::MergerMismatch(
        mismatch,
    )));
    let pleochroma_dispatch::PoolStatus::MergeFailed { error } = status else {
        panic!("expected a merge failure, got {status:?}");
    };
    assert!(error.contains("merger built for 1 px"), "{error}");
    assert_eq!(
        super::errors::merge_failed(&error).code,
        error_codes::TRACE_PANIC,
        "the viewer hears the internal error"
    );
}

/// The errors `stream_request` writes itself carry the id of the request they
/// answer: the planning refusal and the `TRACE_PANIC`. A viewer that pipelines requests
/// could not tell which request they belonged to.
#[test]
fn the_refusal_and_the_trace_panic_carry_the_request_id() {
    let refusal = ErrorMsg {
        code: error_codes::NO_RENDER_CAPACITY,
        message: "no lane".to_string(),
        request_id: None,
    };
    assert_eq!(stamped(refusal, 7).request_id, Some(7));
    let mut wire = Vec::new();
    report(&mut wire, StreamOutcome::TracePanicked, 9).expect("the error is written");
    let (event, _payload) =
        pleochroma_net::messages::read_stream_event(&mut wire.as_slice()).expect("an event");
    let StreamEvent::Error(error) = event else {
        panic!("an ERROR was written, got {event:?}");
    };
    assert_eq!(error.code, error_codes::TRACE_PANIC);
    assert_eq!(error.request_id, Some(9));
}
