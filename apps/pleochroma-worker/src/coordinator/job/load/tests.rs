//! Tests of the load book: the shared clock, the throughput measurement and `decide`.

use super::{super::WorkerIdentity, *};
use pleochroma_net::messages::LostLight;
use std::time::Duration;

fn worker(label: &str) -> LaneKey {
    LaneKey::Worker(WorkerIdentity::Fingerprint(
        crate::coordinator::test_fingerprint(label),
    ))
}

fn view(key: &LaneKey, connections: usize, idle: usize) -> MachineView {
    MachineView {
        key: key.clone(),
        connections,
        idle,
    }
}

/// `a` equals `b` up to float rounding.
const fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

/// A rate book holding `rate` pixel-samples per second for each key.
fn rates(known: &[(&LaneKey, f64)]) -> RateBook {
    let mut book = RateBook::default();
    for (key, rate) in known {
        book.set((*key).clone(), 1, *rate);
    }
    book
}

/// A lane that answers the three hooks a booking must not hide and records the merge.
struct Hooks {
    merged: std::sync::Mutex<Vec<(u32, usize)>>,
}

impl WorkerLane for Hooks {
    fn name(&self) -> &'static str {
        "hooks"
    }

    fn lost(&self) -> bool {
        false
    }

    fn fatal(&self) -> Option<String> {
        Some("the worker refuses this scene".to_string())
    }

    fn should_yield(&self) -> bool {
        true
    }

    fn chunk_merged(&self, _range: SampleRange, done: u32, sum: &[glam::Vec3], _lost: LostLight) {
        crate::blocks::lock::lock(&self.merged).push((done, sum.len()));
    }

    fn render_chunk(&self, _: &SceneState, _: SampleRange, _: &CancelToken) -> ChunkResult {
        panic!("the test renders nothing");
    }
}

/// A booked lane passes on what its wrapped lane says about the run: the fatal
/// reason, the request to yield its connection, and the merge of its chunks. The old
/// wrapper answered the trait's defaults, so a whole-image picture on a joined worker never
/// ended on the worker's fatal error, never yielded, and never forwarded a chunk.
#[test]
fn a_booked_lane_forwards_fatal_yield_and_the_merge_hook() {
    let load = Arc::new(LoadBook::default());
    let inner = Arc::new(Hooks {
        merged: std::sync::Mutex::default(),
    });
    let ticket = LoadBook::book(&load, worker("quadro"), 1_000.0, false);
    let lane = BookedLane::new(Arc::clone(&inner) as Arc<dyn WorkerLane>, ticket, 1.0);
    assert_eq!(
        lane.fatal().as_deref(),
        Some("the worker refuses this scene")
    );
    assert!(lane.should_yield());
    let range = SampleRange::new(0, 4).expect("a valid range");
    lane.chunk_merged(range, 4, &[glam::Vec3::ONE; 3], LostLight::NONE);
    assert_eq!(*crate::blocks::lock::lock(&inner.merged), vec![(4, 3)]);
}

#[test]
fn an_empty_machine_takes_its_work_over_its_rate() {
    assert!(near(shared_finish_secs(100.0, 2, &[], &[], 50.0), 0.5));
    assert!(
        near(shared_finish_secs(100.0, 0, &[], &[], 50.0), 0.5),
        "cap 0 is 1"
    );
    assert_eq!(shared_finish_secs(0.0, 2, &[], &[], 50.0), f64::INFINITY);
}

/// Without a cap each picture ahead costs the new one at most its own work: the small
/// one shares the machine until it is done, the big one until the new one is.
#[test]
fn a_shared_machine_charges_each_picture_ahead_at_most_the_new_ones_work() {
    let secs = shared_finish_secs(100.0, usize::MAX, &[10.0, 200.0], &[], 50.0);
    assert!(near(secs, (50.0 + 10.0 + 50.0) / 100.0), "{secs}");
}

/// With both connections busy the new picture starts when the first picture is done,
/// then shares the machine with the other one.
#[test]
fn a_full_machine_starts_the_new_picture_when_a_connection_comes_free() {
    // 0.6 s until the 30 is done (each of two at 50/s), then 50 and 50 share: 1.0 s.
    let secs = shared_finish_secs(100.0, 2, &[30.0, 80.0], &[], 50.0);
    assert!(near(secs, 1.6), "{secs}");
    // One connection: the running picture, then the waiting one, then the new one.
    let secs = shared_finish_secs(10.0, 1, &[20.0], &[30.0], 10.0);
    assert!(near(secs, 6.0), "{secs}");
}

