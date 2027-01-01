use super::*;

/// Which error means "this scene" and which means "this coordinator".
#[test]
fn every_connection_error_has_its_cause() {
    use std::io;
    let cases = [
        (
            RemoteError::HdrUnsupported,
            FailureCause::Refused(RemoteRefusal::HdrEnvironment),
        ),
        (
            RemoteError::Asset("x".into()),
            FailureCause::Refused(RemoteRefusal::HdrNotTransferable),
        ),
        (
            RemoteError::ZoningUnsupported,
            FailureCause::Refused(RemoteRefusal::NoZoningSupport),
        ),
        (
            RemoteError::Client(ClientError::PeerLacksZoning),
            FailureCause::Refused(RemoteRefusal::NoZoningSupport),
        ),
        (
            RemoteError::PictureTooLarge {
                width: 7680,
                height: 4320,
            },
            FailureCause::Refused(RemoteRefusal::PictureTooLarge),
        ),
        (
            RemoteError::NoRenderCapacity,
            FailureCause::Down(Down::NoCapacity),
        ),
        (
            RemoteError::UnverifiedCoverage("x"),
            FailureCause::Down(Down::Request),
        ),
        (
            RemoteError::RequestRefused("x".into()),
            FailureCause::Down(Down::Request),
        ),
        (
            RemoteError::BackendChanged,
            FailureCause::Down(Down::Request),
        ),
        (
            RemoteError::Tls(TlsError::NoPrivateKey { path: "x".into() }),
            FailureCause::Down(Down::NoAnswer),
        ),
        (
            RemoteError::Io(io::Error::other("x")),
            FailureCause::Down(Down::NoAnswer),
        ),
        (
            RemoteError::Client(ClientError::MalformedHandshakeReply),
            FailureCause::Down(Down::NoAnswer),
        ),
        (
            RemoteError::InvalidServerName("x".into()),
            FailureCause::Down(Down::NoAnswer),
        ),
        (
            RemoteError::WorkerSilent(Duration::from_secs(8)),
            FailureCause::Down(Down::NoAnswer),
        ),
        (
            RemoteError::CancelUnacknowledged(Duration::from_secs(10)),
            FailureCause::Down(Down::NoAnswer),
        ),
    ];
    for (error, cause) in cases {
        assert_eq!(error.cause(), cause, "{error:?}");
        let update = RemoteUpdate::failed(7, &error);
        assert!(
            matches!(
                &update,
                RemoteUpdate::Failed { request_id: 7, cause: got, message }
                    if *got == cause && *message == error.to_string()
            ),
            "{update:?}"
        );
    }
}

#[test]
fn an_unserved_queue_gives_its_commands_until_it_is_closed() {
    let (connection, queue) = RemoteConnectionHandle::unserved(WorkerSettings::default());
    RemoteRenderHandle(HandleKind::Connection {
        request_id: 3,
        commands: Arc::clone(&connection.commands),
    })
    .cancel();
    assert!(matches!(queue.take().as_slice(), [SentCommand::Cancel(3)]));
    assert!(queue.take().is_empty(), "a command is given once");
    assert!(queue.is_open());
    drop(connection);
    assert!(!queue.is_open(), "a dropped handle closes the queue");
    assert!(queue.take().is_empty());

    let (_connection, ended) = RemoteConnectionHandle::unserved(WorkerSettings::default());
    ended.close();
    assert!(!ended.is_open(), "a thread that ends closes the queue");
}

#[test]
fn host_from_address_strips_the_trailing_port() {
    assert_eq!(host_from_address("worker.local:9443"), "worker.local");
    assert_eq!(host_from_address("192.168.1.50:9443"), "192.168.1.50");
}

#[test]
fn host_from_address_strips_ipv6_brackets() {
    assert_eq!(host_from_address("[::1]:9443"), "::1");
}

#[test]
fn host_from_address_falls_back_to_the_whole_string_without_a_colon() {
    assert_eq!(host_from_address("worker.local"), "worker.local");
    assert_eq!(host_from_address(""), "");
}

/// A coordinator of another protocol version reaches the desktop app's connect entry
/// (`connect_and_handshake` and everything built on it) as `RemoteError::Client`, and the
/// words the person reads name both versions. The handshake itself is the shared one of
/// `pleochroma-net` (its table test refuses every other version); this is the desktop
/// app's side of the refusal.
#[test]
fn a_protocol_mismatch_reaches_the_person_naming_both_versions() {
    use pleochroma_net::{handshake::Incompatible, messages::PROTOCOL_VERSION};
    let remote = PROTOCOL_VERSION - 1;
    let error = RemoteError::from(ClientError::Incompatible(
        Incompatible::ProtocolVersionMismatch {
            local: PROTOCOL_VERSION,
            remote,
        },
    ));
    assert!(matches!(
        error,
        RemoteError::Client(ClientError::Incompatible(_))
    ));
    let text = error.to_string();
    assert!(text.contains(&format!("v{PROTOCOL_VERSION}")), "{text}");
    assert!(text.contains(&format!("v{remote}")), "{text}");
}

