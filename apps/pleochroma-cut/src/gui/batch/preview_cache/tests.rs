use super::*;
use pleochroma_cut_ui_units::{on_ui_thread, pump};

fn pixels() -> Pixels {
    SharedPixelBuffer::<Rgba8Pixel>::new(1, 1)
}

fn is_ready(state: &State, entry_id: i64) -> bool {
    matches!(state.entries.get(&entry_id), Some(Entry::Ready { .. }))
}

/// Asserts that the kept byte total is `held` and that it and the age order match the entries.
fn check(state: &State, held: usize) {
    let mut sum = 0_usize;
    let mut order = BTreeMap::new();
    for (&entry_id, entry) in &state.entries {
        if let Entry::Ready {
            last_used, bytes, ..
        } = entry
        {
            sum += bytes;
            if *bytes > 0 {
                order.insert(*last_used, entry_id);
            }
        }
    }
    assert_eq!(sum, state.held_bytes);
    assert_eq!(state.held_bytes, held);
    assert_eq!(state.by_age, order);
}

/// Requests `entry_id`, gives it to the decoder at `now` and lets that read fail.
fn fail_once(state: &mut State, entry_id: i64, now: Instant) {
    state.lookup_or_enqueue(entry_id);
    assert_eq!(state.begin_next(now), Next::Work(entry_id));
    state.read_failed(entry_id, now);
}

#[test]
fn a_broken_or_panicking_decode_gives_no_picture() {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(2, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("a small picture encodes");
    let png = png.into_inner();
    let (front, top) = decode_or_nothing(Some(&png), Some(b"broken"), decode_to_pixel_buffer);
    assert!(front.is_some() && top.is_none());
    let (front, top) = decode_or_nothing(None, None, decode_to_pixel_buffer);
    assert!(front.is_none() && top.is_none());
    let (front, top) = decode_or_nothing(Some(&png), Some(&png), |_| panic!("boom"));
    assert!(front.is_none() && top.is_none());
}

/// Designs 1 and 4 ready, 3 in flight and 2 queued.
fn state_of_every_kind() -> State {
    let now = Instant::now();
    let mut state = State::default();
    for ready in [1, 4] {
        state.lookup_or_enqueue(ready);
        assert_eq!(state.begin_next(now), Next::Work(ready));
        state.store_decoded(ready, Some(pixels()), None);
    }
    state.lookup_or_enqueue(3);
    assert_eq!(state.begin_next(now), Next::Work(3));
    state.lookup_or_enqueue(2);
    state
}

#[test]
fn only_the_pictures_of_written_designs_are_read_again() {
    let mut state = state_of_every_kind();
    state.forget_all(&[1, 2, 3]);
    assert!(is_ready(&state, 4));
    for gone in [1, 2] {
        assert!(!state.entries.contains_key(&gone), "{gone}");
        assert!(!state.queue.contains(&gone), "{gone}");
    }
    assert_eq!(state.in_flight, Some(3));
    assert!(state.in_flight_stale);
    state.store_decoded(3, Some(pixels()), None);
    assert!(!is_ready(&state, 3));
    assert!(is_ready(&state, 4));
    assert!(matches!(state.lookup_or_enqueue(1), Lookup::Requested));

    let mut state = state_of_every_kind();
    state.forget_all(&[2]);
    assert!(is_ready(&state, 1) && is_ready(&state, 4));
    assert!(!state.in_flight_stale);
    state.store_decoded(3, Some(pixels()), None);
    assert!(is_ready(&state, 3));

    let mut state = state_of_every_kind();
    state.forget_all(&[]);
    assert_eq!(state.entries.len(), 4);
    assert_eq!(state.queue, VecDeque::from([2]));
    assert_eq!(state.in_flight, Some(3));
    assert!(!state.in_flight_stale);
}

#[test]
fn the_pictures_of_a_window_without_a_cache_are_left_alone() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window");
        let version = ui.global::<LibraryModel>().get_preview_cache_version();
        invalidate_all(&ui, &[1]);
        pump(600);
        assert_eq!(
            ui.global::<LibraryModel>().get_preview_cache_version(),
            version
        );
    });
}

