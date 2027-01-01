use super::*;
use crate::harness_support::refuse_next_thread;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};

type Answer = Result<u32, String>;
const DRAIN_WAIT: Duration = Duration::from_secs(10);

pub(in crate::bridge) fn write_temp_hdr(name: &str, salt: f32) -> PathBuf {
    let pixels: Vec<image::Rgb<f32>> = (0..64)
        .map(|i| image::Rgb([(i as f32).mul_add(0.01, salt), 0.5, 0.25]))
        .collect();
    let mut bytes = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut bytes)
        .encode(&pixels, 16, 4)
        .unwrap();
    let path = std::env::temp_dir().join(format!(
        "pleochroma-cut-hdr-asset-{name}-{}.hdr",
        std::process::id()
    ));
    std::fs::write(&path, &bytes).unwrap();
    path
}

/// A dropped map releases its asset and the source bytes kept for uploads (up to 64 MiB)
/// when its last owner lets go.
#[test]
fn a_dropped_map_releases_its_kept_source_bytes() {
    let path = write_temp_hdr("released", 0.3);
    let (map, asset) = load_hdr_file(&path).unwrap();
    let hash = *asset.content_hash();
    let weak_asset = Arc::downgrade(&asset);
    drop(asset);
    assert!(
        weak_asset.upgrade().is_some(),
        "held while the map is alive"
    );
    drop(map);
    assert!(
        weak_asset.upgrade().is_none(),
        "the asset and its bytes are freed"
    );
    assert!(asset_by_hash(&hash).is_none());
    let _ = std::fs::remove_file(&path);
}

/// Swapping the shown map releases the old owner's kept source bytes at the swap, without a
/// later lookup, and the new owner keeps its own identity. Fails when the swap leaves the
/// dropped map's bytes in the registry.
#[test]
fn swapping_the_shown_map_releases_the_old_bytes_and_keeps_the_new_identity() {
    let first = write_temp_hdr("swap-first", 0.4);
    let second = write_temp_hdr("swap-second", 0.5);
    let mut ctx = crate::bridge::render_thread::RenderContext::default();

    let (map_a, asset_a) = load_hdr_file(&first).unwrap();
    let bytes_a = Arc::downgrade(&asset_a.upload_bytes().unwrap());
    drop(asset_a);
    ctx.set_env_map(map_a, "a");
    let (map_b, asset_b) = load_hdr_file(&second).unwrap();
    let file_b = std::fs::read(&second).unwrap();
    assert!(bytes_a.upgrade().is_some(), "the shown map keeps its bytes");

    ctx.set_env_map(Arc::clone(&map_b), "b");
    assert!(
        bytes_a.upgrade().is_none(),
        "the replaced map's bytes are released at the swap"
    );
    assert!(Arc::ptr_eq(&asset_for(&map_b).unwrap(), &asset_b));
    assert_eq!(*asset_b.upload_bytes().unwrap(), file_b);

    let bytes_b = Arc::downgrade(&asset_b.upload_bytes().unwrap());
    drop((asset_b, map_b));
    ctx.clear_env_map();
    assert!(bytes_b.upgrade().is_none(), "back to the studio rig");
    let built = Arc::new(EnvironmentMap::uniform(2, 2, [1.0; 3]));
    assert!(asset_for(&built).is_none());
    let other = EnvironmentMap::uniform(2, 2, [1.0; 3]).with_origin(Arc::new(5_u32));
    assert!(asset_for(&Arc::new(other)).is_none());
    let _ = std::fs::remove_file(&first);
    let _ = std::fs::remove_file(&second);
}

