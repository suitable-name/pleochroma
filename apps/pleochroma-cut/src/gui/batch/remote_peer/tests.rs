use super::*;
use pleochroma_net::handshake::Incompatible;

const SECOND: Duration = Duration::from_secs(1);
const PAUSE: Duration = Duration::from_secs(15);

fn go(peer: &RemotePeer, now: Instant) -> Attempt<'_> {
    match peer.next_turn(now) {
        Turn::Go(attempt) => attempt,
        Turn::Wait(delay) => panic!("told to wait {delay:?}"),
        Turn::Over => panic!("the remote was given up"),
    }
}

fn wait_of(peer: &RemotePeer, now: Instant) -> Duration {
    match peer.next_turn(now) {
        Turn::Wait(delay) => delay,
        Turn::Go(_) => panic!("told to go"),
        Turn::Over => panic!("the remote was given up"),
    }
}

fn busy() -> Shortfall {
    Shortfall::Busy("x".into())
}

fn lost() -> Shortfall {
    Shortfall::Lost("cut off".into())
}

#[test]
fn the_designs_in_flight_follow_the_busy_answers() {
    let start = Instant::now();
    let peer = RemotePeer::new(false);
    let (first, second, third, fourth) = (
        go(&peer, start),
        go(&peer, start),
        go(&peer, start),
        go(&peer, start),
    );
    for (id, attempt) in (1..).zip([first, second, third]) {
        assert_eq!(
            attempt.fell_short(id, &busy(), start),
            Disposal {
                back: Back::SharedPool,
                notice: None
            }
        );
    }
    assert_eq!(wait_of(&peer, start), PAUSE);
    fourth.answered();
    let _fifth = go(&peer, start);
    assert_eq!(wait_of(&peer, start), PAUSE);
    let sixth = go(&peer, start + PAUSE);
    assert_eq!(wait_of(&peer, start + PAUSE), PAUSE);
    assert_eq!(
        sixth.fell_short(6, &busy(), start + PAUSE).back,
        Back::SharedPool
    );
    assert_eq!(wait_of(&peer, start + PAUSE), PAUSE);
    drop(go(&peer, start + 2 * PAUSE));
}

#[test]
fn one_lost_connection_is_one_failure_and_one_design_probes() {
    let t = Instant::now();
    let peer = RemotePeer::new(true);
    let attempts: Vec<_> = (0..10).map(|_| go(&peer, t)).collect();
    for (id, attempt) in (1..).zip(attempts) {
        assert_eq!(attempt.fell_short(id, &lost(), t).back, Back::LocalLanes);
    }
    assert_eq!(peer.consecutive_failures(), 1);
    assert_eq!(wait_of(&peer, t), SECOND);

    let probe = go(&peer, t + SECOND);
    assert_eq!(wait_of(&peer, t + SECOND), Duration::from_millis(500));
    drop(probe);

    let mut now = t + SECOND;
    let mut waits = Vec::new();
    let mut notices = Vec::new();
    for id in 11..=14 {
        let attempt = go(&peer, now);
        notices.push(attempt.fell_short(id, &lost(), now).notice);
        let delay = wait_of(&peer, now);
        waits.push(delay);
        now += delay;
    }
    assert_eq!(waits, [2, 4, 8, 120].map(Duration::from_secs));
    assert_eq!(
        notices,
        [
            None,
            None,
            None,
            Some(Notice::SittingOut("cut off".into()))
        ]
    );
    let sixth = go(&peer, now);
    assert_eq!(sixth.fell_short(15, &lost(), now).notice, None);
}

#[test]
fn every_error_code_has_its_place() {
    let reply = |code: u32| ErrorMsg {
        code,
        message: "m".to_string(),
        request_id: Some(5),
    };
    let taken = "the coordinator takes no further request just now, so try again later (m)";
    for zoned in [true, false] {
        let say = |code: u32| of_error_reply(&reply(code), zoned);
        assert_eq!(
            say(error_codes::NO_RENDER_CAPACITY),
            Shortfall::Busy(
                "the coordinator has no idle worker just now, so try again later (m)".into()
            )
        );
        for code in [
            error_codes::REQUEST_IN_FLIGHT,
            error_codes::CONNECTION_LIMIT_REACHED,
        ] {
            assert_eq!(say(code), Shortfall::Busy(taken.into()));
        }
        assert_eq!(
            say(error_codes::VALIDATION_FAILED),
            Shortfall::Refused("the coordinator found the request invalid (code 2): m".into())
        );
        assert_eq!(
            say(error_codes::TRACE_PANIC),
            Shortfall::Refused("the coordinator refused the request (code 3): m".into())
        );
        for code in [
            error_codes::ALL_WORKERS_LOST,
            error_codes::BUILD_MISMATCH,
            error_codes::PRODUCER_STALLED,
            9_999,
        ] {
            assert!(matches!(say(code), Shortfall::Lost(_)), "code {code}");
        }
    }
    let unsupported = reply(error_codes::UNSUPPORTED_REQUEST);
    assert!(matches!(
        of_error_reply(&unsupported, true),
        Shortfall::Refused(_)
    ));
    assert_eq!(
        of_error_reply(&unsupported, false),
        Shortfall::Unfit("the coordinator refused the request (code 5): m".into())
    );
}