#[test]
fn a_miss_is_queued_once_and_then_reported_loading() {
    let mut state = State::default();
    assert!(matches!(state.lookup_or_enqueue(7), Lookup::Requested));
    assert!(matches!(state.lookup_or_enqueue(7), Lookup::Loading));
    assert_eq!(state.queue, VecDeque::from([7]));
}

#[test]
fn the_decoder_takes_the_newest_request_first() {
    let mut state = State::default();
    for id in [1, 2, 3] {
        state.lookup_or_enqueue(id);
    }
    let now = Instant::now();
    assert_eq!(state.begin_next(now), Next::Work(3));
    assert_eq!(state.begin_next(now), Next::Work(2));
    assert_eq!(state.begin_next(now), Next::Work(1));
    assert_eq!(state.begin_next(now), Next::Wait(None));
}

#[test]
fn an_overflowing_queue_forgets_its_oldest_request() {
    let mut state = State::default();
    let max_queued =
        i64::try_from(MAX_QUEUED_REQUESTS).expect("the queue bound is a small constant");
    for id in 0..=max_queued {
        state.lookup_or_enqueue(id);
    }
    assert_eq!(state.queue.len(), MAX_QUEUED_REQUESTS);
    assert!(!state.entries.contains_key(&0));
    check(&state, 0);
    // The forgotten id is requested again by its row's next evaluation.
    assert!(matches!(state.lookup_or_enqueue(0), Lookup::Requested));
}

/// The newest-first eviction order is by recency of lookup, under a byte limit.
#[test]
fn the_least_recently_looked_up_design_is_evicted() {
    let mut state = State::default();
    // Three 1x1 pairs are 24 bytes (two buffers of 4 bytes each, per design: 8).
    for id in 0..3 {
        state.store_decoded(id, Some(pixels()), Some(pixels()));
    }
    // Looking design 0 up makes design 1 the oldest.
    assert!(matches!(state.lookup_or_enqueue(0), Lookup::Ready { .. }));
    state.store_decoded(3, Some(pixels()), Some(pixels()));
    state.evict_to_capacity(24);
    assert!(is_ready(&state, 0));
    assert!(!state.entries.contains_key(&1));
    assert!(is_ready(&state, 3));
    assert_eq!(state.held_bytes, 24);
}

/// The cache is bounded by decoded bytes, not by a count of designs: one big picture evicts
/// several small ones, and the newest design always stays even when it alone exceeds the limit.
#[test]
fn the_cache_evicts_by_decoded_bytes_and_keeps_the_newest_design() {
    let big = || SharedPixelBuffer::<Rgba8Pixel>::new(10, 10);
    let mut state = State::default();
    for id in 0..4 {
        state.store_decoded(id, Some(pixels()), None);
    }
    assert_eq!(state.held_bytes, 16);
    state.evict_to_capacity(16);
    assert_eq!(state.entries.len(), 4, "at the limit nothing is evicted");
    // A 400-byte picture pushes the old designs out, oldest first, but stays itself.
    state.store_decoded(9, Some(big()), None);
    state.evict_to_capacity(100);
    assert_eq!(state.entries.len(), 1);
    assert!(is_ready(&state, 9));
    assert_eq!(state.held_bytes, 400);
}

#[test]
fn designs_without_pictures_are_not_evicted_and_do_not_count() {
    let mut state = State::default();
    for id in 0..100 {
        state.store_decoded(id, None, None);
    }
    for id in 100..103 {
        state.store_decoded(id, Some(pixels()), Some(pixels()));
    }
    state.evict_to_capacity(16);
    for id in 0..100 {
        assert!(is_ready(&state, id), "design {id} holds no pixels");
    }
    assert!(!state.entries.contains_key(&100));
    assert!(is_ready(&state, 101));
    assert!(is_ready(&state, 102));
    assert_eq!(state.held_bytes, 16);
}