#[test]
fn a_loaded_map_is_named_by_its_file_hash_and_found_by_it() {
    let path = write_temp_hdr("named", 0.1);
    let (map, asset) = load_hdr_file(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(asset.content_hash(), &content_hash(&bytes));
    let SceneEnvironment::Hdr(env) = scene_environment(Some(&map)) else {
        panic!("an HDR map must be named as one");
    };
    assert_eq!(env, asset.environment());
    assert_eq!((env.width, env.height), (16, 4));
    assert!(Arc::ptr_eq(
        &asset_by_hash(&env.content_hash).unwrap(),
        &asset
    ));
    assert_eq!(*asset.upload_bytes().unwrap(), bytes);
    assert!(asset.transferable());
    assert_eq!(scene_environment(None), SceneEnvironment::Studio);
    let _ = std::fs::remove_file(&path);
}

/// The bytes exist once: the buffer the file was read into is the one an upload gets, and it
/// never grew while it was filled.
#[test]
fn a_loaded_map_keeps_the_buffer_it_was_read_into() {
    let path = write_temp_hdr("one-buffer", 0.6);
    let seen = std::cell::Cell::new(std::ptr::null::<u8>());
    let (_map, asset) = load_verified_hdr_with(
        &path,
        None,
        |path| {
            let read = read_snapshot(path)?;
            seen.set(read.0.as_ptr());
            Ok(read)
        },
        content_hash,
    )
    .unwrap();
    let first = asset.upload_bytes().unwrap();
    assert_eq!(first.as_ptr(), seen.get());
    assert!(Arc::ptr_eq(&first, &asset.upload_bytes().unwrap()));

    let read = read_snapshot(&path).unwrap().0;
    assert_eq!(read.capacity(), read.len() + 1);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_file_over_the_limit_is_refused_before_it_is_read() {
    let folder = tempfile::tempdir().unwrap();
    let sparse = |name: &str, len: u64| {
        let path = folder.path().join(name);
        std::fs::File::create(&path).unwrap().set_len(len).unwrap();
        path
    };
    let check = |path: &Path| check_file(path, &std::fs::metadata(path).unwrap());
    let at_limit = sparse("at.hdr", MAX_HDR_FILE_BYTES);
    let over = sparse("over.hdr", MAX_HDR_FILE_BYTES + 1);
    let missing = folder.path().join("missing.hdr");
    let larger = format!("The HDR map {} is larger than 256 MiB.", over.display());
    let not_a_file = format!("The HDR map {} is not a file.", folder.path().display());

    assert_eq!(check(&at_limit), Ok(()));
    assert_eq!(check(&over), Err(larger.clone()));
    assert_eq!(check(folder.path()), Err(not_a_file.clone()));
    assert_eq!(read_snapshot(&over).map(|_| ()), Err(larger));
    assert_eq!(read_snapshot(folder.path()).map(|_| ()), Err(not_a_file));
    assert_eq!(
        read_snapshot(&missing).map(|_| ()),
        Err(format!("The HDR map {} is missing.", missing.display()))
    );
}

/// The reason of the file limit: it fails when the decode limit alone is raised.
#[test]
fn every_picture_the_decoder_takes_fits_the_file_limit() {
    let texels = HdrLimits::DEFAULT.max_decoded_bytes / 12;
    let file = std::hint::black_box(texels * 4 * 102 / 100);
    assert!(file < MAX_HDR_FILE_BYTES, "{file}");
    assert_eq!(MAX_HDR_FILE_BYTES, u64::from(MAX_ASSET_LEN));
}

/// A large file's bytes are re-read for the upload; if the file changed since it
/// was loaded, the upload fails clearly instead of sending other bytes.
#[test]
fn a_changed_file_fails_the_upload_instead_of_sending_other_bytes() {
    let path = write_temp_hdr("changed", 0.2);
    let (_map, asset) = load_hdr_file(&path).unwrap();
    let reread = HdrAsset {
        content_hash: asset.content_hash,
        width: asset.width,
        height: asset.height,
        path: asset.path.clone(),
        file: asset.file.clone(),
        len: asset.len,
        bytes: None,
    };
    assert_eq!(
        *reread.upload_bytes().unwrap(),
        std::fs::read(&path).unwrap()
    );
    std::fs::write(&path, b"#?RADIANCE\nsomething else").unwrap();
    let err = reread.upload_bytes().unwrap_err();
    assert!(err.contains("changed since it was loaded"), "{err}");
    let _ = std::fs::remove_file(&path);
}

/// A full sentence is not wrapped into another on its way to the cutter.
#[test]
fn a_missing_map_is_reported_in_one_sentence() {
    use crate::bridge::remote::remote_render::RemoteError;

    let path = write_temp_hdr("one-sentence", 0.7);
    let (_map, asset) = load_hdr_file(&path).unwrap();
    let reread = HdrAsset {
        content_hash: asset.content_hash,
        width: asset.width,
        height: asset.height,
        path: asset.path.clone(),
        file: asset.file.clone(),
        len: asset.len,
        bytes: None,
    };
    let shown = || RemoteError::Asset(reread.upload_bytes().unwrap_err()).to_string();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        shown(),
        format!("The HDR map {} is missing.", path.display())
    );
    std::fs::write(&path, b"#?RADIANCE\nsomething else").unwrap();
    assert_eq!(
        shown(),
        format!(
            "The HDR map {} changed since it was loaded. Load it again to render with the \
             coordinator.",
            path.display()
        )
    );
    let _ = std::fs::remove_file(&path);
}

/// The registry owns nothing: a dropped map's asset is gone before anything looks it up.
#[test]
fn a_lookup_alone_releases_a_dropped_map() {
    let lookups: [fn() -> bool; 2] = [
        || asset_by_hash(&[0xAB; 32]).is_none(),
        || asset_for(&Arc::new(EnvironmentMap::uniform(4, 2, [1.0; 3]))).is_none(),
    ];
    for lookup in lookups {
        let path = write_temp_hdr("looked-up", 0.6);
        let (map, asset) = load_hdr_file(&path).unwrap();
        let weak = Arc::downgrade(&asset);
        drop(asset);
        drop(map);
        assert!(weak.upgrade().is_none(), "dead before any lookup");
        assert!(lookup());
        let _ = std::fs::remove_file(&path);
    }
}

/// The file is read and hashed once, and what was hashed is what is decoded.
#[test]
fn one_read_and_digest_verify_the_decoded_snapshot() {
    let path = write_temp_hdr("verified-once", 1.0);
    let expected = hash_hex(&content_hash(&std::fs::read(&path).unwrap()));
    let reads = std::cell::Cell::new(0);
    let digests = std::cell::Cell::new(0);
    let (map, asset) = load_verified_hdr_with(
        &path,
        Some(&expected),
        |path| {
            reads.set(reads.get() + 1);
            read_snapshot(path)
        },
        |bytes| {
            digests.set(digests.get() + 1);
            content_hash(bytes)
        },
    )
    .unwrap();
    assert_eq!((reads.get(), digests.get()), (1, 1));
    assert_eq!(hash_hex(asset.content_hash()), expected);
    assert!(Arc::ptr_eq(&asset_for(&map).unwrap(), &asset));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn replacing_an_hdr_between_its_read_and_digest_cannot_land() {
    let path = write_temp_hdr("verified-replaced", 1.0);
    let expected = hash_hex(&content_hash(&std::fs::read(&path).unwrap()));
    let result = load_verified_hdr_with(&path, Some(&expected), read_snapshot, |bytes| {
        std::fs::write(&path, b"deterministically different length").unwrap();
        content_hash(bytes)
    });
    let Err(error) = result else {
        panic!("the stale decode must not be registered");
    };
    assert!(
        error.contains("changed while it was being loaded"),
        "{error}"
    );
    std::fs::remove_file(path).unwrap();
}

/// A `finish` that sends the answer of a request.
fn answer_into(send: &mpsc::Sender<Answer>) -> impl FnOnce(Answer) + Send + 'static {
    let send = send.clone();
    move |result| send.send(result).unwrap()
}

/// One refused thread start is told and does not end HDR maps for the session.
#[test]
fn a_refused_hdr_thread_is_named_and_started_with_the_next_request() {
    static QUEUE: HdrQueue = HdrQueue::new();
    let fault = refuse_next_thread("hdr-decode");
    let ran = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ran);
    let refused = QUEUE.submit(
        MapUse::Choice,
        move || {
            flag.store(true, Ordering::SeqCst);
            Ok(0_u32)
        },
        |_| {},
    );
    let sentence = refused.unwrap_err();
    assert!(
        sentence.starts_with("The HDR map could not be loaded: "),
        "{sentence}"
    );
    assert!(fault.reached());
    assert!(!ran.load(Ordering::SeqCst));
    assert!(QUEUE.lock().requests.is_empty());

    let (send, done) = mpsc::channel();
    assert_eq!(
        QUEUE.submit(MapUse::Choice, || Ok(7), answer_into(&send)),
        Ok(())
    );
    assert_eq!(done.recv().unwrap(), Ok(7));
    assert_eq!(QUEUE.shutdown(DRAIN_WAIT), Ok(()));
}