#[test]
fn the_clock_runs_at_one_nth_while_n_chunks_trace() {
    let start = Instant::now();
    let mut clock = Clock::new(start);
    assert_eq!(
        clock.read(start + Duration::from_secs(5)),
        0.0,
        "nothing traces"
    );
    clock.set_tracing(start, 2);
    assert!(near(clock.read(start + Duration::from_secs(1)), 0.5));
    clock.set_tracing(start + Duration::from_secs(1), 1);
    assert!(near(clock.read(start + Duration::from_secs(3)), 2.5));
}

/// Nothing of a machine's bookings is left.
const NOTHING_BOOKED: Booked = Booked {
    running: 0,
    waiting_ahead: 0,
};

/// A finished chunk that traced alone measures exactly its work over its time; one cut
/// short measures nothing; the booking ends with its ticket and the measurement stays.
#[test]
fn a_finished_chunk_measures_the_machine() {
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);
    let load = Arc::new(LoadBook::default());
    let key = worker("quadro");
    load.set_now(at(0));
    let short = LoadBook::book(&load, key.clone(), 1_000.0, false);
    short.chunk_begins();
    load.set_now(at(100));
    short.chunk_ends(500.0, false);
    assert_eq!(load.rate(&key), None, "a chunk cut short");
    let ticket = LoadBook::book(&load, key.clone(), 1_000.0, false);
    ticket.chunk_begins();
    load.set_now(at(200));
    ticket.chunk_ends(1_000.0, true);
    let rate = load.rate(&key).expect("a finished chunk");
    assert!((rate - 10_000.0).abs() <= 1e-8, "1000 in 0.1 s: {rate}");
    drop(short);
    drop(ticket);
    assert_eq!(load.booked(&key, u64::MAX), NOTHING_BOOKED);
    assert_eq!(load.rate(&key), Some(rate), "the measurement stays");
}

/// Two chunks tracing side by side each had half of the machine, so the one that
/// finishes measures the whole machine, not its share.
#[test]
fn a_chunk_that_shared_the_machine_measures_the_whole_machine() {
    let start = Instant::now();
    let load = Arc::new(LoadBook::default());
    let key = worker("quadro");
    load.set_now(start);
    let first = LoadBook::book(&load, key.clone(), 1_000.0, false);
    let second = LoadBook::book(&load, key.clone(), 1_000.0, false);
    first.chunk_begins();
    second.chunk_begins();
    load.set_now(start + Duration::from_millis(100));
    first.chunk_ends(1_000.0, true);
    let rate = load.rate(&key).expect("a finished chunk");
    assert!((rate - 20_000.0).abs() <= 1e-8, "1000 in 0.05 s: {rate}");
    drop(second);
    drop(first);
    assert_eq!(load.booked(&key, u64::MAX), NOTHING_BOOKED);
    assert_eq!(load.rate(&key), Some(rate), "the measurement stays");
}

/// A rebooked picture keeps its place among the waiting ones.
#[test]
fn a_rebooked_picture_keeps_its_place_in_the_queue() {
    let load = Arc::new(LoadBook::default());
    let key = worker("quadro");
    let mut first = LoadBook::book(&load, key.clone(), 10.0, true);
    let second = LoadBook::book(&load, key.clone(), 10.0, true);
    first.rebook(LaneKey::Own, false);
    assert_eq!(load.booked(&key, second.id()).waiting_ahead, 0);
    first.rebook(key.clone(), true);
    assert_eq!(first.key(), &key);
    assert_eq!(load.booked(&key, second.id()).waiting_ahead, 1);
    assert_eq!(load.booked(&key, first.id()).waiting_ahead, 0);
    assert_eq!(load.booked(&LaneKey::Own, u64::MAX).running, 0);
}

/// Every speed known (the computer 100, the own lane 10 or 50 pixel-samples/s): a
/// picture waits for the busy computer while that is done first (3 s against 10 s) and
/// takes the own lane once that is (2 s against 3 s); an idle connection is taken.
#[test]
fn a_picture_waits_for_a_fast_busy_computer_unless_the_own_lane_is_done_first() {
    let quadro = worker("quadro");
    let load = Arc::new(LoadBook::default());
    let _running = [
        LoadBook::book(&load, quadro.clone(), 100.0, false),
        LoadBook::book(&load, quadro.clone(), 100.0, false),
    ];
    let busy = [view(&quadro, 2, 0)];
    let slow_own = rates(&[(&quadro, 100.0), (&LaneKey::Own, 10.0)]);
    assert_eq!(
        decide(&busy, true, &slow_own, &load, 100.0, None),
        Decision::Wait(quadro.clone())
    );
    let quick_own = rates(&[(&quadro, 100.0), (&LaneKey::Own, 50.0)]);
    assert_eq!(
        decide(&busy, true, &quick_own, &load, 100.0, None),
        Decision::Own
    );
    let one_idle = [view(&quadro, 3, 1)];
    assert_eq!(
        decide(&one_idle, true, &slow_own, &load, 100.0, None),
        Decision::Take(quadro)
    );
}