#[test]
fn the_kept_total_and_order_match_the_entries() {
    let big = SharedPixelBuffer::<Rgba8Pixel>::new(10, 10);
    let mut state = State::default();
    state.store_decoded(1, Some(pixels()), Some(pixels()));
    check(&state, 8);
    state.store_decoded(2, None, None);
    check(&state, 8);
    state.lookup_or_enqueue(1);
    check(&state, 8);
    state.store_decoded(3, Some(big), None);
    check(&state, 408);
    state.store_decoded(1, Some(pixels()), None);
    check(&state, 404);
    state.lookup_or_enqueue(2);
    check(&state, 404);
    state.forget(3);
    check(&state, 4);
    state.forget(3);
    check(&state, 4);
    fail_once(&mut state, 5, Instant::now());
    check(&state, 4);
    state.store_decoded(6, Some(pixels()), Some(pixels()));
    check(&state, 12);
    state.evict_to_capacity(12);
    check(&state, 12);
    state.evict_to_capacity(8);
    check(&state, 8);
    assert!(!state.entries.contains_key(&1));
    assert!(is_ready(&state, 2));
    assert!(is_ready(&state, 6));
    state.evict_to_capacity(0);
    check(&state, 8);
    assert!(is_ready(&state, 6));
}

#[test]
fn a_failed_read_is_tried_again_without_a_lookup() {
    let start = Instant::now();
    let mut state = State::default();
    fail_once(&mut state, 4, start);
    assert_eq!(
        state.begin_next(start),
        Next::Wait(Some(Duration::from_secs(1)))
    );
    assert!(matches!(state.lookup_or_enqueue(4), Lookup::Loading));
    assert_eq!(state.queue, VecDeque::new());
    assert_eq!(
        state.begin_next(start + Duration::from_millis(999)),
        Next::Wait(Some(Duration::from_millis(1)))
    );
    assert_eq!(
        state.begin_next(start + Duration::from_secs(1)),
        Next::Work(4)
    );
    state.store_decoded(4, Some(pixels()), None);
    assert!(is_ready(&state, 4));
    assert_eq!(
        state.begin_next(start + Duration::from_secs(3600)),
        Next::Wait(None)
    );
    assert!(state.retries.is_empty());
}

#[test]
fn a_lasting_error_ends_after_three_retries() {
    let start = Instant::now();
    let mut state = State::default();
    assert!(matches!(state.lookup_or_enqueue(4), Lookup::Requested));
    let reads = [(0, Some(1)), (1, Some(5)), (6, Some(30)), (36, None)];
    for (at, pause) in reads {
        let now = start + Duration::from_secs(at);
        assert_eq!(state.begin_next(now), Next::Work(4));
        state.read_failed(4, now);
        assert_eq!(
            state.begin_next(now),
            Next::Wait(pause.map(Duration::from_secs))
        );
    }
    assert!(!state.entries.contains_key(&4));
    assert!(!state.retries.contains_key(&4));
    assert_eq!(state.in_flight, None);
    assert!(matches!(state.lookup_or_enqueue(4), Lookup::Requested));
}

#[test]
fn an_invalidation_ends_the_retry() {
    let start = Instant::now();
    let later = start + Duration::from_secs(1);

    // Forgotten while the retry waits.
    let mut state = State::default();
    fail_once(&mut state, 4, start);
    state.forget(4);
    assert_eq!(state.begin_next(later), Next::Wait(None));

    // Forgotten and requested anew while the retry runs.
    let mut state = State::default();
    fail_once(&mut state, 4, start);
    assert_eq!(state.begin_next(later), Next::Work(4));
    state.forget(4);
    assert!(matches!(state.lookup_or_enqueue(4), Lookup::Requested));
    state.read_failed(4, later);
    assert!(state.retries.is_empty());
    assert_eq!(state.begin_next(later), Next::Work(4));
}

