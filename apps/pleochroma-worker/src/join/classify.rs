//! Which cause a failed join attempt is shown with.
//!
//! A dropped connection, a certificate the coordinator rejected and a build that does not fit
//! each need different advice, so the error of the handshake or of the TLS exchange is sorted
//! by what it is, never by where it was raised: with TLS 1.3 a rejected client certificate
//! only surfaces on the first read after the handshake, as an alert inside an I/O error.

use super::session::JoinError;
use pleochroma_net::{client::ClientError, framing::FramingError, messages::NetError};
use rustls::AlertDescription;
use std::io;

/// An I/O error of the TLS exchange (`complete_io`, or a read or write inside the handshake).
///
/// A TLS error that rustls wrapped into the I/O error is sorted by its kind (see
/// [`classify_tls`]); everything else (a reset, a timeout, an end of the stream) is a lost
/// connection.
pub(super) fn classify_io(error: &io::Error) -> JoinError {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .map_or_else(|| JoinError::Lost(error.to_string()), classify_tls)
}

/// A TLS error by what went wrong.
///
/// An alert that names a certificate means the coordinator rejected this computer's
/// certificate; a certificate that fails verification here is the coordinator's own; a
/// protocol version alert is a version problem; any other alert or message error is a
/// handshake that went wrong.
pub(super) fn classify_tls(error: &rustls::Error) -> JoinError {
    match error {
        rustls::Error::AlertReceived(alert) if rejects_certificate(*alert) => {
            JoinError::Tls(error.to_string())
        }
        rustls::Error::AlertReceived(
            AlertDescription::ProtocolVersion | AlertDescription::HandshakeFailure,
        ) => JoinError::Incompatible(error.to_string()),
        rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented => {
            JoinError::PeerCertificate(error.to_string())
        }
        _ => JoinError::Handshake(error.to_string()),
    }
}

/// Whether `alert` says the peer did not accept the certificate it was shown.
const fn rejects_certificate(alert: AlertDescription) -> bool {
    matches!(
        alert,
        AlertDescription::BadCertificate
            | AlertDescription::UnsupportedCertificate
            | AlertDescription::CertificateRevoked
            | AlertDescription::CertificateExpired
            | AlertDescription::CertificateUnknown
            | AlertDescription::UnknownCA
            | AlertDescription::AccessDenied
            | AlertDescription::CertificateRequired
    )
}

/// The error of `HELLO`/`WELCOME` by what it is: the coordinator's refusal, a build that does
/// not fit, a lost connection (or the TLS error that surfaced on this first read), or a reply
/// that was not understood.
pub(super) fn classify_client_error(error: ClientError) -> JoinError {
    match error {
        ClientError::Refused(refusal) => JoinError::Refused(refusal),
        ClientError::Incompatible(incompatible) => {
            JoinError::Incompatible(incompatible.to_string())
        }
        ClientError::Net(NetError::Framing(FramingError::Io(io_error))) => classify_io(&io_error),
        ClientError::Net(NetError::Framing(FramingError::TruncatedFrame)) => {
            JoinError::Lost(FramingError::TruncatedFrame.to_string())
        }
        other => JoinError::Handshake(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    fn tls_io(error: rustls::Error) -> io::Error {
        io::Error::new(ErrorKind::InvalidData, error)
    }

    #[test]
    fn a_reset_or_a_timeout_is_a_lost_connection_not_a_version_problem() {
        for kind in [
            ErrorKind::ConnectionReset,
            ErrorKind::TimedOut,
            ErrorKind::WouldBlock,
            ErrorKind::UnexpectedEof,
        ] {
            let error = classify_client_error(ClientError::Net(NetError::Framing(
                FramingError::Io(io::Error::from(kind)),
            )));
            assert!(matches!(error, JoinError::Lost(_)), "{kind:?}: {error:?}");
        }
        assert!(matches!(
            classify_client_error(ClientError::Net(NetError::Framing(
                FramingError::TruncatedFrame
            ))),
            JoinError::Lost(_)
        ));
    }

    #[test]
    fn a_certificate_alert_on_the_first_read_is_the_certificate_problem() {
        // TLS 1.3: the coordinator's rejection arrives as an alert on the first read after the
        // handshake, which the handshake reports as an I/O error.
        let alert = rustls::Error::AlertReceived(AlertDescription::BadCertificate);
        let error = classify_client_error(ClientError::Net(NetError::Framing(FramingError::Io(
            tls_io(alert),
        ))));
        assert!(matches!(error, JoinError::Tls(_)), "{error:?}");
    }

    #[test]
    fn a_failed_exchange_with_a_certificate_alert_is_the_certificate_problem() {
        let error = classify_io(&tls_io(rustls::Error::AlertReceived(
            AlertDescription::UnknownCA,
        )));
        assert!(matches!(error, JoinError::Tls(_)), "{error:?}");
    }

    #[test]
    fn a_timeout_inside_the_tls_exchange_does_not_blame_the_certificate() {
        let error = classify_io(&io::Error::from(ErrorKind::TimedOut));
        assert!(matches!(error, JoinError::Lost(_)), "{error:?}");
    }

    #[test]
    fn the_coordinators_own_certificate_failing_is_not_this_computers_certificate() {
        let error = classify_io(&tls_io(rustls::Error::InvalidCertificate(
            rustls::CertificateError::UnknownIssuer,
        )));
        assert!(matches!(error, JoinError::PeerCertificate(_)), "{error:?}");
    }

    #[test]
    fn only_a_version_alert_or_an_incompatible_build_is_the_version_problem() {
        let alert = classify_io(&tls_io(rustls::Error::AlertReceived(
            AlertDescription::ProtocolVersion,
        )));
        assert!(matches!(alert, JoinError::Incompatible(_)), "{alert:?}");
        let malformed = classify_client_error(ClientError::MalformedHandshakeReply);
        assert!(
            matches!(malformed, JoinError::Handshake(_)),
            "{malformed:?}"
        );
    }

    #[test]
    fn each_cause_is_shown_with_its_own_advice() {
        let addr = "10.0.0.5:7880";
        let lost = JoinError::Lost("reset".to_owned()).plain(addr);
        assert!(lost.contains("lost"), "{lost}");
        assert!(!lost.contains("Update Pleochroma"), "{lost}");
        let tls = JoinError::Tls("alert".to_owned()).plain(addr);
        assert!(tls.contains("this computer's certificate"), "{tls}");
        let peer = JoinError::PeerCertificate("issuer".to_owned()).plain(addr);
        assert!(peer.contains("coordinator's certificate"), "{peer}");
        assert!(!peer.contains("this computer's certificate"), "{peer}");
        let version = JoinError::Incompatible("old".to_owned()).plain(addr);
        assert!(version.contains("Update Pleochroma"), "{version}");
        let malformed = JoinError::Handshake("odd".to_owned()).plain(addr);
        assert!(!malformed.contains("Update Pleochroma"), "{malformed}");
    }
}
