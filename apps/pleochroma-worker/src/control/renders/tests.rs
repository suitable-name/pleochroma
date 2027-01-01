//! Tests of the book of active renders: guards, thread binding, ordering, the rate window,
//! warm-up per book and the status fill.

use super::*;
use crate::blocks::thread_start::spawn_named;
use pleochroma_net::messages::PeerRole;
use std::sync::Barrier;

/// A book of its own, with a tracker of its own: tests never see each other's renders.
fn book() -> Arc<RenderBook> {
    RenderBook::new(Tracker::new())
}

fn start(device: &str) -> ActiveRenderStart {
    ActiveRenderStart {
        device: device.to_owned(),
        fingerprint: "ab".repeat(32),
        kind: RenderKind::Live,
        engine: PATH_TRACED.to_owned(),
        width: 640,
        height: 360,
        target: Some(512),
        route: RenderRoute::new(true, 0),
    }
}

/// The renders of `book`, newest first, with no warm-up counts.
fn mine(book: &RenderBook) -> Vec<ActiveRender> {
    book.snapshot_with(None)
}

#[test]
fn begin_progress_and_drop_update_the_snapshot() {
    let book = book();
    let guard = book.begin(start("t-life"));
    let listed = mine(&book);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, guard.id());
    assert_eq!(listed[0].samples_done, 0);
    assert_eq!(listed[0].samples_target, Some(512));
    assert_eq!(listed[0].kind, RenderKind::Live);
    assert!(listed[0].started_unix > 1_600_000_000);

    guard.progress(128);
    guard.route(&RenderRoute::new(false, 2));
    guard.rate(4.5);
    let listed = mine(&book);
    assert_eq!(listed[0].samples_done, 128);
    assert_eq!(listed[0].route, "2 render computers");
    assert_eq!(listed[0].route_kind, RouteKind::RenderComputers);
    assert_eq!(listed[0].rate_mps, Some(4.5));

    drop(guard);
    assert_eq!(mine(&book), [] as [ActiveRender; 0]);
}

#[test]
fn the_thread_helpers_follow_the_current_render() {
    let book = book();
    let _bound = book.bind_thread();
    note_progress(9);
    note_route(&RenderRoute::new(false, 3));
    assert!(mine(&book).is_empty(), "no render, nothing recorded");

    let guard = begin(start("t-thread"));
    note_progress(33);
    note_route(&RenderRoute::new(true, 1));
    let listed = mine(&book);
    assert_eq!(listed[0].samples_done, 33);
    assert_eq!(listed[0].route, "This computer + 1 render computer");
    assert_eq!(
        listed[0].route_kind,
        RouteKind::ThisComputerAndRenderComputers
    );

    drop(guard);
    note_progress(34);
    assert!(mine(&book).is_empty(), "a finished render stays gone");
}

/// A [`RouteSink`] made on the thread that serves a render sets that render's
/// route from another thread; made on a thread with no render it sets nothing.
#[test]
fn a_route_sink_sets_the_route_of_its_render_from_another_thread() {
    let book = book();
    let _bound = book.bind_thread();
    let none = route_sink();
    let guard = begin(start("t-sink"));
    let sink = route_sink();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            sink.set(&RenderRoute::new(false, 2));
            none.set(&RenderRoute::new(false, 5));
        });
    });
    let listed = mine(&book);
    assert_eq!(listed[0].route, "2 render computers");
    drop(guard);
}

#[test]
fn the_newest_render_comes_first() {
    let book = book();
    let first = book.begin(start("t-order-a"));
    let second = book.begin(start("t-order-b"));
    let third = book.begin(start("t-order-c"));
    let listed = mine(&book);
    let names: Vec<&str> = listed.iter().map(|r| r.device.as_str()).collect();
    assert_eq!(names, ["t-order-c", "t-order-b", "t-order-a"]);
    assert!(listed[0].id > listed[1].id && listed[1].id > listed[2].id);
    drop(second);
    let names: Vec<String> = mine(&book).into_iter().map(|r| r.device).collect();
    assert_eq!(names, ["t-order-c", "t-order-a"]);
    drop((first, third));
    assert_eq!(mine(&book), [] as [ActiveRender; 0]);
}

