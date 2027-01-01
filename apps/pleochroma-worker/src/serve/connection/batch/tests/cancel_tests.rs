//! The session's cancels reach the pipeline's wake-up: a prep thread that waits for room at the
//! stream hub has no timer, so every raise of a batch's cancel flag must be followed by
//! [`BatchPipeline::flags_raised`]. The pipeline double records the flags it finds at each call.

use super::*;

/// `CANCEL` of one batch raises its flag and then wakes the pipeline once: the wake finds the
/// flag already up (a wake before the raise would leave the waiter asleep) and the other batch's
/// flag untouched. A `CANCEL` of a batch that is not in flight wakes nothing.
#[test]
fn a_cancel_of_one_batch_wakes_the_pipeline_after_its_flag_is_up() {
    let (mut session, fake) = fake_session(vec![unfinished(7, 2), unfinished(8, 1)], 8, 0);
    let mut wire = Wire::new(&[]);

    session
        .handle(&mut wire, ClientMessage::Cancel(Cancel { request_id: 7 }))
        .unwrap();
    assert_eq!(fake.wakes.lock().unwrap().as_slice(), [vec![true, false]]);

    session
        .handle(&mut wire, ClientMessage::Cancel(Cancel { request_id: 99 }))
        .unwrap();
    assert_eq!(
        fake.wakes.lock().unwrap().len(),
        1,
        "a cancel of nothing in flight raised no flag and woke nothing"
    );
}

/// Ending the session cancels every unfinished batch and wakes the pipeline once, after every
/// flag is up.
#[test]
fn ending_the_session_wakes_the_pipeline_after_every_flag_is_up() {
    let (mut session, fake) = fake_session(vec![unfinished(7, 2), unfinished(8, 1)], 8, 0);

    session.end(true);

    assert_eq!(fake.wakes.lock().unwrap().as_slice(), [vec![true, true]]);
}

/// A peer that closes mid-batch ends the session through the same cancel of every batch, so the
/// wake follows it there too.
#[test]
fn a_peer_closing_mid_batch_wakes_the_pipeline_after_the_flags_are_up() {
    let (mut session, fake, _clock) = timed_session(vec![unfinished(7, 2)], 0);
    let mut wire = Wire::closing(&[]);

    session.serve_loop(&mut wire).unwrap();

    assert_eq!(fake.wakes.lock().unwrap().as_slice(), [vec![true]]);
}

/// Drive the ordinary `CANCEL` handler with an actual local pipeline. The backend is disabled,
/// and the only injected part is what receives its submit wake.
fn cancel_at_hub(batch: Unfinished, target: Arc<dyn stream_hub::WakeSubmitters>) -> Session {
    let pipeline = Pipeline::start(
        PipelineEnv {
            gpu: Arc::new(GpuBackend::disabled()),
            threads: 1,
            compute_mode: crate::cli::ComputeMode::OnlyCpu,
        },
        &BatchSetup::default(),
        8,
    )
    .with_hub_waker(stream_hub::HubWaker::new(target));
    let mut session = Session::new(Box::new(pipeline), 8);
    session.unfinished.push(batch);
    session
        .handle(
            &mut Wire::new(&[]),
            ClientMessage::Cancel(Cancel { request_id: 7 }),
        )
        .expect("cancel the batch");
    session
}

#[test]
fn the_local_pipeline_wakes_the_hub_once_with_the_cancel_already_visible() {
    struct Record {
        flag: Arc<AtomicBool>,
        seen: mpsc::Sender<bool>,
    }
    impl stream_hub::WakeSubmitters for Record {
        fn wake_submitters(&self) {
            self.seen
                .send(self.flag.load(Ordering::Relaxed))
                .expect("record the wake");
        }
    }

    let batch = unfinished(7, 1);
    let flag = Arc::clone(&batch.cancel);
    let (seen, wakes) = mpsc::channel();
    let mut session = cancel_at_hub(batch, Arc::new(Record { flag, seen }));
    assert_eq!(wakes.try_iter().collect::<Vec<_>>(), [true]);
    session.end(true);
}

/// A full lane leaves the second submit inside the real, untimed wait. No pump frees a slot
/// and nothing closes the hub until after the result is collected.
#[test]
fn a_batch_cancel_wakes_a_submit_blocked_in_the_hub() {
    use crate::test_support::{WAIT, wait_for};

    let core = Arc::new(stream_hub::HubCore::<u32, u32, ()>::new());
    let (conn, _deliveries) = core.register(1);
    core.submit(conn, 6, 10, &|| false).expect("fill the lane");
    let batch = unfinished(7, 1);
    let flag = Arc::clone(&batch.cancel);
    let waiting = Arc::clone(&core);
    let (done, result) = mpsc::channel();
    let worker = crate::blocks::thread_start::spawn_named("waiting-submit", move || {
        let submitted = waiting.submit(conn, 7, 11, &|| flag.load(Ordering::Relaxed));
        done.send(submitted).expect("send submit result");
    })
    .expect("start submitter");
    let blocked = wait_for(WAIT, || core.waiting_submits() == 1);
    let mut session = cancel_at_hub(batch, core.clone());
    let submitted = result.recv_timeout(WAIT);
    core.close();
    session.end(true);
    worker.join().expect("submitter ended");
    assert!(blocked, "the second item never reached the hub wait");
    assert_eq!(
        submitted,
        Ok(Err(11)),
        "cancel must return the waiting item"
    );
}