/// Nobody is refused for lack of room, and nothing is decoded that was clicked past.
#[test]
fn a_newer_request_takes_the_place_of_one_that_waits() {
    static QUEUE: HdrQueue = HdrQueue::new();
    let (started_send, started) = mpsc::channel::<()>();
    let (release, gate) = mpsc::channel::<()>();
    let (send, done) = mpsc::channel::<(u32, Answer)>();
    let ran = Arc::new(Mutex::new(Vec::new()));
    let finish = |number: u32| {
        let send = send.clone();
        move |result: Answer| send.send((number, result)).unwrap()
    };
    // The first request occupies the worker; the others wait behind it.
    assert_eq!(
        QUEUE.submit(
            MapUse::Choice,
            move || {
                started_send.send(()).unwrap();
                gate.recv().unwrap();
                Ok(0)
            },
            finish(0),
        ),
        Ok(())
    );
    started.recv().unwrap();
    let uses = [
        MapUse::Choice,
        MapUse::JobView,
        MapUse::Choice,
        MapUse::Choice,
        MapUse::JobCheck,
        MapUse::Start,
    ];
    for (number, purpose) in (1_u32..).zip(uses) {
        let ran = Arc::clone(&ran);
        let work = move || {
            ran.lock().unwrap().push(number);
            Ok(number)
        };
        assert_eq!(QUEUE.submit(purpose, work, finish(number)), Ok(()));
    }
    let replaced: Vec<(u32, Answer)> = done.try_iter().collect();
    let newer = Err("A newer map was asked for.".to_owned());
    assert_eq!(replaced, [(1, newer.clone()), (3, newer)]);

    release.send(()).unwrap();
    let answers: Vec<(u32, Answer)> = (0..5).map(|_| done.recv().unwrap()).collect();
    assert_eq!(
        answers,
        [(0, Ok(0)), (2, Ok(2)), (4, Ok(4)), (5, Ok(5)), (6, Ok(6))]
    );
    assert_eq!(*ran.lock().unwrap(), [2, 4, 5, 6]);
    assert_eq!(QUEUE.shutdown(DRAIN_WAIT), Ok(()));
}

