//! The live pump through [`WorkerPool`], with the real Worker handler behind every Worker:
//! who gets which reply, what starts next, how a running job is stopped and what a Worker
//! that cannot be created leaves behind.
//!
//! The lane rules look at a job's key alone, so a plain `Solve` under a figures or analysis
//! key is a job of that lane; the two designs differ in their tier count (3 and 4), which
//! tells their answers apart.

use std::{cell::RefCell, future::Future, rc::Rc};

use pleochroma_cut_core::{Design, FreshDesignSpec, MaterialSelection, PreformSpec};
use pleochroma_editor::{
    EditorSession,
    sweep::{SweepRange, plan_sweep},
};

use super::{Job, Reply};
use crate::{
    host::{
        SolveProgress, WorkerPool,
        native::{
            clock, tasks,
            workers::{self, WorkerId},
        },
    },
    jobs::{JobKey, Lane},
    protocol::ToWorker,
    solve::{SolveRequest, SolveResponse, SweepParams, SweepPlanData, design_to_toml},
    solve_error::SolveError,
};

/// What one caller's future resolved to; a future resolves once, so one entry at most.
type Answers = Rc<RefCell<Vec<Reply>>>;

/// The Simple Teaching Design, 3 tiers.
const SIMPLE: i32 = 4;
/// The Rich Teaching Design, 4 tiers.
const RICH: i32 = 5;

fn design(template: i32) -> Design {
    EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        template,
    )
    .design
}

fn toml(template: i32) -> String {
    design_to_toml(&design(template)).expect("encodes")
}

/// The Rich design's pavilion main over three angles.
fn sweep_request() -> SolveRequest {
    let plan = plan_sweep(
        &design(RICH),
        0,
        SweepRange {
            from_deg: 39.0,
            to_deg: 41.0,
            step_deg: 1.0,
        },
    )
    .expect("the pavilion main sweeps");
    assert_eq!(plan.angles.len(), 3);
    SolveRequest::AngleSweep {
        params: SweepParams {
            plan: SweepPlanData::from(&plan),
            tilt_average: false,
        },
        custom_materials: Vec::new(),
    }
}

/// A pool with one render Worker, and its solve Worker.
fn pool() -> (WorkerPool, WorkerId) {
    let pool = WorkerPool::with_render_workers(1).expect("the pool starts");
    let ids = alive_ids();
    assert_eq!(ids.len(), 2, "one render Worker and the solve Worker");
    (pool, ids[1])
}

fn alive_ids() -> Vec<WorkerId> {
    workers::alive().iter().map(|view| view.id).collect()
}

/// The one Worker alive now that was not in `before`.
fn new_worker(before: &[WorkerId]) -> WorkerId {
    let new: Vec<WorkerId> = alive_ids()
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect();
    let [id] = new[..] else {
        panic!("expected one new Worker, got {new:?}");
    };
    id
}

/// Loads a solve Worker and lets it take its `Init`; the client then posts its job.
fn boot(id: WorkerId) {
    assert!(workers::run_next(id), "the Worker loads");
    assert!(workers::run_next(id), "the Worker takes its Init");
}

fn drain(id: WorkerId) {
    while workers::run_next(id) {}
}

/// The designs of the jobs posted to `id` and not yet handled.
fn posted_designs(id: WorkerId) -> Vec<String> {
    workers::inbox(id)
        .into_iter()
        .filter_map(|message| match message {
            ToWorker::Solve { design_toml, .. } => Some(design_toml),
            _ => None,
        })
        .collect()
}

fn listen(reply: impl Future<Output = Reply> + 'static) -> Answers {
    let answers = Answers::default();
    let sink = Rc::clone(&answers);
    tasks::spawn_local(async move {
        let answer = reply.await;
        sink.borrow_mut().push(answer);
    });
    let _ = tasks::run_until_stalled();
    answers
}

fn submit(pool: &WorkerPool, key: JobKey, design_toml: &str, request: SolveRequest) -> Answers {
    let reply = pool
        .submit_job(Job {
            key,
            design_toml: design_toml.to_owned(),
            request,
            progress: None,
        })
        .expect("the lane admits the job");
    listen(reply)
}

/// The tier count of the one answer in `answers`, which is a solve outcome.
fn solved_tiers(answers: &Answers) -> u32 {
    match answers.borrow().as_slice() {
        [Ok(SolveResponse::Solved(outcome))] => outcome.tier_count,
        other => panic!("expected one solve outcome, got {other:?}"),
    }
}

