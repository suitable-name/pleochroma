use pleochroma_ai::env::{N_COMPONENTS, TeacherLabel, TierSensitivity, flat_len};

use super::{super::imitation::LabelledSample, *};

fn sample(marker: f32) -> LabelledSample {
    let mut state = vec![0.0; flat_len(4)];
    state[0] = marker;
    let tier = TierSensitivity {
        components: [marker; N_COMPONENTS],
        score: marker,
        forward_probe: true,
    };
    let label = TeacherLabel {
        tiers: vec![Some(tier), None],
        oracle_gain: Some(marker),
        oracle_scale: Some(1.0),
        action_target: Some(vec![marker / 100.0, 0.0]),
        evaluations: 0,
    };
    LabelledSample::new(state, vec![true, false], &label)
}

#[test]
fn full_snapshot_shares_rows_and_refuses_a_second_lease_or_mutation() {
    let mut replay = LabelledStates::new(4);
    for marker in 0..10_u16 {
        replay.push(sample(f32::from(marker))).unwrap();
    }
    let before: Vec<_> = (0..replay.len())
        .map(|i| replay.row(i).unwrap().state.as_ptr())
        .collect();
    let snapshot = OwnedImitationBatch::snapshot(&replay, 31, None).unwrap();
    assert!(snapshot.selection.is_none());
    assert_eq!(snapshot.rows.len(), replay.len());
    assert!(
        snapshot
            .rows
            .iter()
            .map(|(row, _)| row.state.as_ptr())
            .eq(before)
    );
    assert!(OwnedImitationBatch::snapshot(&replay, 31, Some(1)).is_err());
    assert!(replay.push(sample(11.0)).is_err());
    drop(snapshot);
    replay.push(sample(11.0)).unwrap();
    assert_eq!(replay.row(3).unwrap().gain, 11.0);
}

#[test]
fn reservoir_membership_matches_historical_seed_draws_and_order_after_eviction() {
    let mut replay = LabelledStates::new(200);
    for marker in 0..400_u16 {
        replay.push(sample(f32::from(marker))).unwrap();
    }
    let mut draws = Vec::new();
    for seed in [0x1234, 0x1234, 0x5678] {
        let count = 32;
        let mut reference: Vec<usize> = (0..count).collect();
        let mut rng = pleochroma_ai::model::Prng::from_stream(seed, 0x534e_4150_5348_4f54);
        for index in count..replay.len() {
            if let Some(slot) = reference.get_mut(rng.next_index(index + 1)) {
                *slot = index;
            }
        }
        reference.sort_unstable();
        let snapshot = OwnedImitationBatch::snapshot(&replay, seed, Some(count)).unwrap();
        assert_eq!(snapshot.selection.as_deref(), Some(reference.as_slice()));
        assert!(reference.iter().any(|&i| i < 50));
        assert!(reference.iter().any(|&i| i >= 150));
        draws.push(reference);
    }
    assert_eq!(draws[0], draws[1]);
    assert_ne!(draws[0], draws[2]);
}

fn done(iteration: usize) -> Reply {
    Reply::Done(Box::new(Ok(UpdateDone {
        iteration,
        adam_before: 0,
        adam_after: 0,
        secs: 0.0,
        export_secs: 0.0,
        train: TrainingMetrics::default(),
        imitation: None,
        net: None,
    })))
}

fn test_updater(worker: impl FnOnce(Receiver<Request>, Sender<Reply>) + Send + 'static) -> Updater {
    let (requests, receiver) = mpsc::channel();
    let (sender, replies) = mpsc::channel();
    let handle = thread::spawn(move || worker(receiver, sender));
    Updater {
        requests: Some(requests),
        replies,
        handle: Some(handle),
        in_flight: None,
        parked: None,
        replay_wait: Duration::ZERO,
    }
}

fn replay_job(replay: &LabelledStates) -> UpdateJob {
    UpdateJob::Imitation {
        batch: OwnedImitationBatch::snapshot(replay, 17, None).unwrap(),
        config: ImitationConfig::default(),
    }
}

fn snapshot_worker(requests: Receiver<Request>, replies: &Sender<Reply>, delay: Duration) {
    for request in requests {
        let Request::Update {
            iteration,
            job: UpdateJob::Imitation { batch, .. },
        } = request
        else {
            panic!("expected an imitation job");
        };
        let row_count = batch.rows.len();
        let first = batch.rows.get(0).unwrap().state[0];
        let last = batch.rows.get(row_count - 1).unwrap().state[0];
        thread::sleep(delay);
        assert_eq!(batch.rows.len(), row_count);
        assert_eq!(batch.rows.get(0).unwrap().state[0], first);
        assert_eq!(batch.rows.get(row_count - 1).unwrap().state[0], last);
        drop(batch);
        if replies.send(done(iteration)).is_err() {
            break;
        }
    }
}

#[test]
fn worker_death_releases_replay_but_the_error_belongs_to_the_install_boundary() {
    let mut replay = LabelledStates::new(3);
    replay.push(sample(1.0)).unwrap();
    let mut updater = test_updater(|requests, _reply| {
        let job = requests.recv().unwrap();
        assert!(matches!(job, Request::Update { .. }));
        drop(job);
    });
    updater.start(0, replay_job(&replay)).unwrap();
    updater.finish_replay_read(Instant::now());
    assert_eq!(updater.in_flight(), Some(0));
    assert!(!replay.is_pinned());
    replay.push(sample(2.0)).unwrap();
    assert!(matches!(
        updater.wait(),
        Err(RunnerError::UpdaterUnavailable(_))
    ));
    assert!(updater.wait().unwrap().is_none());
}

#[test]
fn failed_job_send_leaves_no_read_lease() {
    let (requests, receiver) = mpsc::channel();
    drop(receiver);
    let (_sender, replies) = mpsc::channel();
    let mut updater = Updater {
        requests: Some(requests),
        replies,
        handle: None,
        in_flight: None,
        parked: None,
        replay_wait: Duration::ZERO,
    };
    let mut replay = LabelledStates::new(3);
    replay.push(sample(1.0)).unwrap();
    assert!(updater.start(0, replay_job(&replay)).is_err());
    assert!(!replay.is_pinned());
    assert!(updater.wait().unwrap().is_none());
}

#[path = "runner_update_replay_measure.rs"]
mod measure;

impl Updater {
    pub(in crate::runner) fn reject_config_for_test(disconnected: bool) -> Self {
        let (requests, receiver) = mpsc::channel();
        let (sender, replies) = mpsc::channel();
        let handle = if disconnected {
            drop(receiver);
            None
        } else {
            Some(thread::spawn(move || {
                assert!(matches!(receiver.recv(), Ok(Request::SetPpoConfig(_))));
                sender
                    .send(Reply::Ack(Err(TrainError::InvalidConfig(
                        "injected configuration refusal".into(),
                    ))))
                    .unwrap();
            }))
        };
        Self {
            requests: Some(requests),
            replies,
            handle,
            in_flight: None,
            parked: None,
            replay_wait: Duration::ZERO,
        }
    }
}
