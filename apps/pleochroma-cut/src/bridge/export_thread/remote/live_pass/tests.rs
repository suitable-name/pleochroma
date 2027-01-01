use super::{super::reply_watch::CANCEL_WAIT_TIMEOUT, *};
use crate::bridge::{
    export_thread::{remote::scene_state_from_snapshot, scene_snapshot::SceneSnapshot},
    render_thread::RenderContext,
};
use pleochroma::optics::{
    absorption::AbsorptionTensor,
    zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
};
use pleochroma_net::messages::{
    ErrorMsg, Progress, encode_live_sums, error_codes, read_message, write_stream_event,
};
use std::{io::Cursor, sync::Mutex};

/// A scripted worker: `input` is what it replies, `output` collects what the client wrote.
struct Scripted {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
    /// After this many bytes one `read` gives `WouldBlock`.
    pause_every: Option<usize>,
    since_pause: usize,
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(every) = self.pause_every else {
            return self.input.read(buf);
        };
        if self.since_pause >= every {
            self.since_pause = 0;
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        let room = (every - self.since_pause).min(buf.len());
        let read = self.input.read(&mut buf[..room])?;
        self.since_pause += read;
        Ok(read)
    }
}

impl Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.output.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl LiveStream for Scripted {
    fn set_read_poll(&mut self, _timeout: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

fn scripted(events: &[(StreamEvent, Option<Vec<u8>>)]) -> LivePassClient<Scripted> {
    let mut input = Vec::new();
    for (event, payload) in events {
        write_stream_event(&mut input, event, payload.as_deref()).unwrap();
    }
    LivePassClient::with_stream(
        Scripted {
            input: Cursor::new(input),
            output: Vec::new(),
            pause_every: None,
            since_pause: 0,
        },
        true,
    )
}

fn scene() -> SceneState {
    let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the default material resolves");
    scene_state_from_snapshot(&snapshot, 24, 16, snapshot.yaw, snapshot.pitch)
}

fn pixels(count: u16) -> Vec<(Vec3, Vec3)> {
    (0..count)
        .map(|i| {
            let f = f32::from(i);
            (Vec3::new(f, f + 1.0, f + 2.0), Vec3::new(f * 0.5, 0.0, 1.0))
        })
        .collect()
}

fn pass_event(
    request_id: u32,
    first_sample: u32,
    samples: u32,
    count: u16,
) -> (StreamEvent, Option<Vec<u8>>) {
    let payload = encode_live_sums(&pixels(count));
    (
        StreamEvent::LivePass(LivePassHeader {
            request_id,
            first_sample,
            samples,
            live_pixels: u32::from(count),
            payload_len: u32::try_from(payload.len()).unwrap(),
            lost: pleochroma_net::messages::LostLight::NONE,
        }),
        Some(payload),
    )
}

fn live() -> LiveTiles {
    // Two 8 x 8 tiles of the 24 x 16 frame.
    LiveTiles::from_indices(24, 16, 8, vec![1, 4])
}

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

fn written_requests(client: &LivePassClient<Scripted>) -> Vec<ClientMessage> {
    let mut cursor = Cursor::new(client.stream.output.clone());
    let mut messages = Vec::new();
    while let Ok(message) = read_message::<_, ClientMessage>(&mut cursor) {
        messages.push(message);
    }
    messages
}

#[test]
fn a_pass_sends_its_request_and_returns_the_replys_pixels_after_a_heartbeat() {
    let mut client = scripted(&[
        (
            StreamEvent::Progress(Progress {
                request_id: 1,
                samples_done: 0,
                rows_done: 0,
            }),
            None,
        ),
        pass_event(1, 33, 8, 128),
    ]);
    let got = client
        .trace(&scene(), (33, 8), &live(), &never())
        .expect("the scripted worker answers");
    assert_eq!(got.len(), 128);
    assert_eq!(got, pixels(128));

    let sent = written_requests(&client);
    let [ClientMessage::LivePassRequest(request)] = sent.as_slice() else {
        panic!("exactly one request, got {sent:?}");
    };
    assert_eq!(request.request_id, 1);
    assert_eq!((request.first_sample, request.samples), (33, 8));
    assert_eq!(request.live, LiveTileSet::from_live(&live()));
    assert_eq!(request.scene, scene());
}

/// Fails when a reply's losses are not handed on once, or a count the pass cannot have
/// is accepted.
#[test]
fn a_replys_lost_light_is_taken_once_and_an_impossible_count_refused() {
    use pleochroma_net::messages::LostLight;
    let lossy = |request_id, solves, pixels| {
        let (event, payload) = pass_event(request_id, 0, 8, 128);
        let StreamEvent::LivePass(header) = event else {
            unreachable!("pass_event makes LIVE_PASS");
        };
        let lost = LostLight { solves, pixels };
        (
            StreamEvent::LivePass(LivePassHeader { lost, ..header }),
            payload,
        )
    };
    let mut client = scripted(&[lossy(1, 6, 2), lossy(2, 200, 129)]);
    client
        .trace(&scene(), (0, 8), &live(), &never())
        .expect("the scripted worker answers");
    let lost = client.take_lost();
    assert_eq!((lost.pixel_count(), lost.solve_count()), (2, 6));
    assert!(client.take_lost().is_clean(), "taken once");
    assert!(matches!(
        client.trace(&scene(), (0, 8), &live(), &never()),
        Err(LivePassFailure::Broken(why)) if why.contains("129")
    ));
    assert!(client.take_lost().is_clean());
}

/// The reply arrives 100 bytes at a time, with a timeout behind each piece.
#[test]
fn a_live_pass_reads_its_reply_in_pieces() {
    let mut client = scripted(&[pass_event(1, 0, 8, 128)]);
    client.stream.pause_every = Some(100);
    let got = client
        .trace(&scene(), (0, 8), &live(), &never())
        .expect("the half-read reply is kept");
    assert_eq!(got, pixels(128));

    let mut oversize = scripted(&[pass_event(1, 0, 8, 129)]);
    oversize.stream.pause_every = Some(100);
    let failure = oversize
        .trace(&scene(), (0, 8), &live(), &never())
        .unwrap_err();
    assert!(
        matches!(&failure, LivePassFailure::Broken(why)
            if why.contains("3096") && why.contains("3072")),
        "{failure:?}"
    );
}

/// A reply header with a byte after its message is not taken for one.
#[test]
fn an_undecodable_reply_breaks_the_connection_and_says_so() {
    let mut client = scripted(&[]);
    let header = StreamEvent::Progress(Progress {
        request_id: 1,
        samples_done: 0,
        rows_done: 0,
    });
    let mut wire = Vec::new();
    write_stream_event(&mut wire, &header, None).unwrap();
    // One byte more, counted by the length prefix.
    wire.push(0);
    let len = u32::try_from(wire.len() - 4).unwrap();
    wire[..4].copy_from_slice(&len.to_le_bytes());
    client.stream.input = Cursor::new(wire);
    let failure = client
        .trace(&scene(), (0, 8), &live(), &never())
        .unwrap_err();
    assert!(
        matches!(&failure, LivePassFailure::Broken(why) if why.contains("undecodable")),
        "{failure:?}"
    );
}

#[test]
fn requests_on_one_connection_have_distinct_ids() {
    let mut client = scripted(&[pass_event(1, 0, 8, 128), pass_event(2, 8, 8, 128)]);
    client.trace(&scene(), (0, 8), &live(), &never()).unwrap();
    client.trace(&scene(), (8, 8), &live(), &never()).unwrap();
    let ids: Vec<u32> = written_requests(&client)
        .iter()
        .map(|m| match m {
            ClientMessage::LivePassRequest(r) => r.request_id,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(ids, [1, 2]);
}

fn zoned_scene() -> SceneState {
    let mut scene = scene();
    let zoning = || ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![]));
    let mut zones = ZonedAbsorption::new(zoning());
    zones.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: glam::DVec3::X,
            offset: 0.0,
        },
        absorption: zoning(),
    });
    scene.material = scene.material.with_zoning(zones);
    scene
}

