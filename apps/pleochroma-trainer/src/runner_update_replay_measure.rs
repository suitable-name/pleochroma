//! Opt-in measurement of replay ownership, queue wait and allocation growth under churn.

use super::*;

fn run_replay_churn(cap: usize, budget: usize, rounds: usize, delay: Duration) {
    let mut replay = LabelledStates::with_budget(cap, budget, 4).unwrap();
    for i in 0..cap {
        replay.push(sample(i as f32)).unwrap();
    }
    assert!(!replay.is_empty(), "the measurement needs one admitted row");
    let warmed = replay.len();
    let mut updater =
        test_updater(move |requests, replies| snapshot_worker(requests, &replies, delay));
    let started = Instant::now();
    let mut queue = Duration::ZERO;
    let mut blocked = Duration::ZERO;
    let mut retained = 0;
    let mut frozen_rows = 0;
    let admitted_per_round = (cap / 2).clamp(1, 1_024);
    for iteration in 0..rounds {
        let send = Instant::now();
        updater.start(iteration, replay_job(&replay)).unwrap();
        queue += send.elapsed();
        frozen_rows += replay.len();
        updater.finish_replay_read(Instant::now());
        blocked += updater.replay_wait;
        assert_eq!(updater.in_flight(), Some(iteration));
        let staged: Vec<_> = (0..admitted_per_round)
            .map(|row| sample((iteration * admitted_per_round + row) as f32))
            .collect();
        replay.observe_rollout_staging(
            staged.capacity() * size_of::<LabelledSample>()
                + staged
                    .iter()
                    .map(LabelledSample::payload_bytes)
                    .sum::<usize>(),
        );
        for sample in staged {
            replay.push(sample).unwrap();
            retained = retained.max(replay.retained_bytes());
            assert!(replay.retained_bytes() <= replay.fixed_bytes() + budget);
        }
        assert_eq!(updater.wait().unwrap().unwrap().iteration, iteration);
        assert_eq!(replay.len(), warmed);
        assert_eq!(
            replay.row(replay.len() - 1).unwrap().gain,
            (iteration * admitted_per_round + admitted_per_round - 1) as f32
        );
    }
    let elapsed = started.elapsed().as_secs_f64().max(f64::MIN_POSITIVE);
    let admitted = rounds * admitted_per_round;
    eprintln!(
        "replay rows={} snapshots={rounds} frozen_rows={frozen_rows} admitted={admitted} elapsed_s={elapsed:.6} \
         admission_rows_per_s={:.1} snapshot_rows_per_s={:.1} enqueue_s={:.6} wait_s={:.6} retained_bytes={retained} \
         logical_admission_high_water_bytes={} rollout_staging_high_water_bytes={} rss_peak_bytes={:?}",
        replay.len(),
        admitted as f64 / elapsed,
        frozen_rows as f64 / elapsed,
        queue.as_secs_f64(),
        blocked.as_secs_f64(),
        replay.admission_high_water(),
        replay.staging_high_water(),
        linux_peak_rss(),
    );
}

fn linux_peak_rss() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|line| line.starts_with("VmHWM:"))?
        .split_whitespace()
        .nth(1)?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}

#[test]
fn slow_replay_consumer_drains_before_sustained_byte_and_row_churn() {
    run_replay_churn(16, 192 * 1024, 12, Duration::from_millis(1));
}

#[test]
#[ignore = "opt-in replay memory and queue diagnostic"]
fn replay_churn_measurement() {
    let number = |name, default| {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(default)
    };
    let mib = number("PLEOCHROMA_REPLAY_MEASURE_MIB", 4);
    let budget = mib.checked_mul(1024 * 1024).unwrap();
    let mut example = LabelledStates::new(1);
    example.push(sample(1.0)).unwrap();
    let row_charge = example.legacy_budget_bytes();
    let full = budget / row_charge + 2;
    let rows = number("PLEOCHROMA_REPLAY_MEASURE_ROWS", full);
    let rounds = number("PLEOCHROMA_REPLAY_MEASURE_ROUNDS", 10);
    assert!(budget >= row_charge && rows > 0 && rounds > 0);
    run_replay_churn((rows / 16).max(1), budget, rounds, Duration::from_millis(1));
    run_replay_churn(rows, budget, rounds, Duration::from_millis(1));
}