#[test]
fn guards_on_several_threads_are_listed_together() {
    const THREADS: usize = 6;
    let book = book();
    let ready = Arc::new(Barrier::new(THREADS + 1));
    let leave = Arc::new(Barrier::new(THREADS + 1));
    let workers: Vec<_> = (0..THREADS)
        .map(|n| {
            let (ready, leave) = (Arc::clone(&ready), Arc::clone(&leave));
            let book = Arc::clone(&book);
            spawn_named(&format!("test-render-{n}"), move || {
                let guard = book.begin(start(&format!("t-conc-{n}")));
                guard.progress(u32::try_from(n).unwrap() + 1);
                ready.wait();
                leave.wait();
            })
            .expect("the test thread starts")
        })
        .collect();
    ready.wait();
    let listed = mine(&book);
    assert_eq!(listed.len(), THREADS);
    for n in 0..THREADS {
        let render = listed
            .iter()
            .find(|r| r.device == format!("t-conc-{n}"))
            .expect("every thread's render is listed");
        assert_eq!(render.samples_done, u32::try_from(n).unwrap() + 1);
    }
    let mut ids: Vec<u64> = listed.iter().map(|r| r.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), THREADS, "ids are unique");
    leave.wait();
    for worker in workers {
        worker.join().unwrap();
    }
    assert_eq!(mine(&book), [] as [ActiveRender; 0]);
}

#[test]
fn a_panic_drops_the_entry() {
    let book = book();
    let for_panic = Arc::clone(&book);
    let result = std::panic::catch_unwind(move || {
        let _guard = for_panic.begin(start("t-panic"));
        assert_eq!(mine(&for_panic).len(), 1);
        panic!("the request failed");
    });
    assert!(result.is_err());
    assert_eq!(mine(&book), [] as [ActiveRender; 0]);
    // The book still works after the unwind.
    let again = book.begin(start("t-panic"));
    assert_eq!(mine(&book).len(), 1);
    drop(again);
}

#[test]
fn a_guard_may_be_dropped_on_another_thread() {
    let book = book();
    let guard = book.begin(start("t-move"));
    spawn_named("test-drop-guard", move || drop(guard))
        .expect("the test thread starts")
        .join()
        .unwrap();
    assert_eq!(mine(&book), [] as [ActiveRender; 0]);
}

#[test]
fn preparing_shows_only_until_the_first_sample() {
    let book = book();
    let guard = book.begin(start("t-prep"));
    let waiting = book
        .snapshot_with(Some((12, 40)))
        .into_iter()
        .find(|r| r.id == guard.id())
        .unwrap();
    assert_eq!(waiting.preparing, Some((12, 40)));
    guard.progress(1);
    let tracing = book
        .snapshot_with(Some((12, 40)))
        .into_iter()
        .find(|r| r.id == guard.id())
        .unwrap();
    assert_eq!(tracing.preparing, None);
}

/// Two books in one process list only their own renders, and a thread bound to one
/// sends its progress and route there and to no other.
#[test]
fn two_books_do_not_see_each_others_renders() {
    let first = book();
    let second = book();
    let in_first = first.begin(start("t-first"));
    let in_second = second.begin(start("t-second"));
    assert_eq!(mine(&first).len(), 1);
    assert_eq!(mine(&first)[0].device, "t-first");
    assert_eq!(mine(&second).len(), 1);
    assert_eq!(mine(&second)[0].device, "t-second");

    // This thread's last `begin` was on the second book: its progress goes there only.
    note_progress(77);
    assert_eq!(mine(&second)[0].samples_done, 77);
    assert_eq!(mine(&first)[0].samples_done, 0);
    drop(in_first);
    assert_eq!(mine(&first), [] as [ActiveRender; 0]);
    assert_eq!(mine(&second).len(), 1, "the other book is untouched");
    drop(in_second);
}

/// The warm-up a book reports is the one of its own tracker.
#[test]
fn a_book_reports_the_warm_up_of_its_own_tracker_only() {
    let first = book();
    let second = book();
    first.warmup().remote().note(1, 3, 8);
    let waiting = first.begin(start("t-warm"));
    let idle = second.begin(start("t-idle"));
    let listed_first = first.snapshot();
    let listed_second = second.snapshot();
    assert_eq!(listed_first[0].preparing, Some((3, 8)));
    assert_eq!(listed_second[0].preparing, None);
    {
        let _bound = first.bind_thread();
        assert_eq!(preparing(), Some((3, 8)));
    }
    {
        let _bound = second.bind_thread();
        assert_eq!(preparing(), None);
    }
    drop((waiting, idle));
}