/// The picture that waited longer gets the idle connection; a later one waits behind it.
#[test]
fn an_idle_connection_goes_to_the_picture_that_waited_longest() {
    let quadro = worker("quadro");
    let load = Arc::new(LoadBook::default());
    let _running = LoadBook::book(&load, quadro.clone(), 100.0, false);
    let waiting = LoadBook::book(&load, quadro.clone(), 100.0, true);
    let machines = [view(&quadro, 2, 1)];
    let book = rates(&[(&quadro, 100.0), (&LaneKey::Own, 1.0)]);
    assert_eq!(
        decide(&machines, true, &book, &load, 100.0, Some(waiting.id())),
        Decision::Take(quadro.clone())
    );
    assert_eq!(
        decide(&machines, true, &book, &load, 100.0, None),
        Decision::Wait(quadro)
    );
}

/// A batch item running on a computer is work its next picture has to share it with: the
/// idle computer (100/s) wins an empty book, the own lane (10/s) wins once it holds a long
/// item; the machine clock does not count the item as a tracing chunk.
#[test]
fn a_stream_item_counts_as_running_work_for_a_new_picture() {
    let quadro = worker("quadro");
    let load = Arc::new(LoadBook::default());
    let machines = [view(&quadro, 1, 1)];
    let book = rates(&[(&quadro, 100.0), (&LaneKey::Own, 10.0)]);
    assert_eq!(
        decide(&machines, true, &book, &load, 100.0, None),
        Decision::Take(quadro.clone())
    );
    let item = LoadBook::book_stream_item(&load, quadro.clone(), 100_000.0);
    assert_eq!(load.booked(&quadro, u64::MAX).running, 1);
    assert_eq!(load.lock().machines[&quadro].clock.tracing, 0);
    assert_eq!(
        decide(&machines, true, &book, &load, 100.0, None),
        Decision::Own
    );
    drop(item);
}

/// A stream measurement sets the rate, later ones average in with `RATE_WEIGHT`, and a span
/// under `MIN_MEASURED` is ignored.
#[test]
fn a_stream_rate_measurement_moves_the_machine_rate() {
    let load = LoadBook::default();
    let key = worker("quadro");
    load.note_stream_rate(&key, 500.0, 2.0);
    assert!(near(load.rate(&key).expect("measured"), 250.0));
    load.note_stream_rate(&key, 1_000.0, 2.0);
    assert!(near(load.rate(&key).expect("measured"), 325.0));
    load.note_stream_rate(&key, 1_000.0, MIN_MEASURED / 2.0);
    load.note_stream_rate(&key, 0.0, 2.0);
    assert!(near(load.rate(&key).expect("measured"), 325.0));
}

/// Dropping a stream item's ticket ends its booking and leaves the measured rate alone.
#[test]
fn a_dropped_stream_ticket_frees_the_machine() {
    let load = Arc::new(LoadBook::default());
    let key = worker("quadro");
    load.note_stream_rate(&key, 500.0, 2.0);
    let first = LoadBook::book_stream_item(&load, key.clone(), 10.0);
    let second = LoadBook::book_stream_item(&load, key.clone(), 10.0);
    assert_eq!(load.booked(&key, u64::MAX).running, 2);
    drop(first);
    assert_eq!(load.booked(&key, u64::MAX).running, 1);
    drop(second);
    assert_eq!(load.booked(&key, u64::MAX).running, 0);
    assert!(near(load.rate(&key).expect("kept"), 250.0));
}

/// An unknown speed of an idle computer or of the own lane leaves the plain rule; a
/// computer whose connections all serve other jobs is not waited for.
#[test]
fn unknown_speeds_and_foreign_jobs_fall_back_to_the_plain_rule() {
    let quadro = worker("quadro");
    let load = LoadBook::default();
    let idle = [view(&quadro, 2, 2)];
    let own_only = rates(&[(&LaneKey::Own, 10.0)]);
    assert_eq!(
        decide(&idle, true, &own_only, &load, 100.0, None),
        Decision::FirstIdle
    );
    let quadro_only = rates(&[(&quadro, 100.0)]);
    assert_eq!(
        decide(&idle, true, &quadro_only, &load, 100.0, None),
        Decision::FirstIdle
    );
    let foreign = [view(&quadro, 2, 0)];
    let both = rates(&[(&quadro, 100.0), (&LaneKey::Own, 1.0)]);
    assert_eq!(
        decide(&foreign, true, &both, &load, 100.0, None),
        Decision::Own
    );
    assert_eq!(
        decide(&foreign, false, &both, &load, 100.0, None),
        Decision::FirstIdle
    );
}
