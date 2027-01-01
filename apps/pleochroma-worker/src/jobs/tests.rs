//! End-to-end tests of the durable job protocol on the server side: real store, real asset
//! cache, real executor on the CPU, requests and replies through the wire codecs.

use super::*;
use crate::{
    assets::AssetCache,
    serve::ConnectionTimeouts,
    test_support::{TempDir, scene_in},
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::{
    framing,
    messages::{
        AssetHeader, JobId, JobInfo, JobPhase, WireColorSpace, content_hash, derive_job_id,
        envmap_asset::{encode_envmap_asset, envmap_asset_hash},
        read_job_response, read_job_result_checked,
    },
    scene::{HdrEnvironment, SceneEnvironment},
};
use std::{io::Cursor, time::Instant};

/// Scripted input, captured output.
#[derive(Default)]
struct Duplex {
    input: Cursor<Vec<u8>>,
    out: Vec<u8>,
    read_timeouts: Vec<Option<Duration>>,
    write_timeouts: Vec<Option<Duration>>,
}

impl Read for Duplex {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Duplex {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.out.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for Duplex {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.read_timeouts.push(timeout);
        Ok(())
    }
}

impl TimeoutWrite for Duplex {
    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.write_timeouts.push(timeout);
        Ok(())
    }
}

pub(super) fn submit(token: u8, environment: SceneEnvironment) -> JobRequest {
    JobRequest::Submit(Box::new(JobSubmit {
        client_token: [token; 16],
        label: format!("Job {token}"),
        scene: scene_in(environment, 16, 16),
        samples: 2,
        color_space: WireColorSpace::Srgb,
    }))
}

/// A service over a store and an asset cache in a folder of its own; the folder goes with the
/// returned guard.
pub(super) fn service(name: &str) -> (Arc<JobService>, TempDir) {
    let dir = TempDir::new(name);
    let store = JobStore::open(&dir.join("jobs"), Limits::default(), unix_now()).unwrap();
    let cache = AssetCache::open(&dir.join("assets"), 1 << 26).unwrap();
    (Arc::new(JobService::new(store, Some(Arc::new(cache)))), dir)
}

/// Serves `request` (with `payload` as the frame that follows it, if any) and returns what was
/// written back, plus whether the whole input was consumed.
fn call(
    service: Option<&JobService>,
    owner: Option<&str>,
    request: JobRequest,
    payload: Option<&[u8]>,
) -> (Vec<u8>, bool) {
    let (stream, consumed) = call_stream(service, owner, request, payload);
    (stream.out, consumed)
}

/// [`call`] that hands back the whole stream, with the timeouts that were set on it.
fn call_stream(
    service: Option<&JobService>,
    owner: Option<&str>,
    request: JobRequest,
    payload: Option<&[u8]>,
) -> (Duplex, bool) {
    let mut wire = Vec::new();
    if let Some(bytes) = payload {
        framing::write_frame(&mut wire, bytes).unwrap();
    }
    let mut stream = Duplex {
        input: Cursor::new(wire),
        ..Duplex::default()
    };
    serve_job(
        &mut stream,
        request,
        service,
        owner,
        &ConnectionTimeouts::default(),
    )
    .unwrap();
    let consumed = stream.input.position() == stream.input.get_ref().len() as u64;
    (stream, consumed)
}

pub(super) fn respond(service: &JobService, owner: &str, request: JobRequest) -> JobResponse {
    let (out, _) = call(Some(service), Some(owner), request, None);
    read_job_response(&mut Cursor::new(out)).unwrap()
}

pub(super) fn accepted(response: JobResponse) -> JobInfo {
    match response {
        JobResponse::Accepted(info) => *info,
        other => panic!("expected Accepted, got {other:?}"),
    }
}

fn error_code(response: &JobResponse) -> u32 {
    match response {
        JobResponse::Error(error) => error.code,
        other => panic!("expected an error, got {other:?}"),
    }
}

fn wait_finished(service: &JobService, owner: &str, id: &JobId) -> JobInfo {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let info = service.store().status(owner, id).unwrap();
        if info.phase.is_terminal() {
            return info;
        }
        assert!(
            Instant::now() < deadline,
            "the job did not finish: {info:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn lane() -> RenderLane {
    RenderLane {
        prefer_gpu: false,
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 2,
    }
}

fn start_executor(service: &Arc<JobService>) -> JoinHandle<()> {
    service.spawn_executor(lane()).unwrap()
}

/// A float HDR map of 8 x 4 texels that no other test uses, its asset bytes and the scene
/// environment that names it.
pub(super) fn float_map(tag: f32) -> (Vec<u8>, SceneEnvironment) {
    let texels: Vec<[f32; 3]> = (0..32_u32)
        .map(|i| [(i as f32).mul_add(0.5, tag), 0.5, 2.0 / (1.0 + i as f32)])
        .collect();
    let asset = encode_envmap_asset(8, 4, &texels).unwrap();
    let environment = SceneEnvironment::Hdr(HdrEnvironment {
        content_hash: envmap_asset_hash(8, 4, &texels).unwrap(),
        width: 8,
        height: 4,
    });
    (asset, environment)
}

/// Uploads `asset` through the protocol and expects it to be stored.
pub(super) fn put_asset(service: &JobService, owner: &str, asset: &[u8]) {
    let header = AssetHeader {
        content_hash: content_hash(asset),
        len: u32::try_from(asset.len()).unwrap(),
    };
    let (out, consumed) = call(
        Some(service),
        Some(owner),
        JobRequest::PutAsset(header),
        Some(asset),
    );
    assert!(consumed);
    assert_eq!(
        read_job_response(&mut Cursor::new(out)).unwrap(),
        JobResponse::AssetStored {
            content_hash: header.content_hash
        }
    );
}

#[test]
fn a_job_is_submitted_rendered_fetched_and_deleted() {
    let (service, _dir) = service("lifecycle");
    let first = accepted(respond(
        &service,
        "alice",
        submit(1, SceneEnvironment::Studio),
    ));
    assert_eq!(first.phase, JobPhase::Queued);
    assert_eq!(first.job_id, derive_job_id("alice", &[1; 16]));
    // Without an executor nothing runs: the picture is not ready, and asking says so.
    let (out, _) = call(
        Some(&service),
        Some("alice"),
        JobRequest::Fetch {
            job_id: first.job_id,
        },
        None,
    );
    assert_eq!(
        error_code(&read_job_response(&mut Cursor::new(out)).unwrap()),
        error_codes::JOB_STATE
    );
    // Submitting the same token again is the same job.
    let again = accepted(respond(
        &service,
        "alice",
        submit(1, SceneEnvironment::Studio),
    ));
    assert_eq!(again.job_id, first.job_id);

    let executor = start_executor(&service);
    let finished = wait_finished(&service, "alice", &first.job_id);
    assert_eq!(finished.phase, JobPhase::Done, "{finished:?}");
    assert_eq!((finished.samples_done, finished.samples_total), (2, 2));

    // The picture comes back as a Result followed by exactly its PNG.
    let (out, consumed) = call(
        Some(&service),
        Some("alice"),
        JobRequest::Fetch {
            job_id: first.job_id,
        },
        None,
    );
    assert!(consumed);
    let mut cursor = Cursor::new(out);
    let JobResponse::Result(info) = read_job_response(&mut cursor).unwrap() else {
        panic!("expected a Result");
    };
    let png = read_job_result_checked(&mut cursor, &info).unwrap();
    let decoded = image::load_from_memory(&png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (16, 16));
    assert_eq!(cursor.position(), cursor.get_ref().len() as u64);

    // Status, list and delete.
    let JobResponse::Info(status) = respond(
        &service,
        "alice",
        JobRequest::Status {
            job_id: first.job_id,
        },
    ) else {
        panic!("expected Info");
    };
    assert_eq!(*status, finished);
    let JobResponse::List(jobs) = respond(&service, "alice", JobRequest::List) else {
        panic!("expected a List");
    };
    assert_eq!(jobs, vec![finished]);
    assert_eq!(
        respond(
            &service,
            "alice",
            JobRequest::Delete {
                job_id: first.job_id
            }
        ),
        JobResponse::Deleted {
            job_id: first.job_id
        }
    );
    assert_eq!(
        error_code(&respond(
            &service,
            "alice",
            JobRequest::Status {
                job_id: first.job_id
            }
        )),
        error_codes::JOB_UNKNOWN
    );

    service.stop();
    executor.join().unwrap();
}

#[test]
fn one_owner_cannot_reach_another_owners_job_over_the_protocol() {
    let (service, _dir) = service("owners");
    let mine = accepted(respond(
        &service,
        "alice",
        submit(1, SceneEnvironment::Studio),
    ));
    for request in [
        JobRequest::Status {
            job_id: mine.job_id,
        },
        JobRequest::Fetch {
            job_id: mine.job_id,
        },
        JobRequest::Cancel {
            job_id: mine.job_id,
        },
        JobRequest::Delete {
            job_id: mine.job_id,
        },
    ] {
        assert_eq!(
            error_code(&respond(&service, "bob", request)),
            error_codes::JOB_UNKNOWN
        );
    }
    let JobResponse::List(none) = respond(&service, "bob", JobRequest::List) else {
        panic!("expected a List");
    };
    assert_eq!(none, []);
    // Alice still has her job, and cancelling it works for her alone.
    let JobResponse::Info(cancelled) = respond(
        &service,
        "alice",
        JobRequest::Cancel {
            job_id: mine.job_id,
        },
    ) else {
        panic!("expected Info");
    };
    assert_eq!(cancelled.phase, JobPhase::Cancelled);
}

#[test]
fn an_hdr_job_asks_for_its_float_map_and_renders_with_it() {
    let (service, _dir) = service("hdr");
    let (asset, environment) = float_map(1.0);

    // The server does not have the map: it says which one it needs and stores nothing.
    let needed = respond(&service, "alice", submit(9, environment));
    assert_eq!(
        needed,
        JobResponse::NeedAsset {
            content_hash: content_hash(&asset)
        }
    );
    assert_eq!(service.store().list("alice"), []);

    // The upload is verified, stored and acknowledged; the same submission is then accepted.
    put_asset(&service, "alice", &asset);
    let info = accepted(respond(&service, "alice", submit(9, environment)));

    let executor = start_executor(&service);
    let finished = wait_finished(&service, "alice", &info.job_id);
    assert_eq!(finished.phase, JobPhase::Done, "{finished:?}");
    service.stop();
    executor.join().unwrap();
}

/// A waiting job owns its map. The asset cache dropping its copy (eviction by other
/// uploads) leaves the job's own copy, which a restart of the store still finds.
#[test]
fn a_waiting_hdr_job_keeps_its_map_when_the_cache_drops_it() {
    let (service, dir) = service("hdr-owned");
    let (asset, environment) = float_map(2.0);
    put_asset(&service, "alice", &asset);
    let info = accepted(respond(&service, "alice", submit(3, environment)));

    let cache = service.assets.as_deref().expect("the service has a cache");
    std::fs::remove_file(cache.path_for(&content_hash(&asset))).unwrap();
    assert_eq!(
        service.store().load_asset(&info.job_id),
        Some(asset.clone()),
        "the job's own copy is still there"
    );

    // The same after a restart: the waiting job comes back with its map.
    let reopened = JobStore::open(&dir.join("jobs"), Limits::default(), unix_now()).unwrap();
    assert_eq!(reopened.load_asset(&info.job_id), Some(asset));
}

/// The store failing to take its copy because the map left the cache between the check
/// and the copy asks the client for the map again; any other failure stays a failure.
#[test]
fn a_map_that_left_the_cache_during_a_submission_is_asked_for_again() {
    let dir = TempDir::new("hdr-left-cache");
    let cache = AssetCache::open(dir.path(), 1 << 20).unwrap();
    let held = content_hash(b"held");
    cache.put(&held, b"held").unwrap();
    let gone = content_hash(b"gone");
    let io = JobError::Io("could not keep the HDR map with the job".to_owned());
    assert!(map_left_the_cache(&io, &gone, &cache));
    assert!(!map_left_the_cache(&io, &held, &cache), "it is still there");
    assert!(!map_left_the_cache(
        &JobError::Limit("full".to_owned()),
        &gone,
        &cache
    ));
}

/// Shutting the service down with an idle executor ends it at once, never after the
/// executor's 30 s housekeeping wait.
#[test]
fn shutting_down_an_idle_executor_returns_in_time() {
    let (service, _dir) = service("shutdown-idle");
    service.start_executor(lane()).unwrap();
    assert!(service.shutdown(Instant::now() + Duration::from_secs(60)));
}

#[test]
fn a_tampered_asset_upload_is_refused_and_not_kept() {
    let (service, _dir) = service("tamper");
    let asset = encode_envmap_asset(1, 1, &[[1.0, 1.0, 1.0]]).unwrap();
    let lying = AssetHeader {
        content_hash: [0x11; 32],
        len: u32::try_from(asset.len()).unwrap(),
    };
    let (out, consumed) = call(
        Some(&service),
        Some("alice"),
        JobRequest::PutAsset(lying),
        Some(&asset),
    );
    assert!(
        consumed,
        "the payload frame is consumed so the stream stays in sync"
    );
    assert_eq!(
        error_code(&read_job_response(&mut Cursor::new(out)).unwrap()),
        error_codes::ASSET_FAILED
    );
    assert!(
        service
            .assets
            .as_deref()
            .is_some_and(|cache| !cache.contains(&[0x11; 32]))
    );

    // A float asset whose header lies about its size is refused before it is stored.
    let mut broken = asset;
    broken[12..16].copy_from_slice(&5_u32.to_le_bytes());
    let header = AssetHeader {
        content_hash: content_hash(&broken),
        len: u32::try_from(broken.len()).unwrap(),
    };
    let (out, _) = call(
        Some(&service),
        Some("alice"),
        JobRequest::PutAsset(header),
        Some(&broken),
    );
    assert_eq!(
        error_code(&read_job_response(&mut Cursor::new(out)).unwrap()),
        error_codes::ASSET_FAILED
    );
    assert!(
        service
            .assets
            .as_deref()
            .is_some_and(|cache| !cache.contains(&header.content_hash))
    );
}

#[test]
fn a_server_without_jobs_refuses_everything_and_stays_in_sync() {
    let asset = b"IXENVMAP".to_vec();
    let header = AssetHeader {
        content_hash: content_hash(&asset),
        len: u32::try_from(asset.len()).unwrap(),
    };
    // A server with no job service (no own render lane) refuses, and consumes the upload.
    let (out, consumed) = call(
        None,
        Some("alice"),
        JobRequest::PutAsset(header),
        Some(&asset),
    );
    assert!(consumed);
    assert_eq!(
        error_code(&read_job_response(&mut Cursor::new(out)).unwrap()),
        error_codes::UNSUPPORTED_REQUEST
    );
    // A connection with no viewer identity is refused even by a server that has jobs.
    let (real, _dir) = service("refuse");
    let (out, _) = call(Some(&real), None, JobRequest::List, None);
    assert_eq!(
        error_code(&read_job_response(&mut Cursor::new(out)).unwrap()),
        error_codes::UNSUPPORTED_REQUEST
    );
}

#[test]
fn invalid_submissions_are_validation_errors_and_store_nothing() {
    let (service, _dir) = service("invalid");
    let mut request = submit(1, SceneEnvironment::Studio);
    if let JobRequest::Submit(submit) = &mut request {
        submit.samples = 0;
    }
    assert_eq!(
        error_code(&respond(&service, "alice", request)),
        error_codes::VALIDATION_FAILED
    );
    let mut bad_scene = submit(2, SceneEnvironment::Studio);
    if let JobRequest::Submit(submit) = &mut bad_scene {
        submit.scene.planes[0].normal = [0.0, 0.0, 0.0];
    }
    assert_eq!(
        error_code(&respond(&service, "alice", bad_scene)),
        error_codes::VALIDATION_FAILED
    );
    assert_eq!(service.store().list("alice"), []);
}

#[test]
fn the_per_owner_limit_is_reported_as_job_limit() {
    let dir = TempDir::new("limit");
    let store = JobStore::open(
        dir.path(),
        Limits {
            max_active_per_owner: 1,
            ..Limits::default()
        },
        unix_now(),
    )
    .unwrap();
    let service = JobService::new(store, None);
    accepted(respond(
        &service,
        "alice",
        submit(1, SceneEnvironment::Studio),
    ));
    assert_eq!(
        error_code(&respond(
            &service,
            "alice",
            submit(2, SceneEnvironment::Studio)
        )),
        error_codes::JOB_LIMIT
    );
}

#[test]
fn an_in_flight_job_request_is_refused_and_its_payload_is_consumed() {
    use crate::serve::{LibraryMode, answer_in_flight};
    use pleochroma_net::messages::ClientMessage;

    let timeouts = crate::serve::ConnectionTimeouts::default();
    let replies = timeouts.replies(timeouts.standing_write);
    let asset = vec![7_u8; 100];
    let header = AssetHeader {
        content_hash: content_hash(&asset),
        len: 100,
    };
    let mut wire = Vec::new();
    framing::write_frame(&mut wire, &asset).unwrap();
    let mut duplex = Duplex {
        input: Cursor::new(wire),
        ..Duplex::default()
    };
    answer_in_flight(
        &mut duplex,
        ClientMessage::Job(Box::new(JobRequest::PutAsset(header))),
        LibraryMode::Refuse,
        &replies,
    )
    .unwrap();
    assert_eq!(
        duplex.input.position(),
        duplex.input.get_ref().len() as u64,
        "the payload frame is consumed"
    );
    let response = read_job_response(&mut Cursor::new(duplex.out)).unwrap();
    assert_eq!(error_code(&response), error_codes::REQUEST_IN_FLIGHT);
    // A request that carries no payload is refused too, never dropped.
    let mut duplex = Duplex::default();
    answer_in_flight(
        &mut duplex,
        ClientMessage::Job(Box::new(JobRequest::List)),
        LibraryMode::Refuse,
        &replies,
    )
    .unwrap();
    let response = read_job_response(&mut Cursor::new(duplex.out)).unwrap();
    assert_eq!(error_code(&response), error_codes::REQUEST_IN_FLIGHT);
}

#[test]
fn the_job_folder_and_retention_come_from_the_environment_then_the_settings_then_the_default() {
    let anchor = Path::new("data").join("library.sqlite");
    let env_dir = Some(std::ffi::OsString::from("env-jobs"));
    let stored_dir = Some(PathBuf::from("settings-jobs"));
    let hours = |text: &str| Some(text.to_owned());
    let (dir, limits) = location_from(
        (env_dir, hours("2")),
        (stored_dir.clone(), Some(5)),
        &anchor,
    );
    assert_eq!(
        (dir.as_path(), limits.retention_secs),
        (Path::new("env-jobs"), 2 * 3600)
    );
    let (dir, limits) = location_from((None, None), (stored_dir, Some(5)), &anchor);
    assert_eq!(
        (dir.as_path(), limits.retention_secs),
        (Path::new("settings-jobs"), 5 * 3600)
    );
    let (dir, limits) = location_from((None, None), (None, None), &anchor);
    assert_eq!(dir, Path::new("data").join(DEFAULT_DIR_NAME));
    assert_eq!(limits.retention_secs, Limits::default().retention_secs);
    // A value that is not a positive whole number is ignored (the warning is pinned in
    // `assets::location_tests`): the setting below it applies.
    for bad in ["0", "-3", "soon", ""] {
        let (_, limits) = location_from((None, hours(bad)), (None, Some(5)), &anchor);
        assert_eq!(limits.retention_secs, 5 * 3600, "{bad:?}");
    }
}

/// A set retention value that does not parse is named in a warning. Fails
/// when the job location ignores it without a line.
#[test]
fn a_retention_value_that_does_not_parse_is_logged() {
    let anchor = Path::new("data").join("library.sqlite");
    let (_, log) = assets::location_tests::log_of(|| {
        location_from((None, Some("soon".to_owned())), (None, None), &anchor)
    });
    assert!(
        log.contains(JOB_RETENTION_HOURS_ENV) && log.contains("soon"),
        "{log:?}"
    );
}

#[test]
fn a_job_store_io_failure_answers_job_store_failed() {
    let response = job_error_response(JobError::Io("disk gone".to_owned()));
    assert_eq!(error_code(&response), error_codes::JOB_STORE_FAILED);
}

/// The answer is written under a deadline of at most the standing bound (every write is armed
/// with the time left) and the connection's standing bound is put back afterwards.
#[test]
fn the_answer_write_is_bounded_and_the_standing_bound_is_put_back() {
    let standing = crate::serve::STANDING_WRITE_TIMEOUT;
    let (service, _dir) = service("write-bound");
    let (stream, _) = call_stream(Some(&service), Some("alice"), JobRequest::List, None);
    assert!(
        stream
            .write_timeouts
            .iter()
            .rev()
            .skip(1)
            .all(|armed| armed.is_some_and(|left| left <= standing)),
        "{:?}",
        stream.write_timeouts
    );
    assert!(stream.write_timeouts.len() >= 2, "armed, then put back");
    assert_eq!(stream.write_timeouts.last(), Some(&Some(standing)));
}

#[test]
fn a_job_request_lets_go_of_the_idle_decoded_maps() {
    let (service, _dir) = service("idle-maps");
    let before = assets::IDLE_PASSES.load(std::sync::atomic::Ordering::Relaxed);
    respond(&service, "alice", JobRequest::List);
    assert!(assets::IDLE_PASSES.load(std::sync::atomic::Ordering::Relaxed) > before);
}

#[test]
fn an_uploaded_asset_is_read_under_one_deadline_for_the_whole_payload() {
    let (service, _dir) = service("payload-deadline");
    let asset = encode_envmap_asset(1, 1, &[[1.0, 1.0, 1.0]]).unwrap();
    let header = AssetHeader {
        content_hash: content_hash(&asset),
        len: u32::try_from(asset.len()).unwrap(),
    };
    let (stream, _) = call_stream(
        Some(&service),
        Some("alice"),
        JobRequest::PutAsset(header),
        Some(&asset),
    );
    let budget = assets::payload_budget(u64::from(header.len));
    assert!(
        stream
            .read_timeouts
            .iter()
            .any(|timeout| timeout.is_some_and(|left| left <= budget)),
        "{:?}",
        stream.read_timeouts
    );
    assert_eq!(
        stream.read_timeouts.last(),
        Some(&Some(framing::IDLE_READ_TIMEOUT)),
        "the connection's idle bound is put back"
    );
}

#[test]
fn a_submission_over_the_limit_is_refused_before_its_map_is_asked_for() {
    let dir = TempDir::new("limit-before-map");
    let store = JobStore::open(
        &dir.join("jobs"),
        Limits {
            max_active_per_owner: 1,
            ..Limits::default()
        },
        unix_now(),
    )
    .unwrap();
    let cache = AssetCache::open(&dir.join("assets"), 1 << 20).unwrap();
    let service = JobService::new(store, Some(Arc::new(cache)));
    accepted(respond(
        &service,
        "alice",
        submit(1, SceneEnvironment::Studio),
    ));
    let (_, environment) = float_map(3.0);
    assert_eq!(
        error_code(&respond(&service, "alice", submit(2, environment))),
        error_codes::JOB_LIMIT,
        "no upload is asked for a job the store would refuse"
    );
}

#[test]
fn a_map_nowhere_in_the_cache_is_asked_for_not_called_a_failure() {
    let dir = TempDir::new("asset-missing");
    let cache = AssetCache::open(dir.path(), 1 << 20).unwrap();
    let (_, SceneEnvironment::Hdr(environment)) = float_map(4.0) else {
        panic!("a float map names an HDR environment");
    };
    assert_eq!(check_asset(&cache, &environment), Ok(false));
}

#[test]
fn the_job_directory_and_retention_come_from_the_environment_defaults() {
    // Only the defaults are asserted: the environment of a parallel test run is not ours.
    if std::env::var_os(JOB_DIR_ENV).is_none() {
        let (dir, _) = configured_location(Path::new("/srv/data/library.sqlite"));
        assert_eq!(dir, Path::new("/srv/data").join(DEFAULT_DIR_NAME));
    }
    if std::env::var_os(JOB_RETENTION_HOURS_ENV).is_none() {
        let (_, limits) = configured_location(Path::new("library.sqlite"));
        assert_eq!(limits.retention_secs, 7 * 24 * 3600);
    }
}
