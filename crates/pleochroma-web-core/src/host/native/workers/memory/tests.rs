//! The memory, counted by computations: what is computed once, what computes again and what a
//! waiting thread gets. Each test asks for poses no other test asks for, since the memory is
//! the process's.

use std::{cell::RefCell, rc::Rc, sync::atomic::Ordering, thread};

use pleochroma::{
    geometry::cuts::StandardGemCuts, optics::raytracer::LightingPreset, render_setup::Backdrop,
};

use super::{Key, Memory, Recall, computed_here, encoded_all, renumber, replay};
use crate::{
    host::{
        native::workers::{self, WorkerId},
        port::WorkerHandle,
    },
    protocol::{FromWorker, PROTOCOL_VERSION, ToWorker, WorkerRole},
    scene::{CameraSpec, FinishSpec, LightingSpec, MaterialSpec, SceneSpec, planes_to_data},
    solve::{MetricsParams, SolveRequest, SolveResponse},
};

/// A booted solve Worker and what it has posted.
struct Desk {
    handle: WorkerHandle,
    id: WorkerId,
    posted: Rc<RefCell<Vec<FromWorker>>>,
}

impl Desk {
    fn new() -> Self {
        let posted = Rc::<RefCell<Vec<FromWorker>>>::default();
        let log = Rc::clone(&posted);
        let handle = WorkerHandle::spawn(
            move |message| log.borrow_mut().push(message),
            |error| panic!("{error}"),
        )
        .expect("a Worker is spawned");
        let id = workers::alive().last().expect("the Worker is alive").id;
        let desk = Self { handle, id, posted };
        assert!(workers::run_next(desk.id), "the Worker loads");
        desk.send(&ToWorker::Init {
            protocol_version: PROTOCOL_VERSION,
            role: WorkerRole::Solve,
            worker_index: 0,
        });
        desk.posted.take();
        desk
    }

    /// Posts `message` and lets the Worker handle it.
    fn send(&self, message: &ToWorker) {
        self.handle.post(message).expect("posted");
        assert!(workers::run_next(self.id), "the message is handled");
    }

    /// What the Worker posts for job `job_id`, the metrics of `params`.
    fn ask(&self, job_id: u64, params: MetricsParams) -> Vec<FromWorker> {
        self.send(&ToWorker::Solve {
            job_id,
            design_toml: String::new(),
            request: SolveRequest::Metrics { params },
        });
        self.posted.take()
    }
}

fn params(yaw: f32, hdr_id: Option<u64>) -> MetricsParams {
    MetricsParams::from_scene(&SceneSpec {
        planes: planes_to_data(&StandardGemCuts::standard_round_brilliant()),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw,
            pitch: 0.35,
            distance: 4.2,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.4,
            0.35,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 4,
        width: 6,
        height: 4,
        hdr_id,
    })
}

/// A tiny flat Radiance file whose texels all have the mantissa `level`.
fn tiny_hdr(level: u8) -> Vec<u8> {
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 4\n".to_vec();
    for _ in 0..8 {
        bytes.extend_from_slice(&[level, level, level, 129]);
    }
    bytes
}

/// The messages' bytes with every job id set to 0.
fn numberless(messages: &[FromWorker]) -> Vec<Vec<u8>> {
    let messages: Vec<FromWorker> = messages
        .iter()
        .cloned()
        .map(|mut message| {
            renumber(&mut message, 0);
            message
        })
        .collect();
    encoded_all(messages.iter()).expect("the messages encode")
}