/// The worker lives on after every kind of failure.
#[test]
fn every_request_is_answered_once() {
    static QUEUE: HdrQueue = HdrQueue::new();
    let (send, done) = mpsc::channel::<Answer>();

    let panics = || -> Answer { panic!("boom") };
    assert_eq!(
        QUEUE.submit(MapUse::Choice, panics, answer_into(&send)),
        Ok(())
    );
    assert_eq!(
        done.recv().unwrap(),
        Err("The HDR decoder stopped unexpectedly.".to_owned())
    );

    let (reached_send, reached) = mpsc::channel::<()>();
    let finish_panics = move |_: Answer| {
        reached_send.send(()).unwrap();
        panic!("boom");
    };
    assert_eq!(
        QUEUE.submit(MapUse::Choice, || Ok(1), finish_panics),
        Ok(())
    );
    reached.recv().unwrap();

    let fails = || -> Answer { Err("no".into()) };
    assert_eq!(
        QUEUE.submit(MapUse::Choice, fails, answer_into(&send)),
        Ok(())
    );
    assert_eq!(done.recv().unwrap(), Err("no".to_owned()));
    assert_eq!(
        QUEUE.submit(MapUse::Choice, || Ok(8), answer_into(&send)),
        Ok(())
    );
    assert_eq!(done.recv().unwrap(), Ok(8));
    assert!(done.try_recv().is_err());
    assert_eq!(QUEUE.shutdown(DRAIN_WAIT), Ok(()));
}