#[test]
fn the_zones_of_a_zoned_stone_go_ahead_of_its_request() {
    let mut client = scripted(&[pass_event(1, 0, 8, 128)]);
    client
        .trace(&zoned_scene(), (0, 8), &live(), &never())
        .unwrap();
    let sent = written_requests(&client);
    assert!(
        matches!(sent.as_slice(), [
            ClientMessage::ZoningPayload(payload),
            ClientMessage::LivePassRequest(request),
        ] if payload.request_id == 1 && request.request_id == 1),
        "{sent:?}"
    );
}

#[test]
fn a_zoned_stone_is_not_sent_to_a_worker_without_the_capability() {
    let mut client = scripted(&[]);
    client.takes_zoning = false;
    let failure = client
        .trace(&zoned_scene(), (0, 8), &live(), &never())
        .unwrap_err();
    assert!(
        matches!(failure, LivePassFailure::Refused { code, .. } if code == error_codes::UNSUPPORTED_REQUEST),
        "{failure:?}"
    );
    assert!(client.stream.output.is_empty(), "nothing was written");
}

#[test]
fn a_refusal_a_cancel_and_a_closed_connection_are_told_apart() {
    let refused = (
        StreamEvent::Error(ErrorMsg {
            code: error_codes::VALIDATION_FAILED,
            message: "no".to_owned(),
            request_id: Some(1),
        }),
        None,
    );
    let failure = scripted(&[refused])
        .trace(&scene(), (0, 8), &live(), &never())
        .unwrap_err();
    assert_eq!(
        failure,
        LivePassFailure::Refused {
            code: error_codes::VALIDATION_FAILED,
            message: "no".to_owned()
        }
    );

    let cancelled = (
        StreamEvent::Done(pleochroma_net::messages::Done {
            request_id: 1,
            cancelled: true,
            stats: pleochroma_net::messages::Stats {
                samples_done: 0,
                requested_cadence_ms: 0,
                effective_cadence_ms: 0,
                reclaimed_samples: 0,
            },
        }),
        None,
    );
    assert_eq!(
        scripted(std::slice::from_ref(&cancelled))
            .trace(&scene(), (0, 8), &live(), &AtomicBool::new(true))
            .unwrap_err(),
        LivePassFailure::Cancelled
    );
    assert!(matches!(
        scripted(&[cancelled])
            .trace(&scene(), (0, 8), &live(), &never())
            .unwrap_err(),
        LivePassFailure::Broken(why) if why.contains("without a local request")
    ));

    let failure = scripted(&[])
        .trace(&scene(), (0, 8), &live(), &never())
        .unwrap_err();
    assert!(
        matches!(&failure, LivePassFailure::Broken(why) if why.contains("closed")),
        "{failure:?}"
    );
}