/// Fails when a replaced caller is not answered at once, when the pump
/// does not start the newest job after the dropped one ends, or when a reply reaches the
/// wrong caller.
#[test]
fn replaced_jobs_end_once_each_and_the_newest_gets_its_own_answer() {
    let (pool, solve_worker) = pool();
    let before = alive_ids();
    let key = JobKey::RawTextCompare;
    let first = submit(&pool, key, &toml(RICH), SolveRequest::Solve);
    let figures = new_worker(&before);
    boot(figures);
    assert_eq!(posted_designs(figures), [toml(RICH)]);
    let held = workers::compute_next(figures).expect("the first job is computed");

    let second = submit(&pool, key, "the replaced design", SolveRequest::Solve);
    let third = submit(&pool, key, &toml(SIMPLE), SolveRequest::Solve);
    assert_eq!(*second.borrow(), [Err(SolveError::Superseded)]);
    assert_eq!(*first.borrow(), [] as [Reply; 0]);
    assert_eq!(*third.borrow(), [] as [Reply; 0]);
    assert_eq!(workers::inbox(figures), [] as [ToWorker; 0]);
    assert_eq!(pool.job_running(Lane::Figures), Some(key));
    assert_eq!(pool.job_running(Lane::Analysis), None);

    // The open design's solve does not wait for the lane.
    let open = listen(pool.solve().solve(toml(RICH), SolveRequest::Solve));
    boot(solve_worker);
    assert!(workers::run_next(solve_worker));
    assert_eq!(solved_tiers(&open), 4);
    assert_eq!(*first.borrow(), [] as [Reply; 0]);

    held.deliver();
    assert_eq!(*first.borrow(), [Err(SolveError::Superseded)]);
    assert_eq!(posted_designs(figures), [toml(SIMPLE)]);
    assert!(workers::run_next(figures));
    assert_eq!(solved_tiers(&third), 3);
    assert_eq!(*first.borrow(), [Err(SolveError::Superseded)]);
    assert_eq!(*second.borrow(), [Err(SolveError::Superseded)]);
    assert_eq!(pool.job_running(Lane::Figures), None);

    // Another lane gets its own Worker.
    let before = alive_ids();
    let hud = submit(&pool, JobKey::Hud, &toml(SIMPLE), SolveRequest::Solve);
    let analysis = new_worker(&before);
    assert_eq!(pool.job_running(Lane::Analysis), Some(JobKey::Hud));
    boot(analysis);
    assert_eq!(workers::inbox(figures), [] as [ToWorker; 0]);
    assert!(workers::run_next(analysis));
    assert_eq!(solved_tiers(&hud), 3);
    assert_eq!(workers::terminated(), [] as [WorkerId; 0]);
}

/// Fails when a Worker that cannot be created leaves the job unanswered,
/// reads as superseded, or leaves the lane taken.
#[test]
fn a_worker_that_cannot_be_created_fails_its_job_and_the_next_one_runs() {
    let (pool, _) = pool();
    let key = JobKey::RawTextCompare;
    workers::refuse_spawns(Some("blocked by the test"));
    let failed = submit(&pool, key, &toml(SIMPLE), SolveRequest::Solve);
    assert_eq!(
        *failed.borrow(),
        [Err(SolveError::Failed(
            "could not start a worker from ./pleochroma-web-compute_loader.js: \
             blocked by the test"
                .to_owned()
        ))]
    );
    assert_eq!(pool.job_running(Lane::Figures), None);

    workers::refuse_spawns(None);
    let before = alive_ids();
    let next = submit(&pool, key, &toml(SIMPLE), SolveRequest::Solve);
    let figures = new_worker(&before);
    boot(figures);
    assert!(workers::run_next(figures));
    assert_eq!(solved_tiers(&next), 3);
}