#[test]
fn a_timed_out_hdr_close_keeps_accepted_jobs_and_blocks_restart() {
    static QUEUE: HdrQueue = HdrQueue::new();
    let (publish_decoder, decoder_ready) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let (send, done) = mpsc::channel();
    QUEUE.submit(
        MapUse::Choice,
        move || {
            publish_decoder.send(std::thread::current().id()).unwrap();
            held.recv_timeout(DRAIN_WAIT).unwrap();
            Ok(1)
        },
        answer_into(&send),
    ).unwrap();
    let decoder = decoder_ready.recv_timeout(DRAIN_WAIT).unwrap();
    let registered = QUEUE.lock().drain.worker.as_ref().unwrap().thread().id();
    assert_eq!(registered, decoder, "the owner holds the actual decoder thread");

    QUEUE.submit(MapUse::Start, || Ok(2), answer_into(&send)).unwrap();
    assert_eq!(QUEUE.shutdown(Duration::ZERO), Err(DRAIN_TIMED_OUT));
    assert_eq!(QUEUE.reopen(), Err(DRAIN_TIMED_OUT));
    {
        let waiting = QUEUE.lock();
        assert_eq!(waiting.requests.len(), 1, "timed-out teardown retains the pending job");
        assert_eq!(waiting.drain.worker.as_ref().unwrap().thread().id(), decoder);
    }
    assert_eq!(done.try_recv(), Err(mpsc::TryRecvError::Empty));
    let refused = QUEUE.submit(
        MapUse::JobView,
        || -> Answer { panic!("closed queue ran new work") },
        answer_into(&send),
    );
    assert_eq!(refused, Err(QUEUE_CLOSED.to_owned()));

    release.send(()).unwrap();
    assert_eq!(QUEUE.drain(Admission::Final, DRAIN_WAIT), Ok(()));
    assert_eq!(done.try_iter().collect::<Vec<_>>(), [Ok(1), Ok(2)]);
    assert!(QUEUE.lock().drain.worker.is_none(), "the finished handle was joined and taken");
    assert_eq!(QUEUE.shutdown(Duration::ZERO), Err(DRAIN_TIMED_OUT));
    assert_eq!(QUEUE.reopen(), Err(DRAIN_TIMED_OUT));
}

#[test]
fn a_clean_hdr_close_joins_its_decoder_before_another_launch_can_start_one() {
    static QUEUE: HdrQueue = HdrQueue::new();
    let (publish_decoder, decoder_ready) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let (send, done) = mpsc::channel();
    QUEUE.submit(
        MapUse::Choice,
        move || {
            publish_decoder.send(std::thread::current().id()).unwrap();
            held.recv_timeout(DRAIN_WAIT).unwrap();
            Ok(1)
        },
        answer_into(&send),
    ).unwrap();
    let first_decoder = decoder_ready.recv_timeout(DRAIN_WAIT).unwrap();
    QUEUE.submit(MapUse::Start, || Ok(2), answer_into(&send)).unwrap();
    assert_eq!(QUEUE.reopen(), Err(WORKER_NOT_DRAINED));

    let shutdown = std::thread::spawn(|| QUEUE.shutdown(DRAIN_WAIT));
    let retired = {
        let (waiting, _) = QUEUE.there.wait_timeout_while(QUEUE.lock(), DRAIN_WAIT, |waiting| {
            waiting.drain.admission == Admission::Open
        }).unwrap();
        waiting.drain.admission == Admission::Retired
    };
    let blocked = QUEUE.reopen();
    release.send(()).unwrap();
    assert!(retired);
    assert_eq!(blocked, Err(WORKER_NOT_DRAINED));
    assert_eq!(shutdown.join().unwrap(), Ok(()));
    assert_eq!(done.try_iter().collect::<Vec<_>>(), [Ok(1), Ok(2)]);
    assert!(QUEUE.lock().drain.worker.is_none());

    QUEUE.reopen().unwrap();
    let (entered, next_worker) = mpsc::channel();
    QUEUE.submit(
        MapUse::Choice,
        move || {
            entered.send(std::thread::current().id()).unwrap();
            Ok(3)
        },
        answer_into(&send),
    ).unwrap();
    assert_ne!(next_worker.recv_timeout(DRAIN_WAIT).unwrap(), first_decoder);
    assert_eq!(QUEUE.shutdown(DRAIN_WAIT), Ok(()));
    assert_eq!(done.try_iter().collect::<Vec<_>>(), [Ok(3)]);
}

