use super::*;
use crate::harness_support::view_workers::{MetricsDrain, PendingWorkers, ViewWorkers};
use std::sync::mpsc::channel;

const TEST_WAIT: Duration = Duration::from_secs(10);
const OPERATION: Duration = Duration::from_secs(30);

fn queue_for_pose(worker: &mut MetricsWorker, pitch: f32) {
    worker.request(
        &Arc::new(Vec::new()),
        &Arc::new(Vec::new()),
        &GemMaterial::diamond(),
        [0.1, 0.2, 0.3, pitch],
        LightingPreset::RingLights,
        None,
    );
}

#[test]
fn closing_the_view_owns_one_actual_metrics_evaluation_until_the_worker_joins() {
    let owner = ViewWorkers::begin();
    let (mut worker, publisher) = MetricsWorker::without_thread(Arc::default());
    let observe = publisher.clone();
    let (entered, wait_for_evaluation) = channel();
    let (release, gate) = channel();
    queue_for_pose(&mut worker, 0.4);
    start_view_worker("metrics", move || {
        run(&publisher, |evaluator, request, cancelled| {
            entered.send(request.id).expect("the owner observes evaluation");
            gate.recv_timeout(TEST_WAIT).expect("the owner releases evaluation");
            assert!(cancelled());
            // A result that finished beside Close must still be refused by publication.
            Some(evaluator.evaluate(request))
        });
    })
    .expect("real metrics loop starts");
    assert_eq!(wait_for_evaluation.recv_timeout(TEST_WAIT), Ok(1));

    queue_for_pose(&mut worker, 0.5);
    assert_eq!(worker.queued_request(), Some(2));
    let ticket = owner.retire_metrics().expect("the first request is evaluating");
    drop(worker);
    owner.end();
    assert!(owner.retire_metrics().is_none(), "retirement cannot be renewed");
    let pending = owner.pending_for_shutdown(Some(&ticket));
    assert_eq!(pending, PendingWorkers::MetricsEvaluation);
    assert!(ticket.admit(pending, Instant::now(), OPERATION, TEST_WAIT).is_some());
    assert_eq!(owner.remaining(), ["metrics"]);

    let new_owner = ViewWorkers::begin();
    let (release_idle, idle_gate) = channel();
    start_view_worker("metrics", move || {
        idle_gate.recv_timeout(TEST_WAIT).expect("the owner releases idle metrics");
    })
    .expect("another view starts its own, idle metrics thread");
    assert_eq!(new_owner.pending_for_shutdown(Some(&ticket)), PendingWorkers::Other);
    assert!(new_owner.retire_metrics().is_none(), "a same-name idle worker has no evaluation");
    release_idle.send(()).unwrap();
    assert!(new_owner.drained_within(TEST_WAIT));
    new_owner.end();

    release.send(()).unwrap();
    assert!(owner.drained_within(TEST_WAIT));
    let pending = owner.pending_for_shutdown(Some(&ticket));
    assert_eq!(pending, PendingWorkers::Drained);
    assert_eq!(
        ticket.progress(pending, Instant::now(), OPERATION, TEST_WAIT),
        MetricsDrain::Drained,
    );
    let (closed, version, result_id, still_queued) = {
        let state = observe.shared.lock();
        let observed = (
            observe.shared.closed.load(Ordering::Acquire),
            state.version,
            state.published.as_ref().map(|figures| figures.request),
            state.pending.as_ref().map(|pending| pending.request.id),
        );
        drop(state);
        observed
    };
    assert_eq!((closed, version, result_id, still_queued), (true, 0, None, None));
}

#[test]
fn recreating_the_metrics_worker_does_not_close_the_view() {
    use crate::bridge::render_thread::RenderContext;

    let old_view = Mutex::new(RenderContext::default());
    let close_old = Arc::clone(&RenderContext::lock(&old_view).view_closed);
    let (old, retired) = MetricsWorker::channel(Arc::default(), Arc::clone(&close_old));
    drop(old);
    retired.publish_one();
    assert_eq!(retired.shared.lock().version, 0);

    let (replacement, producer) = MetricsWorker::channel(Arc::default(), close_old);
    producer.publish_one();
    assert_eq!(replacement.latest().0, 1);
    RenderContext::stop(&old_view);
    producer.publish_one();
    assert_eq!(replacement.latest().0, 1);

    let new_view = RenderContext::default();
    let (reopened, producer) = MetricsWorker::channel(Arc::default(), new_view.view_closed);
    producer.publish_one();
    assert_eq!(reopened.latest().0, 1);
}

#[test]
fn closing_the_view_interrupts_an_active_trace_and_drops_its_pending_figures() {
    use crate::bridge::render_thread::RenderContext;
    use pleochroma::geometry::cuts::StandardGemCuts;
    use std::sync::atomic::AtomicUsize;

    let owner = ViewWorkers::begin();
    let context = Mutex::new(RenderContext::default());
    let view_closed = Arc::clone(&RenderContext::lock(&context).view_closed);
    let (mut worker, publisher) = MetricsWorker::channel(Arc::default(), view_closed);
    let planes = Arc::new(StandardGemCuts::standard_round_brilliant());
    worker.request(
        &planes,
        &Arc::default(),
        &GemMaterial::diamond(),
        [0.1, 0.95, 0.3, 0.4],
        LightingPreset::RingLights,
        None,
    );
    let (entered, trace_entered) = channel();
    let (release, gate) = channel();
    let (observed, result) = channel();
    start_view_worker("metrics", move || {
        let polls = AtomicUsize::new(0);
        let gate = Mutex::new(gate);
        run(&publisher, |evaluator, request, cancelled| {
            let figures = evaluator.evaluate_while(request, &|| {
                if polls.fetch_add(1, Ordering::Relaxed) == 10 {
                    entered.send(()).expect("a cell checkpoint was reached");
                    gate.lock()
                        .expect("the test gate is healthy")
                        .recv_timeout(TEST_WAIT)
                        .expect("the window requested close");
                }
                cancelled()
            });
            observed.send(figures.is_none()).expect("the test sees the outcome");
            figures
        });
    })
    .expect("the view starts its metrics thread");
    assert_eq!(trace_entered.recv_timeout(TEST_WAIT), Ok(()));
    queue_for_pose(&mut worker, 0.5);
    assert_eq!(worker.queued_request(), Some(2));
    RenderContext::stop(&context);
    release.send(()).expect("the blocked cell can continue");
    assert_eq!(result.recv_timeout(TEST_WAIT), Ok(true));
    owner.end();
    assert!(owner.drained_within(TEST_WAIT));
    assert_eq!(owner.take_panicked(), [] as [&str; 0]);
    assert_eq!(worker.latest().0, 0);
    assert!(worker.shared.next_due().is_none());
    drop(worker);
    assert_eq!(result.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
}
