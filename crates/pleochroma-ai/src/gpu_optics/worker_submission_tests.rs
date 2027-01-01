//! A fake owner exercises real admission without initializing CUDA or spawning threads.
use super::*;

fn prepare(worker: &Worker) -> OpticalWork {
    worker
        .prepare(
            FinishedStone::new(
                StoneGeometry {
                    planes: &[],
                    tools: &[],
                },
                &[],
            ),
            &GemMaterial::diamond(),
            ObjectiveFidelity::Fast,
            LightingPreset::IsoHemisphere,
            Some(StoneExtent::UNMEASURED),
        )
        .expect("owned preparation")
}

#[test]
fn full_queue_retains_request_until_coordinator_retries() {
    let (sender, receive) = mpsc::sync_channel(1);
    let counters = Arc::new(Counters::default());
    let worker = Worker {
        sender: Some(sender),
        counters: Arc::clone(&counters),
        handle: None,
    };
    let mut first = prepare(&worker);
    let mut second = prepare(&worker);
    assert!(worker.try_submit(&mut first).expect("first admission"));
    assert!(
        !worker
            .try_submit(&mut second)
            .expect("bounded backpressure")
    );
    assert!(second.request.is_some());
    assert_eq!(counters.queued.load(Ordering::Relaxed), 1);
    let first_request = receive.try_recv().expect("first request");
    counters.dequeue(1);
    assert!(
        worker
            .try_submit(&mut second)
            .expect("retry after capacity")
    );
    let second_request = receive.try_recv().expect("second request");
    counters.dequeue(1);
    // Reverse service order is intentionally different from request identity.
    second_request
        .reply
        .send(Err(OpticalError::InvalidInput("second".into())))
        .unwrap_or_else(|_| panic!("second reply"));
    assert!(second.poll());
    assert!(!first.poll());
    drop(first);
    assert!(first_request.cancel.load(Ordering::Relaxed));
    assert!(
        matches!(second.complete(), Err(OpticalError::InvalidInput(reason)) if reason == "second")
    );
}

#[test]
fn disconnected_queue_and_cancelled_preparation_are_explicit_errors() {
    let (sender, receive) = mpsc::sync_channel(1);
    let worker = Worker {
        sender: Some(sender),
        counters: Arc::default(),
        handle: None,
    };
    let mut cancelled = prepare(&worker);
    cancelled.cancel();
    assert!(matches!(
        worker.try_submit(&mut cancelled),
        Err(OpticalError::Cancelled)
    ));
    let mut disconnected = prepare(&worker);
    drop(receive);
    assert!(matches!(
        worker.try_submit(&mut disconnected),
        Err(OpticalError::Runtime(_))
    ));
    assert_eq!(worker.counters.queued.load(Ordering::Relaxed), 0);
}

#[test]
fn scoped_cancellation_resolves_queued_and_backpressured_requests_once() {
    let (sender, receive) = mpsc::sync_channel(2);
    let counters = Arc::new(Counters::default());
    let owner = Worker {
        sender: Some(sender),
        counters: Arc::clone(&counters),
        handle: None,
    };
    let scope = Arc::new(AtomicBool::new(false));
    let mut live = prepare(&owner);
    let mut queued = prepare(&owner);
    let mut backpressured = prepare(&owner);
    queued.set_scope(&scope);
    backpressured.set_scope(&scope);
    assert!(owner.try_submit(&mut live).unwrap());
    assert!(owner.try_submit(&mut queued).unwrap());
    assert!(!owner.try_submit(&mut backpressured).unwrap());

    scope.store(true, Ordering::Relaxed);
    assert!(matches!(
        owner.try_submit(&mut backpressured),
        Err(OpticalError::Cancelled)
    ));
    let first = receive.try_recv().unwrap();
    let batch = collect_fast_batch(first, &receive, &mut VecDeque::new(), 2, 0, &counters);
    assert_eq!(batch.len(), 1);
    assert!(matches!(queued.complete(), Err(OpticalError::Cancelled)));
    assert_eq!(counters.completed.load(Ordering::Relaxed), 1);
    assert_eq!(counters.queued.load(Ordering::Relaxed), 1);
    assert!(counters.error().is_none());

    let valid = batch.into_iter().next().unwrap();
    counters.dequeue(1);
    valid.reply.send(Ok(ScoredOptics::no_geometry())).unwrap();
    assert!(live.complete().is_ok());
    let mut fresh = prepare(&owner);
    assert!(owner.try_submit(&mut fresh).unwrap());
    let next = receive.try_recv().unwrap();
    counters.dequeue(1);
    next.reply.send(Ok(ScoredOptics::no_geometry())).unwrap();
    assert!(fresh.complete().is_ok());
    assert_eq!(counters.queued.load(Ordering::Relaxed), 0);
}
