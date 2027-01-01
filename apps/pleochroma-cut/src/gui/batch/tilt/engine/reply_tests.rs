//! The viewer refuses a tilt-curve reply that cannot be curves: a non-finite value is
//! never handed on to be stored, whatever the worker sent.

use super::sweep::{exchange_tilt_curves, tilt_curves_request};
use crate::gui::batch::{
    remote_peer::Shortfall,
    remote_phases::{raised, watched},
    test_zoning::zoned_diamond,
};
use pleochroma::{
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::materials::GemMaterial,
};
use pleochroma_net::messages::{
    AxisTiltCurves, ErrorMsg, TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS,
    TiltCurvesResponse, TiltCurvesResult, error_codes, write_single_reply,
};
use pleochroma_vault::model::tilt_curves::TiltPerformanceCurves;
use std::{
    io::{self, Cursor, Read, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

/// A stream whose read side is a scripted reply and whose write side keeps what was sent.
struct Scripted {
    reply: Cursor<Vec<u8>>,
    sent: Vec<u8>,
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reply.read(buf)
    }
}

impl Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.sent.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn tilt_curves_require_a_watcher_before_connecting() {
    use super::{outcome::FetchEnd, sweep::fetch_tilt_curves_remote};
    use crate::{
        harness_support::{refuse_next_thread, take_thread_refusal},
        settings::WorkerSettings,
    };
    use std::sync::atomic::Ordering;

    let worker = WorkerSettings::default();
    let planes = StandardGemCuts::standard_round_brilliant();
    let stone = StoneGeometry::planes_only(&planes);
    let material = GemMaterial::diamond();
    let cancel = AtomicBool::new(false);
    let fetch = || fetch_tilt_curves_remote(&worker, stone, &[], &material, &cancel);

    let fault = refuse_next_thread("remote-watch");
    let Err(FetchEnd::Short(Shortfall::Unreachable(why))) = fetch() else {
        panic!("the unwatched request must fail before connecting");
    };
    assert_eq!(
        why,
        "The request could not be watched: the worker thread could not be created (refused by the UI harness)."
    );
    assert!(fault.reached());

    let fault = refuse_next_thread("remote-watch");
    cancel.store(true, Ordering::Relaxed);
    assert!(matches!(fetch(), Err(FetchEnd::Cancelled)));
    assert!(!fault.reached());
    assert!(take_thread_refusal("remote-watch"));
}

/// A well-formed result: four axes of finite curves.
fn valid_result() -> TiltCurvesResult {
    TiltCurvesResult {
        request_id: 1,
        axes: std::array::from_fn::<_, TILT_CURVE_AXIS_COUNT, _>(|_| {
            AxisTiltCurves::from_arrays(
                [50.0; TILT_CURVE_POINTS_PER_AXIS],
                [40.0; TILT_CURVE_POINTS_PER_AXIS],
                [10.0; TILT_CURVE_POINTS_PER_AXIS],
            )
        }),
    }
}

/// What `exchange_tilt_curves` hands on for a request in `material` when the worker answers
/// with `response` (`None`: it says nothing and the stream ends).
fn answered(
    response: Option<&TiltCurvesResponse>,
    material: &GemMaterial,
) -> Result<TiltPerformanceCurves, Shortfall> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let request = tilt_curves_request(StoneGeometry::planes_only(&planes), &[], material);
    let mut reply = Vec::new();
    if let Some(response) = response {
        write_single_reply(&mut reply, response).expect("the reply is written");
    }
    let mut stream = Scripted {
        reply: Cursor::new(reply),
        sent: Vec::new(),
    };
    let curves = exchange_tilt_curves(&mut stream, &request, true);
    assert!(!stream.sent.is_empty(), "the request was sent");
    curves
}

/// [`answered`] with curves, for a diamond.
fn curves_for(result: TiltCurvesResult) -> Result<TiltPerformanceCurves, Shortfall> {
    answered(
        Some(&TiltCurvesResponse::Curves(Box::new(result))),
        &GemMaterial::diamond(),
    )
}

#[test]
fn an_error_reply_keeps_its_code() {
    let reply = |code: u32, material: &GemMaterial| {
        let error = ErrorMsg {
            code,
            message: "m".into(),
            request_id: Some(1),
        };
        answered(Some(&TiltCurvesResponse::Error(error)), material)
    };
    let diamond = GemMaterial::diamond();
    assert_eq!(
        reply(error_codes::NO_RENDER_CAPACITY, &diamond),
        Err(Shortfall::Busy(
            "the coordinator has no idle worker just now, so try again later (m)".into()
        ))
    );
    let refused = reply(error_codes::VALIDATION_FAILED, &diamond);
    assert!(matches!(refused, Err(Shortfall::Refused(_))), "{refused:?}");
    let unfit = reply(error_codes::UNSUPPORTED_REQUEST, &diamond);
    assert!(matches!(unfit, Err(Shortfall::Unfit(_))), "{unfit:?}");
    let zoned = reply(error_codes::UNSUPPORTED_REQUEST, &zoned_diamond());
    assert!(matches!(zoned, Err(Shortfall::Refused(_))), "{zoned:?}");
    let lost = reply(error_codes::ALL_WORKERS_LOST, &diamond);
    assert!(matches!(lost, Err(Shortfall::Lost(_))), "{lost:?}");
}

/// A stream on which nothing can be sent.
struct Broken;