#[test]
fn shutdown_waits_for_a_replacement_reply_running_on_its_submitter() {
    static QUEUE: HdrQueue = HdrQueue::new();
    let (started, running) = mpsc::channel();
    let (resume, held) = mpsc::channel();
    let (send, done) = mpsc::channel();
    QUEUE.submit(
        MapUse::Start,
        move || {
            started.send(()).unwrap();
            held.recv_timeout(DRAIN_WAIT).unwrap();
            Ok(1)
        },
        answer_into(&send),
    ).unwrap();
    running.recv_timeout(DRAIN_WAIT).unwrap();

    let (reply_began, replying) = mpsc::channel();
    let (reply_end, reply_held) = mpsc::channel();
    QUEUE.submit(
        MapUse::Choice,
        || -> Answer { panic!("the replaced decode ran") },
        move |result| {
            reply_began.send(result).unwrap();
            reply_held.recv_timeout(DRAIN_WAIT).unwrap();
        },
    ).unwrap();
    let replacement = answer_into(&send);
    let submitter = std::thread::spawn(move || QUEUE.submit(MapUse::Choice, || Ok(2), replacement));
    assert_eq!(replying.recv_timeout(DRAIN_WAIT).unwrap(), Err(REPLACED.to_owned()));
    resume.send(()).unwrap();
    assert_eq!(done.recv_timeout(DRAIN_WAIT), Ok(Ok(1)));
    assert_eq!(done.recv_timeout(DRAIN_WAIT), Ok(Ok(2)));
    assert_eq!(QUEUE.shutdown(Duration::ZERO), Err(DRAIN_TIMED_OUT));
    assert_eq!(QUEUE.lock().drain.replacing, 1, "the two decode replies have already arrived");
    reply_end.send(()).unwrap();
    assert_eq!(submitter.join().unwrap(), Ok(()));
    assert_eq!(QUEUE.drain(Admission::Final, DRAIN_WAIT), Ok(()));
    assert_eq!(done.try_recv(), Err(mpsc::TryRecvError::Empty));
}

#[test]
fn closed_without_a_decoder_stays_closed_and_never_starts_one() {
    static QUEUE: HdrQueue = HdrQueue::new();
    assert_eq!(QUEUE.shutdown(Duration::ZERO), Ok(()));
    let fault = refuse_next_thread("hdr-decode");
    let (send, done) = mpsc::channel();
    assert_eq!(QUEUE.submit(MapUse::Choice, || Ok(1), answer_into(&send)), Err(QUEUE_CLOSED.to_owned()));
    assert!(!fault.reached(), "closing an unused queue must not allow a first start");
    assert!(crate::harness_support::take_thread_refusal("hdr-decode"));
    assert_eq!(done.try_recv(), Err(mpsc::TryRecvError::Empty));
    assert!(!QUEUE.lock().runs);
    assert_eq!(QUEUE.shutdown(Duration::ZERO), Ok(()));
    assert_eq!(QUEUE.drain(Admission::Final, Duration::ZERO), Ok(()));
    assert_eq!(QUEUE.reopen(), Err(QUEUE_CLOSED));
}

#[test]
fn shutdown_reports_a_decoder_thread_panic_after_an_actual_join() {
    static QUEUE: HdrQueue = HdrQueue::new();
    {
        // The real request path catches individual decode and reply panics. Inject a
        // terminating thread panic here to check the separate join failure.
        let mut waiting = QUEUE.lock();
        waiting.runs = true;
        waiting.drain.worker = Some(std::thread::spawn(|| panic!("injected decoder thread panic")));
    }
    assert_eq!(QUEUE.shutdown(DRAIN_WAIT), Err(WORKER_PANICKED));
    assert!(QUEUE.lock().drain.worker.is_none());
    assert_eq!(QUEUE.shutdown(Duration::ZERO), Err(WORKER_PANICKED));
    assert_eq!(QUEUE.reopen(), Err(WORKER_PANICKED));
    assert_eq!(QUEUE.drain(Admission::Final, Duration::ZERO), Ok(()));
}

/// Whether a load of `file` holds its turn now.
fn is_loading(file: &Path) -> bool {
    LOADING
        .busy
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(file)
}

