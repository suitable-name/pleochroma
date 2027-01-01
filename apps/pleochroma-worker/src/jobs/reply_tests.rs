//! The answers of a job request on the wire: the whole-answer deadline of a result picture,
//! and the `NEED_ASSET` answer for a map the cache cannot give back.

use super::{
    tests::{accepted, float_map, put_asset, respond, service, submit},
    *,
};
use pleochroma_net::{messages::content_hash, scene::SceneEnvironment};
use std::{cell::Cell, io::Cursor, sync::atomic::AtomicBool};

/// A clock that moves only when the test moves it.
struct FakeClock {
    base: Instant,
    elapsed: Cell<Duration>,
}

impl FakeClock {
    fn new() -> Self {
        Self {
            base: Instant::now(),
            elapsed: Cell::new(Duration::ZERO),
        }
    }

    fn advance(&self, by: Duration) {
        self.elapsed.set(self.elapsed.get() + by);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.base + self.elapsed.get()
    }
}

/// A peer that takes one byte per `interval` of fake time and honours the write timeout armed
/// on it like a socket does: a timeout shorter than the interval ends the write.
struct Trickle<'a> {
    clock: &'a FakeClock,
    interval: Duration,
    input: Cursor<Vec<u8>>,
    write_timeout: Option<Duration>,
    taken: usize,
}

impl Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.clock.advance(self.interval);
        self.input.read(&mut buf[..1])
    }
}

impl Write for Trickle<'_> {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        if self
            .write_timeout
            .is_some_and(|bound| bound < self.interval)
        {
            self.clock.advance(self.write_timeout.unwrap_or_default());
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        self.clock.advance(self.interval);
        self.taken += 1;
        Ok(1)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for Trickle<'_> {
    fn set_read_timeout(&mut self, _timeout: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for Trickle<'_> {
    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.write_timeout = timeout;
        Ok(())
    }
}

#[test]
fn a_refused_job_upload_stops_at_the_absolute_discard_deadline_before_replying() {
    let clock = FakeClock::new();
    let mut input = Vec::new();
    pleochroma_net::framing::write_frame(&mut input, &[1, 2, 3]).unwrap();
    let mut peer = Trickle {
        clock: &clock,
        interval: Duration::from_secs(20),
        input: Cursor::new(input),
        write_timeout: None,
        taken: 0,
    };
    let request = JobRequest::PutAsset(pleochroma_net::messages::AssetHeader {
        content_hash: [0; 32],
        len: 3,
    });
    let error = serve_job_on(
        &mut peer,
        request,
        None,
        None,
        &ConnectionTimeouts::default(),
        &clock,
    )
    .expect_err("the upload stopped before the reply");
    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(peer.input.position(), 3);
    assert_eq!(peer.taken, 0);
    assert_eq!(clock.elapsed.get(), Duration::from_secs(60));
}

/// A finished job of `alice` whose picture is `png_len` bytes, and its id.
fn finished_job(service: &JobService, png_len: usize) -> pleochroma_net::messages::JobId {
    let info = accepted(respond(
        service,
        "alice",
        submit(1, SceneEnvironment::Studio),
    ));
    let claim = service
        .store()
        .claim_next(&AtomicBool::new(false), Duration::from_millis(10))
        .expect("the queued job is claimed");
    assert_eq!(claim.id, info.job_id);
    service
        .store()
        .finish_done(&claim.id, &vec![7_u8; png_len], String::new(), unix_now())
        .expect("the picture is stored");
    info.job_id
}

/// A peer that takes one byte per second and a result picture of 4 KiB: no single write is
/// slow (each is inside the standing bound), but the whole answer is. The write ends `TimedOut`
/// at the one deadline of the answer, after as many bytes as the deadline allows, and the
/// connection's standing bound is put back. Fails if the answer is written under a bound that
/// restarts with every write (`write_within` replaced by a plain `set_write_timeout`).
#[test]
fn a_result_written_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_answer() {
    let (service, _dir) = service("reply-trickle");
    let job_id = finished_job(&service, 4096);
    let clock = FakeClock::new();
    let started = clock.now();
    let bound = Duration::from_secs(10);
    let mut peer = Trickle {
        clock: &clock,
        interval: Duration::from_secs(1),
        input: Cursor::new(Vec::new()),
        write_timeout: None,
        taken: 0,
    };
    let error = serve_job_on(
        &mut peer,
        JobRequest::Fetch { job_id },
        Some(&service),
        Some("alice"),
        &ConnectionTimeouts::all(bound),
        &clock,
    )
    .expect_err("the deadline of the answer ends the write");
    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 10, "one byte per second until the deadline");
    assert_eq!(
        peer.write_timeout,
        Some(bound),
        "the standing bound is back"
    );
}

/// The deadline of a result picture grows with its size at the slowest accepted rate, so a
/// healthy slow link can still take a large picture: the budget is the standing bound plus the
/// picture's length over `PAYLOAD_MIN_RATE`.
#[test]
fn the_deadline_of_an_answer_grows_with_its_payload() {
    let timeouts = ConnectionTimeouts::default();
    assert_eq!(timeouts.reply_budget(0), timeouts.standing_write);
    let rate = usize::try_from(assets::PAYLOAD_MIN_RATE).expect("a rate that fits");
    assert_eq!(
        timeouts.reply_budget(10 * rate),
        timeouts.standing_write + Duration::from_secs(10)
    );
}

/// The index lists a map and the file is torn: the cache drops it on the read, so the client is
/// asked for the map again (`NEED_ASSET`), not told the asset failed. Fails if the `Ok(false)`
/// arm of `submit_job` answers `ASSET_FAILED`.
#[test]
fn a_map_the_index_lists_but_the_cache_cannot_give_back_is_asked_for_again() {
    let (service, _dir) = service("need-asset-torn");
    let (asset, environment) = float_map(5.0);
    put_asset(&service, "alice", &asset);
    let hash = content_hash(&asset);
    let cache = service.assets.as_deref().expect("the service has a cache");
    assert!(cache.contains(&hash), "the index lists the map");
    std::fs::write(cache.path_for(&hash), b"torn").unwrap();
    assert_eq!(
        respond(&service, "alice", submit(7, environment)),
        JobResponse::NeedAsset { content_hash: hash }
    );
    assert!(!cache.contains(&hash), "the torn file was dropped");
    assert_eq!(service.store().list("alice"), [], "nothing was stored");
}

/// The file is simply gone while the index lists it: the same answer.
#[test]
fn a_map_whose_file_is_gone_is_asked_for_again() {
    let (service, _dir) = service("need-asset-gone");
    let (asset, environment) = float_map(6.0);
    put_asset(&service, "alice", &asset);
    let hash = content_hash(&asset);
    let cache = service.assets.as_deref().expect("the service has a cache");
    std::fs::remove_file(cache.path_for(&hash)).unwrap();
    assert!(cache.contains(&hash), "the index still lists the map");
    assert_eq!(
        respond(&service, "alice", submit(8, environment)),
        JobResponse::NeedAsset { content_hash: hash }
    );
}