impl Read for Broken {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl Write for Broken {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_reply_that_is_no_answer_is_a_lost_request() {
    let diamond = GemMaterial::diamond();
    let why = |result: Result<TiltPerformanceCurves, Shortfall>| match result {
        Err(Shortfall::Lost(why)) => why,
        other => panic!("not a lost request: {other:?}"),
    };

    let silent = why(answered(None, &diamond));
    assert!(silent.starts_with("no usable reply: "), "{silent}");
    let cancelled = TiltCurvesResponse::Cancelled { request_id: 1 };
    assert_eq!(
        why(answered(Some(&cancelled), &diamond)),
        "the coordinator cancelled the request"
    );
    let mut other = valid_result();
    other.request_id = 2;
    assert_eq!(
        why(curves_for(other)),
        "the coordinator answered request 2, not 1"
    );
    let mut poisoned = valid_result();
    poisoned.axes[0].brilliance_pct[0] = f32::NAN;
    let mut short = valid_result();
    short.axes[1].windowing_pct.pop();
    for unusable in [poisoned, short] {
        let reason = why(curves_for(unusable));
        assert!(
            reason.starts_with("the coordinator's curves are not usable: "),
            "{reason}"
        );
    }

    let planes = StandardGemCuts::standard_round_brilliant();
    let request = tilt_curves_request(StoneGeometry::planes_only(&planes), &[], &diamond);
    let unsent = why(exchange_tilt_curves(&mut Broken, &request, true));
    assert!(unsent.starts_with("could not send the request: "), "{unsent}");
    assert!(curves_for(valid_result()).is_ok());
}

/// The batch's request names the figure model of this build, so a worker of another model
/// refuses it.
#[test]
fn the_tilt_batch_request_names_the_figure_model() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let request = tilt_curves_request(
        StoneGeometry::planes_only(&planes),
        &[],
        &GemMaterial::diamond(),
    );
    assert_eq!(
        request.model_version,
        pleochroma::color::metrics::FIGURE_MODEL_VERSION
    );
}

/// A reply with a non-finite point is refused, not stored as received. Removing
/// the `validate()` call of `curves_from_response` makes the poisoned replies come back as curves,
/// because the length conversion that follows does not look at the values.
#[test]
fn a_tilt_reply_with_a_non_finite_point_is_refused_and_a_finite_one_is_taken() {
    let taken = curves_for(valid_result()).expect("a well-formed reply is taken");
    assert!(
        taken.axes[0]
            .brilliance_pct
            .iter()
            .all(|value| (*value - 50.0).abs() < f32::EPSILON)
    );
    for poison in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut result = valid_result();
        result.axes[2].extinction_pct[17] = poison;
        assert!(
            matches!(curves_for(result), Err(Shortfall::Lost(_))),
            "a {poison} point must refuse the reply"
        );
    }
}

/// A loopback pair: the client end and the server end (kept open and silent) of one connection.
fn loopback() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let client = TcpStream::connect(listener.local_addr().expect("its address"))
        .expect("the listener accepts");
    let (server, _) = listener.accept().expect("the accepted end");
    (client, server)
}

/// The reply wait of the tilt fetch: the socket under the request's watcher, then the read.
fn read_reply(
    client: &mut TcpStream,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<TiltCurvesResponse, pleochroma_net::client::ClientError> {
    watched(&raised(cancel), deadline, |phases| {
        phases.adopt(client);
        pleochroma_net::client::recv_tilt_curves_response(client)
    })
    .expect("the watcher starts")
}

/// Whether `error` is the read timeout of the stream rather than a shut-down socket.
fn is_read_timeout(error: &pleochroma_net::client::ClientError) -> bool {
    matches!(
        error,
        pleochroma_net::client::ClientError::Net(pleochroma_net::messages::NetError::Framing(
            pleochroma_net::framing::FramingError::Io(io_error)
        )) if pleochroma_net::framing::is_read_timeout(io_error)
    )
}

/// The deadline is absolute. A deadline that has passed ends the wait on a
/// silent worker through the watcher alone: the client has no read timeout and no cancel is raised,
/// so only the deadline can end the read (a per-read timeout never ends it).
#[test]
fn an_absolute_deadline_ends_a_tilt_wait_the_worker_never_answers() {
    let (mut client, _server) = loopback();
    let cancel = AtomicBool::new(false);
    let error = read_reply(&mut client, &cancel, Instant::now())
        .expect_err("the deadline shuts the socket down");
    assert!(
        !is_read_timeout(&error),
        "the read ended on the deadline: {error}"
    );
}

/// A raised Cancel interrupts a reply that never comes (a tilt request
/// cannot be cancelled on the wire, so the watcher hangs the connection up). The deadline is far
/// away and the client has no read timeout, so only the flag can end the read.
#[test]
fn a_cancel_interrupts_a_tilt_wait_the_worker_never_answers() {
    let (mut client, _server) = loopback();
    let cancel = AtomicBool::new(true);
    let far = Instant::now() + Duration::from_secs(3600);
    let error =
        read_reply(&mut client, &cancel, far).expect_err("the cancel shuts the socket down");
    assert!(
        !is_read_timeout(&error),
        "the read ended on the cancel: {error}"
    );
}

/// A well-shaped reply that answers another request is never taken as
/// this design's curves.
#[test]
fn a_tilt_reply_to_another_request_is_refused() {
    let mut other = valid_result();
    other.request_id += 1;
    assert!(matches!(curves_for(other), Err(Shortfall::Lost(_))));
}