fn job_ids(messages: &[FromWorker]) -> Vec<u64> {
    messages
        .iter()
        .filter_map(|message| match message {
            FromWorker::Progress { job_id, .. } | FromWorker::SolveResult { job_id, .. } => {
                Some(*job_id)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn equal_requests_are_computed_once_and_replayed_under_their_job_ids() {
    let before = computed_here();
    let first = Desk::new().ask(1, params(0.6111, None));
    let other = Desk::new();
    let second = other.ask(7, params(0.6111, None));
    assert_eq!(computed_here() - before, 1);
    assert_eq!(job_ids(&first), [1]);
    assert_eq!(job_ids(&second), [7]);
    assert_eq!(numberless(&first), numberless(&second));

    let changed = other.ask(8, params(0.6112, None));
    assert_eq!(computed_here() - before, 2, "one changed field computes");
    assert_eq!(job_ids(&changed), [8]);
}

#[test]
fn the_held_map_is_part_of_the_request() {
    let desk = Desk::new();
    let load = |level| {
        desk.send(&ToWorker::HdrMap {
            id: 9,
            bytes: tiny_hdr(level),
        });
        assert!(matches!(
            desk.posted.take()[..],
            [FromWorker::HdrLoaded { id: 9, .. }]
        ));
    };
    let before = computed_here();
    let count = |job_id| {
        let _ = desk.ask(job_id, params(0.6211, Some(9)));
        computed_here() - before
    };

    load(128);
    assert_eq!(count(1), 1);
    desk.send(&ToWorker::ClearHdr);
    assert_eq!(count(2), 2, "without the map the answer is another one");
    load(128);
    assert_eq!(count(3), 2, "the same map again is the same request");
    load(64);
    assert_eq!(count(4), 3, "another map under the same id computes");
}

#[test]
fn a_cancelled_job_runs_the_handler_and_is_not_remembered() {
    let desk = Desk::new();
    let before = computed_here();
    desk.send(&ToWorker::Cancel { job_id: 3 });
    let cancelled = desk.ask(3, params(0.6311, None));
    assert!(matches!(
        &cancelled[..],
        [FromWorker::SolveResult { response, .. }] if **response == SolveResponse::Cancelled
    ));

    let answered = desk.ask(4, params(0.6311, None));
    assert_eq!(computed_here() - before, 2);
    assert!(matches!(
        &answered[..],
        [FromWorker::SolveResult { response, .. }]
            if matches!(**response, SolveResponse::Metrics(_))
    ));

    // A cancel URL that does not answer: the handler decides, although the answer is known.
    desk.send(&ToWorker::WatchCancel {
        job_id: 5,
        url: "blob:revoked".to_owned(),
    });
    let _ = desk.ask(5, params(0.6311, None));
    assert_eq!(computed_here() - before, 3);
    let _ = desk.ask(6, params(0.6311, None));
    assert_eq!(computed_here() - before, 3);
}

#[test]
fn a_moving_worker_clock_turns_the_memory_off() {
    let desk = Desk::new();
    let before = computed_here();
    workers::set_compute_ms_per_reading(5);
    let _ = desk.ask(1, params(0.6411, None));
    let _ = desk.ask(2, params(0.6411, None));
    assert_eq!(computed_here() - before, 2);

    workers::set_compute_ms_per_reading(0);
    let _ = desk.ask(3, params(0.6411, None));
    assert_eq!(computed_here() - before, 3, "nothing steered was kept");
    let _ = desk.ask(4, params(0.6411, None));
    assert_eq!(computed_here() - before, 3);
}

#[test]
fn a_replay_posts_the_reports_in_order_and_then_the_reply() {
    let report = |job_id, message: &str| FromWorker::Progress {
        job_id,
        message: message.to_owned(),
        fraction: Some(0.5),
    };
    let reply = |job_id| FromWorker::SolveResult {
        job_id,
        response: Box::new(SolveResponse::TableUpMeasured(None)),
        elapsed_ms: 0.0,
    };
    let first = [report(2, "one"), report(2, "two"), reply(2)];
    let posted = encoded_all(first.iter()).expect("the messages encode");

    let reports = RefCell::new(Vec::new());
    let replayed = replay(&posted, 11, &|message| reports.borrow_mut().push(message));
    assert_eq!(reports.into_inner(), [report(11, "one"), report(11, "two")]);
    assert_eq!(replayed, Some(reply(11)));
}

const fn key() -> Key {
    Key {
        request: Vec::new(),
        map: None,
    }
}

/// What a second thread gets for a key being computed once `end` ends the computation.
fn waiter_after(end: impl FnOnce(super::Claim<'_>)) -> Option<Vec<Vec<u8>>> {
    let memory = Memory::new();
    let Recall::Mine(claim) = memory.recall(key()) else {
        panic!("an empty memory knows nothing");
    };
    thread::scope(|scope| {
        let waiter = scope.spawn(|| match memory.recall(key()) {
            Recall::Known(posted) => Some(posted.to_vec()),
            Recall::Mine(_) => None,
        });
        while memory.waits.load(Ordering::SeqCst) == 0 {
            thread::yield_now();
        }
        end(claim);
        waiter.join().expect("the waiting thread ran")
    })
}

#[test]
fn a_second_thread_waits_for_the_first_computation() {
    assert_eq!(
        waiter_after(|claim| claim.keep(vec![vec![42]])),
        Some(vec![vec![42]])
    );
}

#[test]
fn a_dropped_computation_leaves_the_waiting_thread_to_compute() {
    // The claim is dropped with the closure's argument, as a cancel or a refusal drops it.
    assert_eq!(waiter_after(|_claim| {}), None);
}

#[test]
fn a_panicked_computation_is_not_remembered() {
    let memory = Memory::new();
    let computing = thread::scope(|scope| {
        scope
            .spawn(|| {
                let _claim = memory.recall(key());
                panic!("the computation fails");
            })
            .join()
    });
    assert!(computing.is_err());
    assert!(matches!(memory.recall(key()), Recall::Mine(_)));
}