/// The second load of a file waits for the first and takes its map; another file does not
/// wait.
#[test]
fn two_loads_of_one_file_at_once_decode_it_once() {
    let path = write_temp_hdr("at-once", 0.25);
    let other = write_temp_hdr("at-once-other", 0.35);
    let canonical = std::fs::canonicalize(&path).unwrap();
    let (reading_send, reading) = mpsc::channel::<()>();
    let (go, gate) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        let first_path = path.clone();
        let first = scope.spawn(move || {
            let read = |path: &Path| {
                reading_send.send(()).unwrap();
                gate.recv().unwrap();
                read_snapshot(path)
            };
            load_verified_hdr_with(&first_path, None, read, content_hash).unwrap()
        });
        reading.recv().unwrap();
        let second = scope.spawn(|| load_hdr_file(&path).unwrap());
        let third = scope.spawn(|| load_hdr_file(&other).map(|_| ()));
        assert_eq!(third.join().unwrap(), Ok(()), "ends while the first is held");
        assert!(is_loading(&canonical));
        go.send(()).unwrap();
        let (map_a, asset_a) = first.join().unwrap();
        let (map_b, asset_b) = second.join().unwrap();
        assert!(Arc::ptr_eq(&map_a, &map_b));
        assert!(Arc::ptr_eq(&asset_a, &asset_b));
    });
    assert!(!is_loading(&canonical));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&other);
}

/// The same map is the same file with the same content.
#[test]
fn a_map_somebody_holds_is_not_decoded_again() {
    let path = write_temp_hdr("shared", 0.2);
    let first_bytes = std::fs::read(&path).unwrap();
    let (map, asset) = load_hdr_file(&path).unwrap();

    let (again, _) = load_hdr_file(&path).unwrap();
    assert!(Arc::ptr_eq(&again, &map));
    let dotted = path
        .parent()
        .unwrap()
        .join(".")
        .join(path.file_name().unwrap());
    let (spelled, _) = load_hdr_file(&dotted).unwrap();
    assert!(Arc::ptr_eq(&spelled, &map));

    let copy = path.with_extension("copy.hdr");
    std::fs::copy(&path, &copy).unwrap();
    let (copied, copied_asset) = load_hdr_file(&copy).unwrap();
    assert!(!Arc::ptr_eq(&copied, &map));
    assert_eq!(copied_asset.path(), copy.as_path());

    // The last byte of the file is a stored value, so this is another map of the same length.
    let mut other_bytes = first_bytes.clone();
    *other_bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&path, &other_bytes).unwrap();
    let (edited, edited_asset) = load_hdr_file(&path).unwrap();
    assert!(!Arc::ptr_eq(&edited, &map));
    assert_ne!(edited_asset.content_hash(), asset.content_hash());

    let old = hash_hex(asset.content_hash());
    let error = load_verified_hdr_file(&path, Some(&old))
        .map(|_| ())
        .unwrap_err();
    assert!(error.contains("changed since the job was added"), "{error}");

    let old_id = map.id();
    drop((map, asset, again, spelled));
    std::fs::write(&path, &first_bytes).unwrap();
    let (fresh, _) = load_hdr_file(&path).unwrap();
    assert_ne!(fresh.id(), old_id);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&copy);
}

/// The turn on a file ends with every way out of a load.
#[test]
fn a_load_that_fails_lets_the_next_one_go_on() {
    let path = write_temp_hdr("turns", 0.45);
    let canonical = std::fs::canonicalize(&path).unwrap();
    let failed = load_verified_hdr_with(&path, None, |_| Err("no".into()), content_hash);
    assert_eq!(failed.map(|_| ()), Err("no".to_owned()));
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        load_verified_hdr_with(&path, None, |_| panic!("boom"), content_hash).map(|_| ())
    }));
    assert!(panicked.is_err());
    assert!(load_hdr_file(&path).is_ok());

    let missing = path.with_extension("gone.hdr");
    for _ in 0..2 {
        assert_eq!(
            load_hdr_file(&missing).map(|_| ()),
            Err(format!("The HDR map {} is missing.", missing.display()))
        );
    }
    assert!(!is_loading(&canonical));
    assert!(!is_loading(&missing));
    let _ = std::fs::remove_file(&path);
}

/// A map built in memory has no asset and is named by a hash no server can resolve.
#[test]
fn a_synthetic_map_has_no_asset() {
    let map = Arc::new(EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]));
    assert!(asset_for(&map).is_none());
    let SceneEnvironment::Hdr(env) = scene_environment(Some(&map)) else {
        panic!("still an HDR scene");
    };
    assert_eq!(env.content_hash, [0; 32]);
}