#[test]
fn each_connection_error_is_a_sentence_about_the_coordinator() {
    use pleochroma_net::messages::ErrorMsg;
    let refused = ClientError::Refused(ErrorMsg {
        code: 3,
        message: "all places are taken".into(),
        request_id: None,
    });
    let cases = [
        (
            RemoteError::InvalidServerName("bad host".into()),
            "not a valid coordinator address: \"bad host\"",
        ),
        (
            RemoteError::NoRenderCapacity,
            "this coordinator has no computer that can render right now",
        ),
        (
            RemoteError::PictureTooLarge {
                width: 7680,
                height: 4320,
            },
            "the coordinator does not take a picture of 7680 x 4320 pixels",
        ),
        (
            RemoteError::WorkerSilent(Duration::from_secs(8)),
            "the coordinator was silent for 8s",
        ),
        (
            RemoteError::HdrUnsupported,
            "the coordinator cannot render with an HDR map",
        ),
        (
            RemoteError::CancelUnacknowledged(Duration::from_secs(10)),
            "the coordinator did not confirm the cancel within 10s",
        ),
        (
            RemoteError::ZoningUnsupported,
            "the coordinator cannot render a stone with color zones",
        ),
        (
            RemoteError::Client(refused),
            "the coordinator refused the connection: all places are taken",
        ),
        (RemoteError::Asset("why".into()), "why"),
    ];
    for (error, expected) in cases {
        let text = error.to_string();
        assert_eq!(text, expected);
        for word in ["worker", "remote", "server", "`"] {
            assert!(!text.contains(word), "{text}");
        }
    }
}

#[test]
fn a_failure_that_cannot_change_is_told_apart() {
    use pleochroma_net::{
        handshake::Incompatible,
        messages::{ErrorMsg, PROTOCOL_VERSION, error_codes},
    };
    let wait = Duration::from_secs(8);
    let refused = |code| {
        RemoteError::Client(ClientError::Refused(ErrorMsg {
            code,
            message: "no".into(),
            request_id: None,
        }))
    };
    let mismatch = Incompatible::ProtocolVersionMismatch {
        local: PROTOCOL_VERSION,
        remote: PROTOCOL_VERSION - 1,
    };
    let errors = [
        (RemoteError::InvalidServerName("x".into()), true),
        (RemoteError::HdrUnsupported, true),
        (RemoteError::ZoningUnsupported, true),
        (
            RemoteError::Client(ClientError::Incompatible(mismatch)),
            true,
        ),
        (RemoteError::Client(ClientError::PeerLacksZoning), true),
        (
            RemoteError::PictureTooLarge {
                width: 2,
                height: 1,
            },
            true,
        ),
        (RemoteError::RequestRefused("x".into()), true),
        (
            RemoteError::Io(std::io::ErrorKind::ConnectionReset.into()),
            false,
        ),
        (
            RemoteError::Client(ClientError::MalformedHandshakeReply),
            false,
        ),
        (RemoteError::NoRenderCapacity, false),
        (RemoteError::WorkerSilent(wait), false),
        (RemoteError::Asset("x".into()), false),
        (
            RemoteError::CancelUnacknowledged(Duration::from_secs(10)),
            false,
        ),
        (RemoteError::UnverifiedCoverage("x"), false),
        (RemoteError::BackendChanged, false),
        (refused(error_codes::BUILD_MISMATCH), true),
        (refused(error_codes::CONNECTION_LIMIT_REACHED), false),
    ];
    for (error, last) in errors {
        assert_eq!(error.is_final(), last, "{error:?}");
    }

    for code in [
        error_codes::BUILD_MISMATCH,
        error_codes::VALIDATION_FAILED,
        error_codes::UNSUPPORTED_REQUEST,
        error_codes::ROLE_REFUSED,
        error_codes::PERMISSION_DENIED,
    ] {
        assert!(RemoteError::code_is_final(code), "{code}");
    }
    for code in [
        error_codes::TRACE_PANIC,
        error_codes::CONNECTION_LIMIT_REACHED,
        error_codes::ALL_WORKERS_LOST,
        error_codes::ASSET_FAILED,
        error_codes::PRODUCER_STALLED,
        error_codes::NO_RENDER_CAPACITY,
        error_codes::REQUEST_IN_FLIGHT,
        999,
    ] {
        assert!(!RemoteError::code_is_final(code), "{code}");
    }
}

#[test]
fn only_a_refusal_made_here_leaves_the_connection_intact() {
    let wait = Duration::from_secs(1);
    let cases = [
        (
            RemoteError::Tls(TlsError::Rustls(rustls::Error::General("x".into()))),
            false,
        ),
        (
            RemoteError::Io(std::io::ErrorKind::BrokenPipe.into()),
            false,
        ),
        (
            RemoteError::Client(ClientError::Refused(pleochroma_net::messages::ErrorMsg {
                code: 3,
                message: "no".into(),
                request_id: None,
            })),
            false,
        ),
        (RemoteError::InvalidServerName("x".into()), false),
        (RemoteError::NoRenderCapacity, true),
        (
            RemoteError::PictureTooLarge {
                width: 2,
                height: 1,
            },
            true,
        ),
        (RemoteError::WorkerSilent(wait), false),
        (RemoteError::HdrUnsupported, true),
        (RemoteError::Asset("x".into()), false),
        (RemoteError::CancelUnacknowledged(wait), false),
        (RemoteError::ZoningUnsupported, true),
        (RemoteError::UnverifiedCoverage("x"), false),
        (RemoteError::RequestRefused("why".into()), true),
        (RemoteError::BackendChanged, true),
    ];
    for (error, intact) in cases {
        assert_eq!(error.connection_is_intact(), intact, "{error:?}");
    }
    assert_eq!(
        RemoteError::RequestRefused("why".into()).to_string(),
        "why"
    );
}