#[test]
fn a_chatty_worker_cannot_extend_the_cancellation_window() {
    let heartbeat = || {
        (
            StreamEvent::Progress(Progress {
                request_id: 1,
                samples_done: 0,
                rows_done: 0,
            }),
            None,
        )
    };
    let mut events: Vec<_> = (0..256).map(|_| heartbeat()).collect();
    events.push(pass_event(1, 0, 8, 128));
    let mut client = scripted(&events);
    let start = Instant::now();
    let mut elapsed = Duration::ZERO;
    assert_eq!(
        client
            .await_reply_with_clock(1, &AtomicBool::new(true), || {
                let at = start + elapsed;
                elapsed += Duration::from_millis(50);
                at
            })
            .unwrap_err(),
        LivePassFailure::Cancelled
    );
    assert!(elapsed <= CANCEL_WAIT_TIMEOUT + Duration::from_millis(150));
    assert!(matches!(
        written_requests(&client).as_slice(),
        [ClientMessage::Cancel(_)]
    ));
}

/// A connection on which nothing ever arrives.
struct Quiet;

impl Read for Quiet {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::ErrorKind::WouldBlock.into())
    }
}

impl Write for Quiet {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl LiveStream for Quiet {
    fn set_read_poll(&mut self, _timeout: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_silent_live_pass_ends_exactly_at_its_limit() {
    let start = Instant::now();
    let mut calls = 0_u64;
    let failure = LivePassClient::with_stream(Quiet, true)
        .await_reply_with_clock(1, &never(), || {
            let at = start + Duration::from_secs(calls);
            calls += 1;
            at
        })
        .unwrap_err();
    assert!(
        matches!(&failure, LivePassFailure::Broken(why) if why.contains("30s")),
        "{failure:?}"
    );
}

#[test]
fn an_unexpected_successful_done_is_a_worker_failure() {
    let done = StreamEvent::Done(pleochroma_net::messages::Done {
        request_id: 1,
        cancelled: false,
        stats: pleochroma_net::messages::Stats {
            samples_done: 8,
            requested_cadence_ms: 0,
            effective_cadence_ms: 0,
            reclaimed_samples: 0,
        },
    });
    let result = scripted(&[(done, None)]).trace(&scene(), (0, 8), &live(), &never());
    assert!(
        matches!(result, Err(LivePassFailure::Broken(why)) if why.contains("without a result"))
    );
}

#[test]
fn a_reply_that_does_not_fit_the_request_breaks_the_connection() {
    // Right id, wrong pixel count.
    let failure = scripted(&[pass_event(1, 0, 8, 64)])
        .trace(&scene(), (0, 8), &live(), &never())
        .unwrap_err();
    assert!(matches!(failure, LivePassFailure::Broken(_)), "{failure:?}");
    // Another pass's samples.
    let failure = scripted(&[pass_event(1, 8, 8, 128)])
        .trace(&scene(), (0, 8), &live(), &never())
        .unwrap_err();
    assert!(matches!(failure, LivePassFailure::Broken(_)), "{failure:?}");
    // A late reply of an earlier request is ignored; the real one still lands.
    let got = scripted(&[pass_event(77, 0, 8, 128), pass_event(1, 0, 8, 128)])
        .trace(&scene(), (0, 8), &live(), &never())
        .unwrap();
    assert_eq!(got.len(), 128);
}

#[test]
fn a_raised_cancel_goes_out_as_a_cancel_before_the_reply_is_read() {
    let cancelled = AtomicBool::new(true);
    let mut client = scripted(&[(
        StreamEvent::Done(pleochroma_net::messages::Done {
            request_id: 1,
            cancelled: true,
            stats: pleochroma_net::messages::Stats {
                samples_done: 0,
                requested_cadence_ms: 0,
                effective_cadence_ms: 0,
                reclaimed_samples: 0,
            },
        }),
        None,
    )]);
    assert_eq!(
        client
            .trace(&scene(), (0, 8), &live(), &cancelled)
            .unwrap_err(),
        LivePassFailure::Cancelled
    );
    let sent = written_requests(&client);
    assert!(
        matches!(sent.last(), Some(ClientMessage::Cancel(c)) if c.request_id == 1),
        "{sent:?}"
    );
}

#[test]
fn a_big_share_is_split_into_runs_of_whole_tiles_in_order() {
    let all = LiveTiles::all(40, 24, 8); // 5 x 3 tiles of 64 pixels
    let runs = split_by_pixels(&all, 200);
    let lens: Vec<usize> = runs.iter().map(|r| r.indices().len()).collect();
    assert_eq!(lens, [3, 3, 3, 3, 3], "three 64-pixel tiles fit under 200");
    let joined: Vec<u32> = runs.iter().flat_map(|r| r.indices().to_vec()).collect();
    assert_eq!(joined, all.indices());
    // A limit below one tile still puts one tile in each run.
    assert_eq!(split_by_pixels(&all, 10).len(), 15);
    // Everything fits one run under the real limit.
    assert_eq!(split_by_pixels(&all, MAX_LIVE_PASS_PIXELS).len(), 1);
    assert_eq!(
        split_by_pixels(&LiveTiles::from_indices(8, 8, 8, vec![]), 100),
        [] as [LiveTiles; 0]
    );
}

#[test]
fn a_client_that_asks_for_a_path_cache_flags_every_request_id_and_reads_the_replies_by_it() {
    use pleochroma_net::messages::PATH_CACHE_FLAG;
    let (first, second) = (1 | PATH_CACHE_FLAG, 2 | PATH_CACHE_FLAG);
    let mut client = scripted(&[pass_event(first, 0, 8, 128), pass_event(second, 8, 8, 128)])
        .with_path_cache(true);
    client.trace(&scene(), (0, 8), &live(), &never()).unwrap();
    client.trace(&scene(), (8, 8), &live(), &never()).unwrap();
    let sent = written_requests(&client);
    let flags: Vec<(u32, bool)> = sent
        .iter()
        .map(|m| match m {
            ClientMessage::LivePassRequest(r) => (r.request_id, r.path_cache()),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(flags, [(first, true), (second, true)]);

    // Without the ask the requests are the plain ones: ids 1 and 2, no flag.
    let mut plain = scripted(&[pass_event(1, 0, 8, 128)]).with_path_cache(false);
    plain.trace(&scene(), (0, 8), &live(), &never()).unwrap();
    let plain_ids: Vec<(u32, bool)> = written_requests(&plain)
        .iter()
        .map(|m| match m {
            ClientMessage::LivePassRequest(r) => (r.request_id, r.path_cache()),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(plain_ids, [(1, false)]);
}

#[test]
fn a_flagged_zoned_request_keys_its_zones_by_the_flagged_id() {
    use pleochroma_net::messages::PATH_CACHE_FLAG;
    let id = 1 | PATH_CACHE_FLAG;
    let mut client = scripted(&[pass_event(id, 0, 8, 128)]).with_path_cache(true);
    client
        .trace(&zoned_scene(), (0, 8), &live(), &never())
        .unwrap();
    let sent = written_requests(&client);
    assert!(
        matches!(sent.as_slice(), [
            ClientMessage::ZoningPayload(payload),
            ClientMessage::LivePassRequest(request),
        ] if payload.request_id == id && request.request_id == id),
        "{sent:?}"
    );
}