/// Fails when a cancelled waiting job does not read `Cancelled`, when a
/// job without a graceful cancel is not ended by replacing its Worker, or when the lane does
/// not go on afterwards.
#[test]
fn a_hard_cancel_replaces_the_worker_and_the_lane_goes_on() {
    let (pool, _) = pool();
    let before = alive_ids();
    let running = submit(
        &pool,
        JobKey::RawTextCompare,
        &toml(RICH),
        SolveRequest::Solve,
    );
    let figures = new_worker(&before);
    boot(figures);
    let next = submit(&pool, JobKey::Pattern, &toml(SIMPLE), SolveRequest::Solve);
    let dropped = submit(&pool, JobKey::Rescore(1), &toml(RICH), SolveRequest::Solve);

    pool.cancel_job(JobKey::Rescore(1));
    let _ = tasks::run_until_stalled();
    assert_eq!(*dropped.borrow(), [Err(SolveError::Cancelled)]);
    assert_eq!(*running.borrow(), [] as [Reply; 0]);
    assert_eq!(workers::terminated(), [] as [WorkerId; 0]);

    let before = alive_ids();
    pool.cancel_job(JobKey::RawTextCompare);
    let _ = tasks::run_until_stalled();
    assert_eq!(*running.borrow(), [Err(SolveError::Cancelled)]);
    assert_eq!(workers::terminated(), [figures]);
    assert_eq!(*next.borrow(), [] as [Reply; 0]);
    assert_eq!(pool.job_running(Lane::Figures), Some(JobKey::Pattern));

    let replacement = new_worker(&before);
    boot(replacement);
    assert_eq!(posted_designs(replacement), [toml(SIMPLE)]);
    assert!(workers::run_next(replacement));
    assert_eq!(solved_tiers(&next), 3);
    assert_eq!(*dropped.borrow(), [Err(SolveError::Cancelled)]);
}

/// Fails when the user's Cancel terminates a job that can stop early, or
/// when its partial answer or its progress does not reach the caller.
#[test]
fn a_graceful_cancel_delivers_the_partial_answer() {
    let (pool, _) = pool();
    let before = alive_ids();
    let reports = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&reports);
    let reply = pool
        .submit_job(Job {
            key: JobKey::AngleSweep,
            design_toml: toml(RICH),
            request: sweep_request(),
            progress: Some(Rc::new(move |progress: SolveProgress| {
                sink.borrow_mut().push(progress.message);
            })),
        })
        .expect("the lane admits the sweep");
    let swept = listen(reply);
    let analysis = new_worker(&before);
    boot(analysis);

    pool.cancel_job(JobKey::AngleSweep);
    let _ = tasks::run_until_stalled();
    assert_eq!(*swept.borrow(), [] as [Reply; 0]);
    assert!(matches!(
        workers::inbox(analysis)[..],
        [
            ToWorker::WatchCancel { .. },
            ToWorker::Solve { .. },
            ToWorker::Cancel { .. }
        ]
    ));
    drain(analysis);

    match swept.borrow().as_slice() {
        [Ok(SolveResponse::AngleSwept(outcome))] => {
            assert!(outcome.cancelled);
            assert_eq!((outcome.rows.len(), outcome.requested), (1, 3));
        }
        other => panic!("expected the partial sweep, got {other:?}"),
    }
    assert_eq!(*reports.borrow(), ["1 of 3 angles done"]);
    assert_eq!(workers::terminated(), [] as [WorkerId; 0]);
}

/// Fails when a newer job does not stop its running twin, when the
/// twin's partial answer reaches its caller, or when the newer job is not started after it.
#[test]
fn a_newer_twin_stops_the_running_job_and_drops_its_answer() {
    let (pool, _) = pool();
    let before = alive_ids();
    let key = JobKey::AngleSweep;
    let older = submit(&pool, key, &toml(RICH), sweep_request());
    let analysis = new_worker(&before);
    boot(analysis);
    let newer = submit(&pool, key, &toml(RICH), sweep_request());
    assert_eq!(*older.borrow(), [] as [Reply; 0]);
    drain(analysis);

    assert_eq!(*older.borrow(), [Err(SolveError::Superseded)]);
    match newer.borrow().as_slice() {
        [Ok(SolveResponse::AngleSwept(outcome))] => {
            assert!(!outcome.cancelled);
            assert_eq!(outcome.rows.len(), 3);
        }
        other => panic!("expected the finished sweep, got {other:?}"),
    }
    assert_eq!(workers::terminated(), [] as [WorkerId; 0]);
}

/// Fails when a graceful cancel that is never answered does not end in a
/// hard one after its 30 s.
#[test]
fn an_unanswered_graceful_cancel_ends_hard_after_its_deadline() {
    let (pool, _) = pool();
    let before = alive_ids();
    let swept = submit(&pool, JobKey::AngleSweep, &toml(RICH), sweep_request());
    let analysis = new_worker(&before);
    boot(analysis);
    pool.cancel_job(JobKey::AngleSweep);

    clock::advance(29_999);
    assert_eq!(*swept.borrow(), [] as [Reply; 0]);
    assert_eq!(workers::terminated(), [] as [WorkerId; 0]);
    clock::advance(1);
    assert_eq!(*swept.borrow(), [Err(SolveError::Cancelled)]);
    assert_eq!(workers::terminated(), [analysis]);
    assert_eq!(pool.job_running(Lane::Analysis), None);
}