#[test]
fn a_new_request_comes_before_a_due_retry_and_the_longest_due_first() {
    let start = Instant::now();
    let mut state = State::default();
    fail_once(&mut state, 1, start);
    fail_once(&mut state, 2, start + Duration::from_millis(100));
    let now = start + Duration::from_secs(2);
    state.lookup_or_enqueue(3);
    for id in [3, 1, 2] {
        assert_eq!(state.begin_next(now), Next::Work(id));
        state.store_decoded(id, None, None);
    }
    assert_eq!(state.begin_next(now), Next::Wait(None));
}

#[test]
fn a_waiting_decoder_wakes_for_a_request_and_for_the_end() {
    // A request arriving while a retry waits is served first.
    let shared = Shared::new();
    shared.lookup(1);
    assert_eq!(shared.next_request(), Some(1));
    shared.read_failed(1);
    shared.lookup(2);
    assert_eq!(shared.next_request(), Some(2));

    let shared = Shared::new();
    shared.close();
    assert_eq!(shared.next_request(), None);

    let shared = Shared::new();
    shared.lookup(1);
    assert_eq!(shared.next_request(), Some(1));
    shared.read_failed(1);
    shared.close();
    assert_eq!(shared.next_request(), None);

    let shared = Shared::new();
    std::thread::scope(|scope| {
        let decoder = scope.spawn(|| shared.next_request());
        shared.close();
        assert_eq!(decoder.join().expect("the decoder thread ends"), None);
    });
}

#[test]
fn a_decode_finishing_after_its_design_was_invalidated_is_discarded() {
    let now = Instant::now();
    let mut state = State::default();
    state.lookup_or_enqueue(5);
    assert_eq!(state.begin_next(now), Next::Work(5));
    state.forget(5);
    state.store_decoded(5, Some(pixels()), Some(pixels()));
    assert!(!state.entries.contains_key(&5));
    // The design decodes afresh on its next lookup.
    assert!(matches!(state.lookup_or_enqueue(5), Lookup::Requested));
    assert_eq!(state.begin_next(now), Next::Work(5));
    state.store_decoded(5, Some(pixels()), Some(pixels()));
    assert!(is_ready(&state, 5));
}

#[test]
fn invalidating_a_design_removes_it_from_the_cache_and_the_queue() {
    let mut state = State::default();
    state.store_decoded(1, Some(pixels()), Some(pixels()));
    state.lookup_or_enqueue(2);
    state.forget(1);
    state.forget(2);
    assert!(state.entries.is_empty());
    assert_eq!(state.queue, VecDeque::new());
}

#[test]
fn the_cache_holds_655_pairs_of_the_default_size() {
    let side = crate::settings::model::DEFAULT_PREVIEW_SIZE as usize;
    let pair = 2 * side * side * size_of::<Rgba8Pixel>();
    assert_eq!(side, 160);
    assert_eq!(MAX_CACHED_BYTES, 128 * 1024 * 1024);
    assert_eq!(MAX_CACHED_BYTES / pair, 655);
}

#[test]
fn the_thumbnail_decoder_ends_with_its_window() {
    let shared = Arc::new(Shared::new());
    CURRENT.set(Some(CloseOnDrop(Arc::clone(&shared))));
    let decoder_cache = Arc::clone(&shared);
    let decoder = std::thread::spawn(move || decoder_cache.next_request());

    crate::gui::window_local::release_all();
    let closed = shared.lock().closed;
    assert!(closed, "releasing the holder closes the cache");
    assert_eq!(decoder.join().expect("the decoder ends"), None);

    drop(CloseOnDrop(Arc::clone(&shared)));
    assert!(shared.lock().closed);
}