/// A thread bound to no book lists nothing and has no warm-up to report.
#[test]
fn a_thread_bound_to_no_book_lists_nothing() {
    // A test thread may have run a test before this one: start from no binding.
    CONTEXT.with(|context| *context.borrow_mut() = Context::default());
    let guard = begin(start("t-unbound"));
    assert_eq!(guard.id(), 0);
    guard.progress(5);
    note_progress(5);
    assert_eq!(preparing(), None);
    route_sink().set(&RenderRoute::new(false, 2));
}

#[test]
fn the_rate_is_measured_over_a_window() {
    let now = Instant::now();
    let mut entry = Entry::new(1, start("t-rate"), now);
    entry.record(10, now + Duration::from_millis(500));
    assert_eq!(entry.render.rate_mps, None, "too early for a rate");
    entry.record(40, now + Duration::from_secs(2));
    // 40 samples of 640 x 360 pixels in 2 s.
    let rate = entry.render.rate_mps.expect("a window passed");
    assert!(
        (rate - 40.0 * 640.0 * 360.0 / 2.0 / 1.0e6).abs() < 1e-9,
        "{rate}"
    );
    // A restart (fewer samples than before) begins a new window.
    entry.record(5, now + Duration::from_secs(3));
    assert_eq!(entry.render.samples_done, 5);
    assert_eq!(entry.anchor.1, 5);
}

/// A restart reports fewer samples than the window began with; the rate of the run before it
/// is not shown for the new one.
#[test]
fn a_restart_drops_the_rate_of_the_run_before_it() {
    let now = Instant::now();
    let mut entry = Entry::new(1, start("t-restart"), now);
    entry.record(40, now + Duration::from_secs(2));
    assert!(entry.render.rate_mps.is_some(), "a rate was measured");

    entry.record(5, now + Duration::from_secs(3));
    assert_eq!(entry.render.rate_mps, None, "the old run's rate is gone");
    entry.record(30, now + Duration::from_secs(5));
    assert!(
        entry.render.rate_mps.is_some(),
        "the new run measures its own"
    );
}

/// A render that reports no new sample for two windows shows no rate: when it reports the same
/// samples again, and when it reports nothing at all (the status asks at a later time).
#[test]
fn a_render_that_stopped_progressing_shows_no_rate() {
    let now = Instant::now();
    let mut entry = Entry::new(1, start("t-stall"), now);
    entry.record(40, now + Duration::from_secs(2));
    assert!(entry.render.rate_mps.is_some());
    entry.record(40, now + Duration::from_secs(3));
    assert!(
        entry.render.rate_mps.is_some(),
        "less than two windows without a sample is no stall"
    );
    entry.record(40, now + Duration::from_secs(7));
    assert_eq!(
        entry.render.rate_mps, None,
        "the same samples for two windows"
    );

    let book = book();
    let guard = book.begin(start("t-silent"));
    guard.progress(10);
    guard.rate(4.5);
    let fresh = book.snapshot_at(None, Instant::now());
    assert_eq!(fresh[0].rate_mps, Some(4.5));
    let later = book.snapshot_at(None, Instant::now() + Duration::from_secs(60));
    assert_eq!(later[0].rate_mps, None, "nothing was reported for a minute");
    assert_eq!(later[0].samples_done, 10, "the samples stay as they were");
}

#[test]
fn identities_routes_and_engines_read_as_plain_words() {
    let hex = "cd".repeat(32);
    assert_eq!(
        viewer_identity(&format!("certificate:{hex}")),
        ("cdcdcdcd".to_owned(), hex)
    );
    assert_eq!(
        viewer_identity("address:10.0.0.8"),
        ("10.0.0.8".to_owned(), String::new())
    );
    assert_eq!(viewer_identity(""), ("Viewer".to_owned(), String::new()));

    assert_eq!(route_text(true, 0), "This computer");
    assert_eq!(route_text(false, 0), "This computer");
    assert_eq!(route_text(false, 1), "1 render computer");
    assert_eq!(route_text(false, 2), "2 render computers");
    assert_eq!(route_text(true, 1), "This computer + 1 render computer");
    assert_eq!(route_text(true, 3), "This computer + 3 render computers");
    assert_eq!(engine_text(true), "Ray-Traced");
    assert_eq!(engine_text(false), "Path-Traced");
}