#[test]
fn every_dial_error_and_a_missing_capacity_have_their_place() {
    let refusal = |code: u32| {
        RemoteError::Client(ClientError::Refused(ErrorMsg {
            code,
            message: "m".to_string(),
            request_id: Some(5),
        }))
    };
    let other_build = RemoteError::Client(ClientError::Incompatible(
        Incompatible::ProtocolVersionMismatch {
            local: 49,
            remote: 48,
        },
    ));
    let dialed = [
        (other_build, "unfit"),
        (refusal(error_codes::BUILD_MISMATCH), "unfit"),
        (refusal(error_codes::ROLE_REFUSED), "unfit"),
        (refusal(error_codes::CONNECTION_LIMIT_REACHED), "busy"),
        (refusal(error_codes::VALIDATION_FAILED), "unreachable"),
        (
            RemoteError::Client(ClientError::MalformedHandshakeReply),
            "unreachable",
        ),
    ];
    for (error, expected) in dialed {
        let short = of_dial_error(&error);
        let kind = match &short {
            Shortfall::Unfit(_) => "unfit",
            Shortfall::Busy(_) => "busy",
            Shortfall::Unreachable(_) => "unreachable",
            _ => "another",
        };
        assert_eq!(kind, expected, "{error}");
        assert!(short.why().starts_with("could not connect: "), "{short:?}");
    }
    let refused = RemoteError::Io(std::io::Error::new(
        std::io::ErrorKind::ConnectionRefused,
        "refused",
    ));
    assert_eq!(
        of_dial_error(&refused),
        Shortfall::Unreachable("could not connect: connection error: refused".into())
    );

    assert_eq!(
        Shortfall::no_capacity(),
        Shortfall::Unreachable("it has no computer that can render right now".into())
    );
    for short in [
        Shortfall::Busy("w".into()),
        Shortfall::Refused("w".into()),
        Shortfall::Unreachable("w".into()),
        Shortfall::Lost("w".into()),
        Shortfall::Unfit("w".into()),
    ] {
        assert_eq!(short.why(), "w");
    }
}

/// `NO_RENDER_CAPACITY` and `VALIDATION_FAILED` are two wire values with two sentences: a busy
/// coordinator is asked again later, an invalid request is not.
#[test]
fn a_busy_coordinator_and_an_invalid_request_have_different_codes_and_sentences() {
    assert_ne!(
        error_codes::NO_RENDER_CAPACITY,
        error_codes::VALIDATION_FAILED
    );
    let say = |code: u32| {
        of_error_reply(
            &ErrorMsg {
                code,
                message: "m".to_string(),
                request_id: Some(1),
            },
            false,
        )
        .why()
        .to_owned()
    };
    let busy = say(error_codes::NO_RENDER_CAPACITY);
    let invalid = say(error_codes::VALIDATION_FAILED);
    assert!(busy.contains("try again later"), "{busy}");
    assert!(invalid.contains("invalid"), "{invalid}");
    assert_ne!(busy, invalid);
}

#[test]
fn the_pause_is_told_with_its_reason_and_no_file_name() {
    assert_eq!(
        Notice::SittingOut("could not connect: refused".into()).sentence("traces the RI ranges"),
        "The remote coordinator failed 5 times in a row (could not connect: refused). This \
         computer traces the RI ranges alone for 2 minutes, then the coordinator is tried again."
    );
    assert_eq!(
        Notice::GivenUp("another build.".into()).sentence("renders the previews"),
        "The remote coordinator cannot be used for this batch (another build). This computer \
         renders the previews alone."
    );
    assert_eq!(Back::SharedPool.place(), "back in the queue");
    assert_eq!(
        Back::LocalLanes.place(),
        "handed to the lanes of this computer"
    );
    assert_eq!(Back::Failed.place(), "counted as failed");
}