/// The kind is the fact and the text is its wording; the own lane is decided by the kind
/// (no reading the route back from its text).
#[test]
fn a_route_carries_its_kind_next_to_its_text() {
    let cases = [
        (true, 0, "This computer", RouteKind::ThisComputer),
        (false, 0, "This computer", RouteKind::ThisComputer),
        (false, 1, "1 render computer", RouteKind::RenderComputers),
        (false, 2, "2 render computers", RouteKind::RenderComputers),
        (
            true,
            1,
            "This computer + 1 render computer",
            RouteKind::ThisComputerAndRenderComputers,
        ),
    ];
    for (own, workers, text, kind) in cases {
        let route = RenderRoute::new(own, workers);
        assert_eq!((route.text.as_str(), route.kind), (text, kind));
    }
    // A render route whose text starts with the same words but is another kind is not
    // taken for the own lane.
    let mut remote = render_of("", RenderRoute::new(false, 2));
    "This computer is busy elsewhere".clone_into(&mut remote.route);
    assert!(!uses_this_computer(&remote));
}

/// Without an own lane a render with no joined computer yet is not this computer's work, so it
/// does not count the own lane busy. Fails when such a render falls back to `new`.
#[test]
fn a_render_without_any_lane_yet_is_not_shown_on_this_computer() {
    let unassigned = render_of("", RenderRoute::without_own_lane(0));
    assert_eq!(unassigned.route, WAITING_FOR_COMPUTER);
    assert!(!uses_this_computer(&unassigned));
    assert!(!own_lane_busy(false, std::slice::from_ref(&unassigned)));
    assert_eq!(RenderRoute::without_own_lane(2), RenderRoute::new(false, 2));
}

/// The job rows and the renders name the own lane with one constant: the status hands
/// [`THIS_COMPUTER`] to the job rows and spells no name of its own. Fails when it does.
#[test]
fn the_status_names_the_own_lane_with_the_renders_constant() {
    let status = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/control/status.rs"
    ))
    .expect("the status source");
    assert!(status.contains("job_rows(&jobs, &names, renders::THIS_COMPUTER)"));
    assert!(!status.contains("\"this computer\""));
    assert_eq!(THIS_COMPUTER, "This computer");
}

#[test]
fn a_device_without_a_name_shows_its_short_fingerprint() {
    let book = book();
    let guard = book.begin(ActiveRenderStart {
        device: String::new(),
        fingerprint: "12345678".repeat(8),
        ..start("")
    });
    let listed: Vec<ActiveRender> = book
        .snapshot_with(None)
        .into_iter()
        .filter(|r| r.id == guard.id())
        .collect();
    assert_eq!(listed[0].device, "12345678");
}

fn render_of(fingerprint: &str, route: RenderRoute) -> ActiveRender {
    let mut entry = Entry::new(
        1,
        ActiveRenderStart {
            fingerprint: fingerprint.to_owned(),
            route,
            ..start("short")
        },
        Instant::now(),
    );
    entry.record(1, Instant::now());
    entry.render
}

#[test]
fn the_status_fill_names_devices_and_marks_their_activity() {
    let phone = "aa".repeat(32);
    let tablet = "bb".repeat(32);
    let mut renders = vec![
        render_of(&phone, RenderRoute::new(true, 0)),
        render_of("", RenderRoute::new(true, 0)),
    ];
    let names = HashMap::from([(phone.clone(), "Phone 1".to_owned())]);
    apply_device_names(&mut renders, &names);
    assert_eq!(renders[0].device, "Phone 1");
    assert_eq!(
        renders[1].device, "short",
        "no fingerprint, no name to look up"
    );

    let mut devices = vec![
        DeviceStatus::new("Phone 1", phone.clone(), PeerRole::Viewer),
        DeviceStatus::new("Tablet", tablet, PeerRole::Viewer),
    ];
    mark_device_activity(&mut devices, &renders);
    assert_eq!(devices[0].activity, "Rendering");
    assert_eq!(devices[1].activity, "");

    // A job's own activity text is kept.
    let mut busy = vec![DeviceStatus::new("Phone 1", phone, PeerRole::Viewer)];
    "Rendering Final render".clone_into(&mut busy[0].activity);
    mark_device_activity(&mut busy, &renders);
    assert_eq!(busy[0].activity, "Rendering Final render");
}

#[test]
fn the_own_lane_is_busy_for_a_job_or_a_render_that_uses_it() {
    let own = render_of("", RenderRoute::new(true, 1));
    let remote = render_of("", RenderRoute::new(false, 2));
    assert!(uses_this_computer(&own));
    assert!(!uses_this_computer(&remote));
    assert!(!own_lane_busy(false, &[]));
    assert!(own_lane_busy(true, &[]));
    assert!(own_lane_busy(false, std::slice::from_ref(&own)));
    assert!(!own_lane_busy(false, std::slice::from_ref(&remote)));
    assert!(own_lane_busy(false, &[remote, own]));
}
